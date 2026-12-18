use crate::bound::Guard;
use crate::lfo_shape::{Join, begun, turns};
use crate::params;
use crate::silence::Silence;
use crate::{Clock, Unit};
use sdk::dsp::{self, DcBlock, Mix, Ring, settle};
use std::f64::consts::TAU;

const GLIDE_SECONDS: f64 = 0.030;
const MIN_READ_DELAY: f64 = 1.5;
const READ_PAD: usize = 4;
const MAX_READ_SLEW: f64 = 0.8;
const ALLPASS_INTEGER_EPS: f32 = 1e-4;
const NYQUIST_MARGIN: f64 = 0.45;
const LOOP_DC_HZ: f64 = 20.0;
const TICKLE: f32 = 1e-25;
const RISING_FROM_CENTRE: f64 = 0.25;

#[derive(Clone, Copy)]
struct Knobs {
    rate: f64,
    depth: f64,
    center: f64,
    spread: f64,
    feedback: f32,
    low_cut: f64,
    low_cut_on: f32,
    high_cut: f32,
}

impl Knobs {
    fn of(p: &params::FlangerN, clock: &Clock, sample_rate: f64) -> Knobs {
        Knobs {
            rate: clock.rate(p.sync, p.division, p.rate_hz),
            depth: p.depth,
            center: p.center_ms * 0.001 * sample_rate,
            spread: p.spread,
            feedback: dsp::shaped_feedback(p.feedback),
            low_cut: (-TAU * p.low_cut_hz / sample_rate).exp(),
            low_cut_on: f32::from(u8::from(p.cuts_lows())),
            high_cut: dsp::lp_coeff(p.high_cut_hz.min(NYQUIST_MARGIN * sample_rate), sample_rate),
        }
    }

    fn toward(&mut self, target: &Knobs, a: f64) {
        let b = a as f32;
        self.rate += a * (target.rate - self.rate);
        self.depth += a * (target.depth - self.depth);
        self.center += a * (target.center - self.center);
        self.spread += a * (target.spread - self.spread);
        self.feedback = settle(self.feedback, target.feedback, b);
        self.low_cut += a * (target.low_cut - self.low_cut);
        self.low_cut_on = settle(self.low_cut_on, target.low_cut_on, b);
        self.high_cut = settle(self.high_cut, target.high_cut, b);
    }

    fn delay(&self, lfo: f64, longest: f64) -> f64 {
        let swing = self.depth * (self.center - MIN_READ_DELAY).max(0.0);
        (self.center + swing * lfo).clamp(MIN_READ_DELAY, longest)
    }
}

fn smoothed(phase: f64) -> f64 {
    let p = phase + RISING_FROM_CENTRE;
    let p = p - p.floor();
    let u = if p < 0.5 { 2.0 * p } else { 2.0 - 2.0 * p };
    2.0 * u * u * (3.0 - 2.0 * u) - 1.0
}

fn slewed(from: f64, to: f64) -> f64 {
    from + (to - from).clamp(-MAX_READ_SLEW, MAX_READ_SLEW)
}

fn lows(x: f32, keep: f64, state: &mut f64) -> f64 {
    let x = f64::from(x);
    *state = x + keep * (*state - x);
    *state
}

fn allpass_read(ring: &Ring, delay: f64, state: &mut f32) -> f32 {
    let whole = delay as usize;
    let frac = (delay - whole as f64) as f32;
    let newest = ring.tap(whole);
    if frac < ALLPASS_INTEGER_EPS {
        *state = newest;
        return newest;
    }
    let eta = (1.0 - frac) / (1.0 + frac);
    *state = eta * (newest - *state) + ring.tap(whole + 1);
    *state
}

struct Channel {
    ring: Ring,
    reading: Option<f64>,
    allpass: f32,
    dc: DcBlock,
    darkened: f32,
    swept_lows: f64,
    dry_lows: f64,
    blown: bool,
}

impl Channel {
    fn new(samples: usize) -> Channel {
        Channel { ring: Ring::new(samples), reading: None, allpass: 0.0, dc: DcBlock::default(), darkened: 0.0, swept_lows: 0.0, dry_lows: 0.0, blown: false }
    }

    fn flush(&mut self) {
        self.ring.clear();
        self.reading = None;
        self.allpass = 0.0;
        self.dc = DcBlock::default();
        self.darkened = 0.0;
        self.swept_lows = 0.0;
        self.dry_lows = 0.0;
        self.blown = false;
    }

