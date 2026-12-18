use crate::lfo_shape::{JOIN_SECONDS, Join, turns};
use crate::params::{self, ChorusNShape};
use crate::silence::Silence;
use crate::{Clock, Unit};
use sdk::dsp::cut::{Corner, Cut, Warped};
use sdk::dsp::wave;
use sdk::dsp::{Mix, Ring, finite, sanitize, smoothing, square, triangle};
use std::f64::consts::TAU;

const GLIDE_SECONDS: f64 = 0.030;
const MIN_READ_DELAY_SAMPLES: f64 = 1.5;
const RING_PAD: usize = 2;
const DENORMAL_TICKLE: f32 = 1e-15;
const MOST_VOICES: usize = params::ChorusN::MOST_VOICES;
const SIDES: usize = 2;
const SWEEP_SEED: u64 = 0x5EED;

fn samples(ms: f64, sample_rate: f64) -> f64 {
    ms * 0.001 * sample_rate
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

fn eased(done: usize, span: usize) -> f64 {
    let u = done as f64 / span as f64;
    u * u * (3.0 - 2.0 * u)
}

impl ChorusNShape {
    fn drifts(self) -> bool {
        matches!(self, ChorusNShape::Random | ChorusNShape::Walk | ChorusNShape::Chaos)
    }

    fn at(self, turn: f64, reach: f64) -> f64 {
        let phase = frac(turn);
        match self {
            ChorusNShape::Triangle => triangle(turn),
            ChorusNShape::Sine => (TAU * turn).cos(),
            ChorusNShape::Saw => wave::saw(phase),
            ChorusNShape::Ramp => wave::ramp(phase),
            ChorusNShape::Square => square(turn),
            ChorusNShape::HalfSine => 2.0 * wave::half_sine(phase) - 1.0,
            ChorusNShape::FullSine => 2.0 * wave::full_sine(phase) - 1.0,
            ChorusNShape::SinePulse => wave::sine_pulse(phase),
            ChorusNShape::Parabola => 1.0 - 2.0 * wave::parabola(phase),
            ChorusNShape::Trapezoid => wave::trapezoid(phase),
            ChorusNShape::DoubleSaw => wave::double_saw(phase),
            ChorusNShape::Stair => wave::stair(phase),
            ChorusNShape::TriSaw => wave::tri_saw(phase),
            ChorusNShape::SoftSquare => wave::soft_square(phase),
            ChorusNShape::Organ => wave::organ(phase),
            ChorusNShape::SineCubed => wave::sine_cubed(phase),
            ChorusNShape::Random => wave::random(reach, SWEEP_SEED),
            ChorusNShape::Walk => wave::walk(reach, SWEEP_SEED),
            ChorusNShape::Chaos => wave::chaos(reach),
        }
    }
}

#[derive(Clone, Copy)]
struct Sweep {
    lift: f64,
    drift: Option<(f64, f64)>,
    from: ChorusNShape,
    to: ChorusNShape,
    blend: f64,
}

impl Sweep {
    fn of(&self, shape: ChorusNShape, turn: f64) -> f64 {
        let reach = self.lift + turn;
        let now = shape.at(turn, reach);
        match self.drift {
            Some((apart, weight)) if shape.drifts() => {
                let was = shape.at(turn, reach + apart);
                was + weight * (now - was)
            }
            _ => now,
        }
    }

    fn at(&self, turn: f64) -> f64 {
        let to = self.of(self.to, turn);
        if self.from == self.to {
            return to;
        }
        let from = self.of(self.from, turn);
        from + self.blend * (to - from)
    }
}

#[derive(Clone, Copy)]
struct Morph {
    from: ChorusNShape,
    done: usize,
}

#[derive(Clone, Copy)]
struct Drift {
    apart: f64,
    done: usize,
}

fn place(voice: usize, voices: usize) -> f64 {
    if voices < 2 { 0.0 } else { 2.0 * voice as f64 / (voices - 1) as f64 - 1.0 }
}

#[derive(Clone, Copy)]
struct Knobs {
    rate: f64,
    depth: f64,
    center: f64,
    spread: f64,
    spacing: f64,
    low_cut: Corner,
    high_cut: Corner,
}

impl Knobs {
    fn of(p: &params::ChorusN, clock: &Clock, sample_rate: f64) -> Knobs {
        let center_ms = p.center_ms.clamp(params::ChorusN::MIN_CENTER_MS, params::ChorusN::MAX_CENTER_MS);
        Knobs {
            rate: clock.rate(p.sync, p.division, p.rate_hz.clamp(params::RATE_MIN_HZ, params::RATE_MAX_HZ)),
            depth: p.depth.clamp(0.0, params::ChorusN::MAX_DEPTH),
            center: samples(center_ms, sample_rate),
            spread: p.spread.clamp(0.0, 1.0),
            spacing: p.spacing.clamp(0.0, 1.0),
            low_cut: Corner::low(p.low_cut_hz.clamp(params::ChorusN::MIN_LOW_CUT_HZ, params::ChorusN::MAX_LOW_CUT_HZ), p.low_cut_slope),
            high_cut: Corner::high(p.high_cut_hz.clamp(params::ChorusN::MIN_HIGH_CUT_HZ, params::ChorusN::MAX_HIGH_CUT_HZ), p.high_cut_slope),
        }
    }

    fn glide(&mut self, target: &Knobs, coeff: f64) {
        self.rate += coeff * (target.rate - self.rate);
        self.depth += coeff * (target.depth - self.depth);
        self.center += coeff * (target.center - self.center);
        self.spread += coeff * (target.spread - self.spread);
        self.spacing += coeff * (target.spacing - self.spacing);
        self.low_cut.glide(&target.low_cut, coeff);
        self.high_cut.glide(&target.high_cut, coeff);
    }

    fn center_of(&self, voice: usize, voices: usize) -> f64 {
        self.center * params::ChorusN::WIDEST_FAN.powf(self.spacing * place(voice, voices))
    }
}

fn read(ring: &Ring, delay: f64, held: &mut f32) -> f32 {
    let d = delay.max(MIN_READ_DELAY_SAMPLES);
    let m = (d - 0.5) as usize;
    let delta = (d - m as f64) as f32;
    let eta = (1.0 - delta) / (1.0 + delta);
    let y = eta * (ring.tap(m) - *held) + ring.tap(m + 1);
    *held = finite(y);
    *held
}

#[derive(Clone, Copy)]
struct Choir {
    voices: usize,
    held: [[f32; MOST_VOICES]; SIDES],
}

impl Choir {
    fn of(voices: usize) -> Choir {
        Choir { voices, held: [[0.0; MOST_VOICES]; SIDES] }
    }

    fn sing(&mut self, rings: [&Ring; SIDES], turns: [f64; SIDES], sweep: &Sweep, knobs: &Knobs, longest: f64) -> [f32; SIDES] {
        let voices = self.voices;
        let mut sum = [0.0; SIDES];
        for voice in 0..voices {
            let ahead = voice as f64 / voices as f64;
            let center = knobs.center_of(voice, voices);
            let excursion = knobs.depth * (center - MIN_READ_DELAY_SAMPLES).max(0.0);
            for side in 0..SIDES {
                let delay = (center + excursion * sweep.at(turns[side] + ahead)).min(longest);
                sum[side] += read(rings[side], delay, &mut self.held[side][voice]);
            }
        }
        let share = 1.0 / (voices as f32).sqrt();
        sum.map(|summed| summed * share)
    }
}

struct Channel {
    ring: Ring,
    low_cut: Cut,
    high_cut: Cut,
}

impl Channel {
    fn new(samples: usize) -> Channel {
        Channel { ring: Ring::new(samples), low_cut: Cut::LOW, high_cut: Cut::HIGH }
    }

    fn flush(&mut self) {
        self.ring.clear();
        self.low_cut = Cut::LOW;
        self.high_cut = Cut::HIGH;
    }

    fn cut(&mut self, x: f32, low: &Warped, high: &Warped) -> f32 {
        self.high_cut.tick(self.low_cut.tick(f64::from(x), low), high) as f32
    }
}

struct Fade {
    leaving: Choir,
    done: usize,
}

pub struct ChorusN {
    sample_rate: f64,
    longest: f64,
    span: usize,
    join_span: usize,
    l: Channel,
    r: Channel,
    choir: Choir,
    fade: Option<Fade>,
    shape: ChorusNShape,
    morph: Option<Morph>,
    drift: Option<Drift>,
    knobs: Option<Knobs>,
    phase: Option<(f64, f64)>,
    join: Join,
    joining: bool,
    mix: Mix,
    silence: Silence,
    tickle: f32,
}

impl Unit for ChorusN {
    type Params = params::ChorusN;

    fn new(sample_rate: f64, _: usize) -> ChorusN {
        wave::ready();
        let longest = (1.0 + params::ChorusN::MAX_DEPTH) * params::ChorusN::WIDEST_FAN * samples(params::ChorusN::MAX_CENTER_MS, sample_rate);
        let ring = longest.ceil() as usize + RING_PAD;
        ChorusN {
            sample_rate,
            longest,
            span: ((GLIDE_SECONDS * sample_rate).ceil() as usize).max(1),
            join_span: ((JOIN_SECONDS * sample_rate) as usize).max(1),
            l: Channel::new(ring),
            r: Channel::new(ring),
            choir: Choir::of(1),
            fade: None,
            shape: ChorusNShape::Triangle,
            morph: None,
            drift: None,
            knobs: None,
            phase: None,
            join: Join::default(),
            joining: false,
            mix: Mix::new(sample_rate),
            silence: Silence::default(),
            tickle: DENORMAL_TICKLE,
        }
    }

    fn restart(&mut self) {
        self.joining = true;
        if self.silence.lasting(self.sample_rate) {
            self.l.flush();
            self.r.flush();
            (self.fade, self.morph, self.drift, self.knobs, self.phase, self.join, self.joining) = (None, None, None, None, None, Join::default(), false);
            self.mix = Mix::new(self.sample_rate);
            self.tickle = DENORMAL_TICKLE;
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::ChorusN, wet: f32, clock: &Clock) {
        let n = l.len().min(r.len());
        sanitize(l, r);
        let quiet = Silence::trailing(&l[..n], &r[..n]);
        let sr = self.sample_rate;
        let target = Knobs::of(p, clock, sr);
        let voices = p.voices.clamp(1, MOST_VOICES);
        if self.knobs.is_none() {
            self.choir = Choir::of(voices);
            self.shape = p.shape;
        }
        let mut knobs = self.knobs.unwrap_or(target);
        let deferred = self.joining && self.drift.is_some();
        let (mut cycle, mut phase) = match self.phase {
            Some(spot) if !self.joining || deferred => spot,
            was => {
                let reached = turns(clock, p.sync, p.division, target.rate);
                let now = frac(reached);
                if let Some((was_cycle, was_phase)) = was {
                    self.join.begin(was_phase, now, sr);
                    if self.shape.drifts() || self.morph.is_some_and(|morph| morph.from.drifts()) {
                        self.drift = Some(Drift { apart: was_cycle + was_phase - reached, done: 0 });
                    }
                }
                (reached.floor(), now)
            }
        };
        self.joining = deferred;
        let glide = smoothing(GLIDE_SECONDS, sr);
        let (longest, span, join_span) = (self.longest, self.span, self.join_span);
        let mut tickle = self.tickle;

        for i in 0..n {
            knobs.glide(&target, glide);
            tickle = -tickle;
            if self.fade.is_none() && self.choir.voices != voices {
                self.fade = Some(Fade { leaving: self.choir, done: 0 });
                self.choir = Choir::of(voices);
            }
            if self.morph.is_none() && self.shape != p.shape {
                self.morph = Some(Morph { from: self.shape, done: 0 });
                self.shape = p.shape;
            }
            let drift = self.drift.as_mut().map(|drift| {
                drift.done += 1;
                (drift.apart, eased(drift.done, join_span))
            });
            if self.drift.is_some_and(|drift| drift.done >= join_span) {
                self.drift = None;
            }
            let swept = self.join.swept(phase);
            let lift = cycle + (phase - swept);
            let sweep = match self.morph.as_mut() {
                Some(morph) => {
                    morph.done += 1;
                    Sweep { lift, drift, from: morph.from, to: self.shape, blend: eased(morph.done, span) }
                }
                None => Sweep { lift, drift, from: self.shape, to: self.shape, blend: 1.0 },
            };
            if self.morph.is_some_and(|morph| morph.done >= span) {
                self.morph = None;
            }

            let next = phase + knobs.rate / sr;
            (cycle, phase) = (cycle + next.floor(), frac(next));
            let turns = [swept, swept + 0.5 * knobs.spread];
            let rings = [&self.l.ring, &self.r.ring];
            let mut sung = self.choir.sing(rings, turns, &sweep, &knobs, longest);
            if let Some(fade) = self.fade.as_mut() {
                let leaving = fade.leaving.sing(rings, turns, &sweep, &knobs, longest);
                fade.done += 1;
                let u = fade.done as f32 / span as f32;
                let blend = u * u * (3.0 - 2.0 * u);
                sung = std::array::from_fn(|side| leaving[side] + blend * (sung[side] - leaving[side]));
                if fade.done >= span {
                    self.fade = None;
                }
            }
            let (low, high) = (knobs.low_cut.warped(sr), knobs.high_cut.warped(sr));
            let wet_l = self.l.cut(sung[0], &low, &high);
            let wet_r = self.r.cut(sung[1], &low, &high);

            let (dry_l, dry_r) = (l[i], r[i]);
            self.l.ring.push(dry_l + tickle);
            self.r.ring.push(dry_r - tickle);

            let mix = self.mix.tick(wet);
            l[i] = finite(dry_l + mix * wet_l);
            r[i] = finite(dry_r + mix * wet_r);
        }

        self.knobs = Some(knobs);
        self.phase = Some((cycle, phase));
        self.tickle = tickle;
        self.silence.passed(quiet.min(Silence::trailing(&l[..n], &r[..n])), n);
    }
}
