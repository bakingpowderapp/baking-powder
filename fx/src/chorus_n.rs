use crate::lfo_shape::{Join, turns};
use crate::params;
use crate::{Clock, Unit};
use sdk::dsp::svf::Svf;
use sdk::dsp::{Mix, Ring, finite, sanitize, smoothing, triangle};
use std::f64::consts::{PI, SQRT_2};

const GLIDE_SECONDS: f64 = 0.030;
const MIN_READ_DELAY_SAMPLES: f64 = 1.5;
const RING_PAD: usize = 2;
const NYQUIST_GUARD: f64 = 0.45;
const BUTTERWORTH_DAMPING: f64 = SQRT_2;
const DENORMAL_TICKLE: f32 = 1e-15;

fn samples(ms: f64, sample_rate: f64) -> f64 {
    ms * 0.001 * sample_rate
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

#[derive(Clone, Copy)]
struct Knobs {
    rate: f64,
    depth: f64,
    center: f64,
    spread: f64,
    low_cut: f64,
    high_cut: f64,
}

impl Knobs {
    fn of(p: &params::ChorusN, clock: &Clock, sample_rate: f64) -> Knobs {
        let center_ms = p.center_ms.clamp(params::ChorusN::MIN_CENTER_MS, params::ChorusN::MAX_CENTER_MS);
        Knobs {
            rate: clock.rate(p.sync, p.division, p.rate_hz.clamp(params::RATE_MIN_HZ, params::RATE_MAX_HZ)),
            depth: p.depth.clamp(0.0, 1.0),
            center: samples(center_ms, sample_rate),
            spread: p.spread.clamp(0.0, 1.0),
            low_cut: p.low_cut_hz.clamp(params::ChorusN::MIN_LOW_CUT_HZ, params::ChorusN::MAX_LOW_CUT_HZ),
            high_cut: p.high_cut_hz.clamp(params::ChorusN::MIN_HIGH_CUT_HZ, params::ChorusN::MAX_HIGH_CUT_HZ),
        }
    }

    fn glide(&mut self, target: &Knobs, coeff: f64) {
        self.rate += coeff * (target.rate - self.rate);
        self.depth += coeff * (target.depth - self.depth);
        self.center += coeff * (target.center - self.center);
        self.spread += coeff * (target.spread - self.spread);
        self.low_cut += coeff * (target.low_cut - self.low_cut);
        self.high_cut += coeff * (target.high_cut - self.high_cut);
    }

    fn excursion(&self) -> f64 {
        self.depth * (self.center - MIN_READ_DELAY_SAMPLES).max(0.0)
    }
}

fn warped(hz: f64, sample_rate: f64) -> f64 {
    (PI * hz.min(sample_rate * NYQUIST_GUARD) / sample_rate).tan()
}

struct Channel {
    ring: Ring,
    interpolated: f32,
    low_cut: Svf,
    high_cut: Svf,
}

impl Channel {
    fn new(samples: usize) -> Channel {
        Channel { ring: Ring::new(samples), interpolated: 0.0, low_cut: Svf::default(), high_cut: Svf::default() }
    }

    fn read(&mut self, delay: f64) -> f32 {
        let d = delay.max(MIN_READ_DELAY_SAMPLES);
        let m = (d - 0.5) as usize;
        let delta = (d - m as f64) as f32;
        let eta = (1.0 - delta) / (1.0 + delta);
        let y = eta * (self.ring.tap(m) - self.interpolated) + self.ring.tap(m + 1);
        self.interpolated = finite(y);
        self.interpolated
    }

    fn cut(&mut self, x: f32, low: f64, high: f64) -> f32 {
        let lifted = self.low_cut.tick(f64::from(x), low, BUTTERWORTH_DAMPING).hp;
        let y = self.high_cut.tick(lifted, high, BUTTERWORTH_DAMPING).lp;
        if y.is_finite() {
            return y as f32;
        }
        self.low_cut.reset();
        self.high_cut.reset();
        0.0
    }

    fn wet(&mut self, delay: f64, low: f64, high: f64) -> f32 {
        let swept = self.read(delay);
        self.cut(swept, low, high)
    }
}

pub struct ChorusN {
    sample_rate: f64,
    longest: f64,
    l: Channel,
    r: Channel,
    knobs: Option<Knobs>,
    phase: Option<f64>,
    join: Join,
    joining: bool,
    mix: Mix,
    tickle: f32,
}

impl Unit for ChorusN {
    type Params = params::ChorusN;

    fn new(sample_rate: f64, _: usize) -> ChorusN {
        let longest = 2.0 * samples(params::ChorusN::MAX_CENTER_MS, sample_rate);
        let ring = longest.ceil() as usize + RING_PAD;
        ChorusN {
            sample_rate,
            longest,
            l: Channel::new(ring),
            r: Channel::new(ring),
            knobs: None,
            phase: None,
            join: Join::default(),
            joining: false,
            mix: Mix::new(sample_rate),
            tickle: DENORMAL_TICKLE,
        }
    }

    fn restart(&mut self) {
        self.joining = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::ChorusN, wet: f32, clock: &Clock) {
        let n = l.len().min(r.len());
        sanitize(l, r);
        let sr = self.sample_rate;
        let target = Knobs::of(p, clock, sr);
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
        let longest = self.longest;
        let mut tickle = self.tickle;

        for i in 0..n {
            knobs.glide(&target, glide);
            tickle = -tickle;

            let swept = self.join.swept(phase);
            phase = frac(phase + knobs.rate / sr);
            let excursion = knobs.excursion();
            let delay = |turn: f64| (knobs.center + excursion * triangle(turn)).min(longest);
            let (low, high) = (warped(knobs.low_cut, sr), warped(knobs.high_cut, sr));

            let wet_l = self.l.wet(delay(swept), low, high);
            let wet_r = self.r.wet(delay(swept + 0.5 * knobs.spread), low, high);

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
    }
}
