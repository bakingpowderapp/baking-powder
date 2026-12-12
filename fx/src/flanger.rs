use crate::lfo_shape::{Join, begun, turns};
use crate::Clock;
use crate::bands::{Engine, GLIDE_SECONDS, Multiband, widened};
use sdk::dsp::{self, DcBlock, Mix, Ring};
use crate::params::{FlangerShape, FlangerStage};

const RING_SECONDS: f64 = 0.030;
const RING_PAD: usize = 8;
const RING_MIN: usize = 256;
const LFO_START_OFFSET: f64 = 0.25;
const MAX_EXCURSION_MS: f64 = 4.0;
const MIN_READ_DELAY: f64 = 1.5;
const ALLPASS_INTEGER_EPS: f32 = 1e-4;
const NYQUIST_GUARD: f64 = 0.45;
const TICKLE: f32 = 1e-25;

#[derive(Clone, Copy)]
struct Smoothed {
    rate: f64,
    center: f64,
    excursion: f64,
    feedback: f32,
    width: f32,
    low_cut: f32,
    high_cut: f32,
}

impl Smoothed {
    fn toward(&mut self, target: &Smoothed, a: f64) {
        let b = a as f32;
        self.rate += a * (target.rate - self.rate);
        self.center += a * (target.center - self.center);
        self.excursion += a * (target.excursion - self.excursion);
        self.feedback += b * (target.feedback - self.feedback);
        self.width += b * (target.width - self.width);
        self.low_cut += b * (target.low_cut - self.low_cut);
        self.high_cut += b * (target.high_cut - self.high_cut);
    }
}

struct Channel {
    ring: Ring,
    allpass: f32,
    feedback_lp: f32,
    dc: DcBlock,
    blown: bool,
}

impl Channel {
    fn new(samples: usize) -> Channel {
        Channel { ring: Ring::new(samples), allpass: 0.0, feedback_lp: 0.0, dc: DcBlock::default(), blown: false }
    }

    fn flush(&mut self) {
        self.ring.clear();
        self.allpass = 0.0;
        self.feedback_lp = 0.0;
        self.dc = DcBlock::default();
        self.blown = false;
    }

    fn tick(&mut self, x: f32, delay: f64, s: &Smoothed, tickle: f32) -> f32 {
        let flange = allpass_tap(&self.ring, delay, &mut self.allpass);
        self.feedback_lp = dsp::one_pole_lp(flange, s.high_cut, self.feedback_lp);
        let write = x + s.feedback * self.dc.tick(self.feedback_lp, s.low_cut) + tickle;
        self.blown |= !write.is_finite();
        self.ring.push(dsp::finite(write));
        flange
    }
}

fn allpass_tap(ring: &Ring, delay: f64, state: &mut f32) -> f32 {
    let delay = delay.max(MIN_READ_DELAY);
    let whole = delay as usize;
    let frac = (delay - whole as f64) as f32;
    let newest = ring.tap(whole);
    if frac < ALLPASS_INTEGER_EPS {
        *state = newest;
        return newest;
    }
    let eta = (1.0 - frac) / (1.0 + frac);
    let y = eta * (newest - *state) + ring.tap(whole + 1);
    *state = y;
    y
}

fn lfo(phase: f64, shape: FlangerShape) -> f64 {
    match shape {
        FlangerShape::Sine => dsp::sine(phase),
        FlangerShape::Smoothed => {
            let p = phase + LFO_START_OFFSET;
            let p = p - p.floor();
            let u = if p < 0.5 { 2.0 * p } else { 2.0 - 2.0 * p };
            2.0 * (u * u * (3.0 - 2.0 * u)) - 1.0
        }
    }
}

pub type Flanger = Multiband<FlangerEngine>;

pub struct FlangerEngine {
    sample_rate: f64,
    smooth: f64,
    left: Channel,
    right: Channel,
    smoothed: Option<Smoothed>,
    phase: Option<f64>,
    join: Join,
    joining: bool,
    mix: Mix,
    tickle: f32,
}

impl Engine for FlangerEngine {
    type Stage = FlangerStage;

    fn new(sample_rate: f64, _: usize) -> FlangerEngine {
        let samples = ((RING_SECONDS * sample_rate).ceil() as usize + RING_PAD).max(RING_MIN);
        FlangerEngine {
            sample_rate,
            smooth: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            left: Channel::new(samples),
            right: Channel::new(samples),
            smoothed: None,
            phase: None,
            join: Join::default(),
            joining: false,
            mix: Mix::new(sample_rate),
            tickle: TICKLE,
        }
    }

    fn clear(&mut self) {
        self.left.flush();
        self.right.flush();
        self.smoothed = None;
        self.phase = None;
        self.join = Join::default();
        self.mix = Mix::new(self.sample_rate);
        self.tickle = TICKLE;
    }

    fn restart(&mut self) {
        self.joining = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &FlangerStage, wet: f32, clock: &Clock) {
        dsp::sanitize(l, r);
        let sr = self.sample_rate;
        let center = params.center_ms * 0.001 * sr;
        let excursion = params.depth * (MAX_EXCURSION_MS * 0.001 * sr).min(center - MIN_READ_DELAY).max(0.0);
        let target = Smoothed {
            rate: clock.rate(params.sync, params.division, params.rate_hz),
            center,
            excursion,
            feedback: dsp::shaped_feedback(params.feedback),
            width: params.width as f32,
            low_cut: dsp::lp_coeff(params.feedback_low_cut_hz, sr),
            high_cut: dsp::lp_coeff(params.feedback_high_cut_hz.min(sr * NYQUIST_GUARD), sr),
        };
        let (shape, spread, smooth) = (params.shape, params.spread, self.smooth);
        let wet = wet.clamp(0.0, 1.0);
        let mut s = self.smoothed.unwrap_or(target);
        let mut phase = match self.phase {
            Some(phase) if !self.joining => phase,
            was => {
                let now = begun(params.start_phase, turns(clock, params.sync, params.division, params.rate_hz)).1;
                if let Some(was) = was {
                    self.join.begin(was, now, sr);
                }
                now
            }
        };
        self.joining = false;
        let mut tickle = self.tickle;
        let mut blown = false;
        for i in 0..l.len().min(r.len()) {
            tickle = -tickle;
            s.toward(&target, smooth);
            let swept = self.join.swept(phase);
            let phase_r = dsp::wrap(swept + 0.5 * spread);
            let (lfo_l, lfo_r) = (lfo(swept, shape), lfo(phase_r, shape));
            phase = dsp::wrap(phase + s.rate / sr);
            let flange_l = self.left.tick(l[i], s.center + s.excursion * lfo_l, &s, tickle);
            let flange_r = self.right.tick(r[i], s.center + s.excursion * lfo_r, &s, tickle);
            let (flange_l, flange_r) = widened(flange_l, flange_r, s.width);
            let mix = self.mix.tick(wet);
            let dry = 1.0 - mix;
            let out_l = dry * l[i] + mix * flange_l;
            let out_r = dry * r[i] + mix * flange_r;
            blown |= !out_l.is_finite() || !out_r.is_finite();
            l[i] = dsp::finite(out_l);
            r[i] = dsp::finite(out_r);
        }
        if blown || self.left.blown || self.right.blown {
            self.left.flush();
            self.right.flush();
        }
        self.smoothed = Some(s);
        self.phase = Some(phase);
        self.tickle = tickle;
    }
}
