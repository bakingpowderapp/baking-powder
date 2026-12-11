use sdk::division::LEAST_BPM;
use sdk::dsp::{Ring, lp_coeff, one_pole_lp, sample_hold, sanitize};
use crate::params::{self, RepeatStyle};
use crate::{Clock, Unit};

const CROSSFADE_SECONDS: f64 = 0.003;
const LONGEST_SLICE_BEATS: f64 = 4.0;
const FINEST_BEATS: f64 = 1.0 / 32.0;
const EDGE: f64 = 1e-9;
const JUMP_FRAMES: f64 = 2.0;
const STAGES: u32 = 4;
const DICE_SEED: u64 = 0xBEA7_5EED_D1CE_0001;
const SLOT_STRIDE: u64 = 0x9E37_79B9_7F4A_7C15;
const SKIP_BELOW: f64 = 0.3;
const HALVE_BELOW: f64 = 0.7;
const FADE_LEVEL: f32 = 0.708;
const FADE_HZ: f64 = 14_000.0;
const FADE_DARKEN: f64 = 0.62;
const FADE_FLOOR_HZ: f64 = 900.0;
const FADE_DRIVE: f32 = 1.8;
const DROP_DEPTH: f64 = 0.65;
const DROP_FLOOR: f64 = 0.35;
const TAKES: usize = 2;
const VOICES: usize = 4;

struct Take {
    channels: [Vec<f32>; 2],
    lead: usize,
    filled: usize,
}

impl Take {
    fn new(lead: usize, room: usize) -> Take {
        Take { channels: [vec![0.0; lead + room], vec![0.0; lead + room]], lead, filled: 0 }
    }

    fn begin(&mut self, history: &[Ring; 2]) {
        for (channel, ring) in self.channels.iter_mut().zip(history) {
            for back in 1..=self.lead {
                channel[self.lead - back] = ring.tap(back);
            }
        }
        self.filled = 0;
    }

    fn push(&mut self, l: f32, r: f32) {
        let at = self.lead + self.filled;
        if at < self.channels[0].len() {
            self.channels[0][at] = l;
            self.channels[1][at] = r;
            self.filled += 1;
        }
    }

    fn read(&self, channel: usize, position: f64) -> f32 {
        let whole = position.floor();
        let frac = (position - whole) as f32;
        let at = whole as i64 + self.lead as i64;
        let held = (self.lead + self.filled) as i64;
        let tap = |at: i64| if (0..held).contains(&at) { self.channels[channel][at as usize] } else { 0.0 };
        let (a, b) = (tap(at), tap(at + 1));
        a + frac * (b - a)
    }
}

#[derive(Clone, Copy)]
struct Shape {
    rate: f64,
    reversed: bool,
    level: f32,
    dark: Option<f64>,
}

impl Shape {
    const FLAT: Shape = Shape { rate: 1.0, reversed: false, level: 1.0, dark: None };
}

#[derive(Clone, Copy)]
struct Voice {
    take: usize,
    origin: f64,
    step: f64,
    age: f64,
    level: f32,
    gain: f32,
    held: bool,
    dark: Option<f32>,
    state: [f32; 2],
}

impl Voice {
    const IDLE: Voice = Voice { take: 0, origin: 0.0, step: 1.0, age: 0.0, level: 0.0, gain: 0.0, held: false, dark: None, state: [0.0; 2] };

    fn tick(&mut self, takes: &[Take; TAKES], ramp: f32) -> (f32, f32) {
        if !self.held && self.gain <= 0.0 {
            return (0.0, 0.0);
        }
        let gain = self.gain * self.level;
        self.gain = if self.held { (self.gain + ramp).min(1.0) } else { (self.gain - ramp).max(0.0) };
        let at = self.origin + self.age * self.step;
        self.age += 1.0;
        let take = &takes[self.take];
        let mut out = [take.read(0, at), take.read(1, at)];
        if let Some(coeff) = self.dark {
            for (x, z) in out.iter_mut().zip(&mut self.state) {
                *z = one_pole_lp(*x, coeff, *z);
                *x = (*z * FADE_DRIVE).tanh() / FADE_DRIVE.tanh();
            }
        }
        (out[0] * gain, out[1] * gain)
    }
}

#[derive(Clone, Copy)]
struct Roll {
    start: f64,
    end: f64,
    slice: f64,
    style: RepeatStyle,
    take: usize,
    pass: u32,
    until: f64,
}