    fn read(&mut self, to: f64) -> f64 {
        let reading = self.reading.map_or(to, |from| slewed(from, to));
        self.reading = Some(reading);
        reading
    }

    fn tick(&mut self, x: f32, delay: f64, knobs: &Knobs, dc_pole: f32, tickle: f32) -> f32 {
        let at = self.read(delay);
        let delayed = allpass_read(&self.ring, at, &mut self.allpass);
        let back = (knobs.feedback * self.dc.tick(delayed, dc_pole)).tanh();
        self.darkened = dsp::one_pole_lp(x + back + tickle, knobs.high_cut, self.darkened);
        let on = f64::from(knobs.low_cut_on);
        let lifted = (f64::from(self.darkened) - on * lows(self.darkened, knobs.low_cut, &mut self.swept_lows)) as f32;
        let restored = (on * lows(x, knobs.low_cut, &mut self.dry_lows)) as f32;
        self.blown |= !lifted.is_finite();
        self.ring.push(dsp::finite(lifted));
        0.5 * (x + delayed + restored)
    }
}

pub struct FlangerN {
    sample_rate: f64,
    glide: f64,
    longest: f64,
    dc_pole: f32,
    left: Channel,
    right: Channel,
    knobs: Option<Knobs>,
    phase: Option<f64>,
    join: Join,
    joining: bool,
    mix: Mix,
    guard: Guard,
    silence: Silence,
    tickle: f32,
}

impl FlangerN {
    fn flush(&mut self) {
        self.left.flush();
        self.right.flush();
        self.guard.clear();
    }
}

impl Unit for FlangerN {
    type Params = params::FlangerN;

    fn new(sample_rate: f64, _: usize) -> FlangerN {
        let longest = 2.0 * params::FlangerN::MAX_CENTER_MS * 0.001 * sample_rate;
        let samples = longest.ceil() as usize + READ_PAD;
        FlangerN {
            sample_rate,
            glide: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            longest,
            dc_pole: dsp::lp_coeff(LOOP_DC_HZ, sample_rate),
            left: Channel::new(samples),
            right: Channel::new(samples),
            knobs: None,
            phase: None,
            join: Join::default(),
            joining: false,
            mix: Mix::new(sample_rate),
            guard: Guard::new(sample_rate),
            silence: Silence::default(),
            tickle: TICKLE,
        }
    }

    fn restart(&mut self) {
        self.joining = true;
        if self.silence.lasting(self.sample_rate) {
            self.flush();
            (self.knobs, self.phase, self.join, self.joining) = (None, None, Join::default(), false);
            self.mix = Mix::new(self.sample_rate);
            self.tickle = TICKLE;
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::FlangerN, wet: f32, clock: &Clock) {
        dsp::sanitize(l, r);
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        let quiet = Silence::trailing(l, r);
        let sr = self.sample_rate;
        let target = Knobs::of(p, clock, sr);
        let mut knobs = self.knobs.unwrap_or(target);
        let mut phase = match self.phase {
            Some(phase) if !self.joining => phase,
            was => {
                let now = begun(0.0, turns(clock, p.sync, p.division, target.rate)).1;
                if let Some(was) = was {
                    self.join.begin(was, now, sr);
                }
                now
            }
        };
        self.joining = false;
        let wet = wet.clamp(0.0, 1.0);
        let (glide, longest, dc_pole) = (self.glide, self.longest, self.dc_pole);
        let mut tickle = self.tickle;
        let mut blown = false;
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            tickle = -tickle;
            knobs.toward(&target, glide);
            let swept = self.join.swept(phase);
            let (lfo_l, lfo_r) = (smoothed(swept), smoothed(swept + 0.5 * knobs.spread));
            phase = dsp::wrap(phase + knobs.rate / sr);
            let (dry_l, dry_r) = (*xl, *xr);
            let flanged_l = self.left.tick(dry_l, knobs.delay(lfo_l, longest), &knobs, dc_pole, tickle);
            let flanged_r = self.right.tick(dry_r, knobs.delay(lfo_r, longest), &knobs, dc_pole, tickle);
            let mix = self.mix.tick(wet);
            let mixed = [dry_l + mix * (flanged_l - dry_l), dry_r + mix * (flanged_r - dry_r)];
            blown |= !mixed[0].is_finite() || !mixed[1].is_finite();
            [*xl, *xr] = self.guard.held(mixed.map(dsp::finite), [dry_l, dry_r]);
        }
        if blown || self.left.blown || self.right.blown {
            self.flush();
        }
        self.knobs = Some(knobs);
        self.phase = Some(phase);
        self.tickle = tickle;
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
