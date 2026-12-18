use crate::lfo_shape::{Join, turns};
use crate::params::{self, ChorusNShape, Slope};
use crate::silence::Silence;
use crate::{Clock, Unit};
use sdk::dsp::svf::{Svf, Tap};
use sdk::dsp::{Mix, Ring, finite, sanitize, smoothing, triangle};
use std::f64::consts::{PI, SQRT_2, TAU};

const GLIDE_SECONDS: f64 = 0.030;
const MIN_READ_DELAY_SAMPLES: f64 = 1.5;
const RING_PAD: usize = 2;
const NYQUIST_GUARD: f64 = 0.45;
const DENORMAL_TICKLE: f32 = 1e-15;
const MOST_VOICES: usize = params::ChorusN::MOST_VOICES;
const SLOPES: usize = Slope::ALL.len();
const SIDES: usize = 2;

fn samples(ms: f64, sample_rate: f64) -> f64 {
    ms * 0.001 * sample_rate
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

fn wave(turn: f64, sine: f64) -> f64 {
    let pointed = triangle(turn);
    pointed + sine * ((TAU * turn).cos() - pointed)
}

fn place(voice: usize, voices: usize) -> f64 {
    if voices < 2 { 0.0 } else { 2.0 * voice as f64 / (voices - 1) as f64 - 1.0 }
}

fn chosen(slope: Slope) -> [f64; SLOPES] {
    std::array::from_fn(|index| if index == slope.index() { 1.0 } else { 0.0 })
}

#[derive(Clone, Copy)]
struct Knobs {
    rate: f64,
    depth: f64,
    sine: f64,
    center: f64,
    spread: f64,
    spacing: f64,
    low_cut: f64,
    low_slope: [f64; SLOPES],
    high_cut: f64,
    high_slope: [f64; SLOPES],
}

impl Knobs {
    fn of(p: &params::ChorusN, clock: &Clock, sample_rate: f64) -> Knobs {
        let center_ms = p.center_ms.clamp(params::ChorusN::MIN_CENTER_MS, params::ChorusN::MAX_CENTER_MS);
        Knobs {
            rate: clock.rate(p.sync, p.division, p.rate_hz.clamp(params::RATE_MIN_HZ, params::RATE_MAX_HZ)),
            depth: p.depth.clamp(0.0, params::ChorusN::MAX_DEPTH),
            sine: if p.shape == ChorusNShape::Sine { 1.0 } else { 0.0 },
            center: samples(center_ms, sample_rate),
            spread: p.spread.clamp(0.0, 1.0),
            spacing: p.spacing.clamp(0.0, 1.0),
            low_cut: p.low_cut_hz.clamp(params::ChorusN::MIN_LOW_CUT_HZ, params::ChorusN::MAX_LOW_CUT_HZ),
            low_slope: chosen(p.low_cut_slope),
            high_cut: p.high_cut_hz.clamp(params::ChorusN::MIN_HIGH_CUT_HZ, params::ChorusN::MAX_HIGH_CUT_HZ),
            high_slope: chosen(p.high_cut_slope),
        }
    }

    fn glide(&mut self, target: &Knobs, coeff: f64) {
        self.rate += coeff * (target.rate - self.rate);
        self.depth += coeff * (target.depth - self.depth);
        self.sine += coeff * (target.sine - self.sine);
        self.center += coeff * (target.center - self.center);
        self.spread += coeff * (target.spread - self.spread);
        self.spacing += coeff * (target.spacing - self.spacing);
        self.low_cut += coeff * (target.low_cut - self.low_cut);
        self.high_cut += coeff * (target.high_cut - self.high_cut);
        for (now, aim) in self.low_slope.iter_mut().zip(target.low_slope) {
            *now += coeff * (aim - *now);
        }
        for (now, aim) in self.high_slope.iter_mut().zip(target.high_slope) {
            *now += coeff * (aim - *now);
        }
    }

    fn center_of(&self, voice: usize, voices: usize) -> f64 {
        self.center * params::ChorusN::WIDEST_FAN.powf(self.spacing * place(voice, voices))
    }
}

fn warped(hz: f64, sample_rate: f64) -> f64 {
    (PI * hz.min(sample_rate * NYQUIST_GUARD) / sample_rate).tan()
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

    fn sing(&mut self, rings: [&Ring; SIDES], turns: [f64; SIDES], knobs: &Knobs, longest: f64) -> [f32; SIDES] {
        let voices = self.voices;
        let mut sum = [0.0; SIDES];
        for voice in 0..voices {
            let ahead = voice as f64 / voices as f64;
            let center = knobs.center_of(voice, voices);
            let excursion = knobs.depth * (center - MIN_READ_DELAY_SAMPLES).max(0.0);
            for side in 0..SIDES {
                let delay = (center + excursion * wave(turns[side] + ahead, knobs.sine)).min(longest);
                sum[side] += read(rings[side], delay, &mut self.held[side][voice]);
            }
        }
        let share = 1.0 / (voices as f32).sqrt();
        sum.map(|summed| summed * share)
    }
}

#[derive(Clone, Copy, Default)]
struct OnePole {
    s: f64,
}

impl OnePole {
    fn tick(&mut self, x: f64, g: f64, tap: Tap) -> f64 {
        let v = (x - self.s) * g / (1.0 + g);
        let low = v + self.s;
        self.s = low + v;
        if tap == Tap::High { x - low } else { low }
    }
}

#[derive(Clone, Copy, Default)]
struct Cut {
    six: OnePole,
    twelve: Svf,
    twenty_four: [Svf; 2],
}

impl Cut {
    fn tick(&mut self, x: f64, g: f64, slope: [f64; SLOPES], tap: Tap, butterworth: [f64; 2]) -> f64 {
        let six = self.six.tick(x, g, tap);
        let twelve = self.twelve.tick(x, g, SQRT_2).at(tap);
        let half = self.twenty_four[0].tick(x, g, butterworth[0]).at(tap);
        let twenty_four = self.twenty_four[1].tick(half, g, butterworth[1]).at(tap);
        [six, twelve, twenty_four].into_iter().zip(slope).map(|(y, share)| share * y).sum()
    }
}

struct Channel {
    ring: Ring,
    low_cut: Cut,
    high_cut: Cut,
}

impl Channel {
    fn new(samples: usize) -> Channel {
        Channel { ring: Ring::new(samples), low_cut: Cut::default(), high_cut: Cut::default() }
    }

    fn flush(&mut self) {
        self.ring.clear();
        self.low_cut = Cut::default();
        self.high_cut = Cut::default();
    }

    fn cut(&mut self, x: f32, knobs: &Knobs, low: f64, high: f64, butterworth: [f64; 2]) -> f32 {
        let lifted = self.low_cut.tick(f64::from(x), low, knobs.low_slope, Tap::High, butterworth);
        let y = self.high_cut.tick(lifted, high, knobs.high_slope, Tap::Low, butterworth);
        if y.is_finite() {
            return y as f32;
        }
        self.low_cut = Cut::default();
        self.high_cut = Cut::default();
        0.0
    }
}

struct Fade {
    leaving: Choir,
    done: usize,
}

pub struct ChorusN {
    sample_rate: f64,
    longest: f64,
    butterworth: [f64; 2],
    span: usize,
    l: Channel,
    r: Channel,
    choir: Choir,
    fade: Option<Fade>,
    knobs: Option<Knobs>,
    phase: Option<f64>,
    join: Join,
    joining: bool,
    mix: Mix,
    silence: Silence,
    tickle: f32,
}

impl Unit for ChorusN {
    type Params = params::ChorusN;

    fn new(sample_rate: f64, _: usize) -> ChorusN {
        let longest = (1.0 + params::ChorusN::MAX_DEPTH) * params::ChorusN::WIDEST_FAN * samples(params::ChorusN::MAX_CENTER_MS, sample_rate);
        let ring = longest.ceil() as usize + RING_PAD;
        ChorusN {
            sample_rate,
            longest,
            butterworth: [(2.0 + SQRT_2).sqrt(), (2.0 - SQRT_2).sqrt()],
            span: ((GLIDE_SECONDS * sample_rate).ceil() as usize).max(1),
            l: Channel::new(ring),
            r: Channel::new(ring),
            choir: Choir::of(1),
            fade: None,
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
            (self.fade, self.knobs, self.phase, self.join, self.joining) = (None, None, None, Join::default(), false);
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
        }
        let mut knobs = self.knobs.unwrap_or(target);
        let mut phase = match self.phase {
            Some(phase) if !self.joining => phase,
            was => {
                let now = frac(turns(clock, p.sync, p.division, target.rate));
                if let Some(was) = was {
                    self.join.begin(was, now, sr);
                }
                now
            }
        };
        self.joining = false;
        let glide = smoothing(GLIDE_SECONDS, sr);
        let (longest, butterworth, span) = (self.longest, self.butterworth, self.span);
        let mut tickle = self.tickle;

        for i in 0..n {
            knobs.glide(&target, glide);
            tickle = -tickle;
            if self.fade.is_none() && self.choir.voices != voices {
                self.fade = Some(Fade { leaving: self.choir, done: 0 });
                self.choir = Choir::of(voices);
            }

            let swept = self.join.swept(phase);
            phase = frac(phase + knobs.rate / sr);
            let turns = [swept, swept + 0.5 * knobs.spread];
            let rings = [&self.l.ring, &self.r.ring];
            let mut sung = self.choir.sing(rings, turns, &knobs, longest);
            if let Some(fade) = self.fade.as_mut() {
                let leaving = fade.leaving.sing(rings, turns, &knobs, longest);
                fade.done += 1;
                let u = fade.done as f32 / span as f32;
                let blend = u * u * (3.0 - 2.0 * u);
                sung = std::array::from_fn(|side| leaving[side] + blend * (sung[side] - leaving[side]));
                if fade.done >= span {
                    self.fade = None;
                }
            }
            let (low, high) = (warped(knobs.low_cut, sr), warped(knobs.high_cut, sr));
            let wet_l = self.l.cut(sung[0], &knobs, low, high, butterworth);
            let wet_r = self.r.cut(sung[1], &knobs, low, high, butterworth);

            let (dry_l, dry_r) = (l[i], r[i]);
            self.l.ring.push(dry_l + tickle);
            self.r.ring.push(dry_r - tickle);

            let mix = self.mix.tick(wet);
            l[i] = finite(dry_l + mix * wet_l);
            r[i] = finite(dry_r + mix * wet_r);
        }

        self.knobs = Some(knobs);
        self.phase = Some(phase);
        self.tickle = tickle;
        self.silence.passed(quiet.min(Silence::trailing(&l[..n], &r[..n])), n);
    }
}