impl Roll {
    fn length(&self) -> f64 {
        self.end - self.start
    }

    fn stage(&self, from: f64) -> u32 {
        let stage = ((from - self.start) / self.length() * f64::from(STAGES) + EDGE).floor();
        (stage.max(0.0) as u32).min(STAGES - 1)
    }

    fn pass(&self, from: f64) -> (f64, Option<Shape>) {
        let turn = self.pass as i32;
        let (span, shape) = match self.style {
            RepeatStyle::Stutter => (self.slice, Some(Shape::FLAT)),
            RepeatStyle::Chop => (self.slice, self.pass.is_multiple_of(2).then_some(Shape::FLAT)),
            RepeatStyle::Reverse => (self.slice, Some(Shape { reversed: true, ..Shape::FLAT })),
            RepeatStyle::Fade => (self.slice, Some(Shape { level: FADE_LEVEL.powi(turn), dark: Some((FADE_HZ * FADE_DARKEN.powi(turn)).max(FADE_FLOOR_HZ)), ..Shape::FLAT })),
            RepeatStyle::Build => {
                let stage = self.stage(from);
                let ends = self.start + self.length() * f64::from(stage + 1) / f64::from(STAGES);
                (staged(self.slice, stage).min(ends - from), Some(Shape::FLAT))
            }
            RepeatStyle::Drop => {
                let rate = (1.0 - DROP_DEPTH * (from - self.start) / self.length()).max(DROP_FLOOR);
                (self.slice / rate, Some(Shape { rate, ..Shape::FLAT }))
            }
        };
        ((from + span).min(self.end), shape)
    }
}

#[derive(Clone, Copy)]
struct Window {
    period: f64,
    length: f64,
    back: f64,
}

impl Window {
    fn of(p: &params::Repeat) -> Window {
        let period = p.every.beats();
        let length = p.length.beats().min(period);
        let slots = (period / length + EDGE).floor().max(1.0);
        Window { period, length, back: (p.offset as f64).min(slots - 1.0) * length }
    }

    fn slot(&self, beat: f64) -> i64 {
        ((beat + self.back + self.length) / self.period).floor() as i64
    }

    fn span(&self, slot: i64) -> (f64, f64) {
        let end = slot as f64 * self.period - self.back;
        (end - self.length, end)
    }
}

pub struct Repeat {
    sample_rate: f64,
    history: [Ring; 2],
    takes: [Take; TAKES],
    voices: [Voice; VOICES],
    roll: Option<Roll>,
    spare: usize,
    gate: f32,
    shut: bool,
    ramp: f32,
    last: Option<f64>,
}

fn drawn(slot: i64, turn: i64) -> f64 {
    0.5 * (sample_hold(turn, DICE_SEED ^ (slot as u64).wrapping_mul(SLOT_STRIDE)) + 1.0)
}

fn staged(slice: f64, stage: u32) -> f64 {
    (slice / f64::from(1u32 << stage)).max(FINEST_BEATS.min(slice))
}

fn diced(slice: f64, cap: f64, slot: i64, dice: f64) -> Option<f64> {
    let (odds, way) = (drawn(slot, 0), drawn(slot, 1));
    if odds >= dice {
        return Some(slice);
    }
    if way < SKIP_BELOW {
        return None;
    }
    let (half, double) = (slice / 2.0, slice * 2.0);
    let fits = |changed: &f64| *changed >= FINEST_BEATS.min(slice) - EDGE && *changed <= cap + EDGE;
    let tries = if way < HALVE_BELOW { [half, double] } else { [double, half] };
    tries.into_iter().find(fits)
}

impl Repeat {
    fn release(&mut self) {
        self.roll = None;
        self.shut = false;
        for voice in &mut self.voices {
            voice.held = false;
        }
    }

    fn begin(&mut self, p: &params::Repeat, window: Window, slot: i64, frames_per_beat: f64) {
        self.release();
        let build = p.style == RepeatStyle::Build;
        let cap = (window.length / if build { f64::from(STAGES) } else { 2.0 }).min(LONGEST_SLICE_BEATS);
        let Some(slice) = diced(p.rate.beats().min(cap), cap, slot, p.dice) else {
            return;
        };
        let shortest = if build { staged(slice, STAGES - 1) } else { slice };
        let crossfade = (CROSSFADE_SECONDS * self.sample_rate).min(shortest * frames_per_beat / 2.0).max(1.0);
        self.ramp = (1.0 / crossfade) as f32;
        let take = self.spare;
        self.spare = (take + 1) % TAKES;
        self.takes[take].begin(&self.history);
        let (start, end) = window.span(slot);
        self.roll = Some(Roll { start, end, slice, style: p.style, take, pass: 0, until: (start + slice).min(end) });
    }

    fn sound(&mut self, roll: &Roll, shape: Shape, frames_per_beat: f64) {
        let (origin, step) = if shape.reversed { (roll.slice * frames_per_beat - 1.0, -1.0) } else { (0.0, shape.rate) };
        let quietest = (0..VOICES).min_by(|a, b| self.voices[*a].gain.total_cmp(&self.voices[*b].gain)).unwrap_or(0);
        self.voices[quietest] = Voice { take: roll.take, origin, step, age: 0.0, level: shape.level, gain: 0.0, held: true, dark: shape.dark.map(|hz| lp_coeff(hz, self.sample_rate)), state: [0.0; 2] };
    }

    fn advance(&mut self, now: f64, frames_per_beat: f64) {
        let Some(mut roll) = self.roll else {
            return;
        };
        while now >= roll.until - EDGE {
            if roll.until >= roll.end - EDGE {
                self.release();
                return;
            }
            let from = roll.until;
            roll.pass += 1;
            let (until, shape) = roll.pass(from);
            roll.until = until;
            self.shut = true;
            for voice in &mut self.voices {
                voice.held = false;
            }
            if let Some(shape) = shape {
                self.sound(&roll, shape, frames_per_beat);
            }
        }
        self.roll = Some(roll);
    }

    fn mix(&mut self, dry: (f32, f32)) -> (f32, f32) {
        if let Some(roll) = &self.roll {
            self.takes[roll.take].push(dry.0, dry.1);
        }
        self.history[0].push(dry.0);
        self.history[1].push(dry.1);
        let gate = self.gate;
        self.gate = if self.shut { (gate - self.ramp).max(0.0) } else { (gate + self.ramp).min(1.0) };
        let mut out = (dry.0 * gate, dry.1 * gate);
        for voice in &mut self.voices {
            let played = voice.tick(&self.takes, self.ramp);
            out = (out.0 + played.0, out.1 + played.1);
        }
        out
    }
}

impl Unit for Repeat {
    type Params = params::Repeat;

    fn new(sample_rate: f64, _: usize) -> Repeat {
        let crossfade = (CROSSFADE_SECONDS * sample_rate).max(1.0);
        let lead = crossfade.ceil() as usize + 2;
        let room = (LONGEST_SLICE_BEATS * 60.0 / LEAST_BPM * sample_rate).ceil() as usize + lead;
        Repeat { sample_rate, history: [Ring::new(lead), Ring::new(lead)], takes: [Take::new(lead, room), Take::new(lead, room)], voices: [Voice::IDLE; VOICES], roll: None, spare: 0, gate: 1.0, shut: false, ramp: (1.0 / crossfade) as f32, last: None }
    }

    fn restart(&mut self) {
        self.release();
        self.last = None;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::Repeat, wet: f32, clock: &Clock) {
        sanitize(l, r);
        if clock.beat.is_none() {
            self.release();
            self.last = None;
        }
        let window = Window::of(p);
        for i in 0..l.len().min(r.len()) {
            if let Some(beat) = clock.beat {
                let step = 1.0 / beat.frames_per_beat;
                let now = beat.at(i);
                let before = beat.anchor + (beat.since + i as i64 - 1) as f64 / beat.frames_per_beat;
                if self.last.is_some_and(|last| (now - last - step).abs() > JUMP_FRAMES * step) {
                    self.release();
                }
                self.last = Some(now);
                let slot = window.slot(now);
                if slot >= 1 && slot > window.slot(before) {
                    self.begin(p, window, slot, beat.frames_per_beat);
                }
                self.advance(now, beat.frames_per_beat);
            }
            let dry = (l[i], r[i]);
            let out = self.mix(dry);
            l[i] = dry.0 + (out.0 - dry.0) * wet;
            r[i] = dry.1 + (out.1 - dry.1) * wet;
        }
    }
}
