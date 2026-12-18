use crate::lfo_shape::{Join, begun, turns};
use crate::params::{self, ThruZero};
use crate::silence::Silence;
use crate::{Clock, Unit};
use sdk::dsp::cut::{Corner, Cut, Split, Warped};
use sdk::dsp::{self, DcBlock, Mix, Ring, settle};

const GLIDE_SECONDS: f64 = 0.030;
const MIN_READ_DELAY: f64 = 1.5;
const READ_PAD: usize = 4;
const MAX_READ_SLEW: f64 = 0.8;
const ALLPASS_INTEGER_EPS: f32 = 1e-4;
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
    low_cut: Corner,
    high_cut: Corner,
    thru_zero: f64,
    peak: f64,
}

impl Knobs {
    fn of(p: &params::FlangerN, clock: &Clock, sample_rate: f64) -> Knobs {
        Knobs {
            rate: clock.rate(p.sync, p.division, p.rate_hz),
            depth: p.depth,
            center: p.center_ms * 0.001 * sample_rate,
            spread: p.spread,
            feedback: loop_gain(p.feedback, sample_rate),
            low_cut: Corner::low(p.low_cut_hz, p.low_cut_slope),
            high_cut: Corner::high(p.high_cut_hz, p.high_cut_slope),
            thru_zero: if p.thru_zero == ThruZero::Off { 0.0 } else { 1.0 },
            peak: if p.thru_zero == ThruZero::Notch { 0.0 } else { 1.0 },
        }
    }

    fn toward(&mut self, target: &Knobs, a: f64) {
        let b = a as f32;
        self.rate += a * (target.rate - self.rate);
        self.depth += a * (target.depth - self.depth);
        self.center += a * (target.center - self.center);
        self.spread += a * (target.spread - self.spread);
        self.feedback = settle(self.feedback, target.feedback, b);
        self.low_cut.glide(&target.low_cut, a);
        self.high_cut.glide(&target.high_cut, a);
        self.thru_zero += (target.thru_zero - self.thru_zero).clamp(-a, a);
        self.peak += (target.peak - self.peak).clamp(-a, a);
    }

    fn cuts(&self, sample_rate: f64) -> Cuts {
        Cuts { low: self.low_cut.warped(sample_rate), high: self.high_cut.warped(sample_rate) }
    }

    fn crossing(&self, held_back: usize, farthest: f64) -> Crossing {
        Crossing { share: eased(self.thru_zero) as f32, sign: (2.0 * eased(self.peak) - 1.0) as f32, held_back, farthest }
    }

    fn delay(&self, lfo: f64, longest: f64) -> f64 {
        let swing = self.depth * (self.center - MIN_READ_DELAY).max(0.0);
        (self.center + swing * lfo).clamp(MIN_READ_DELAY, longest)
    }
}

#[derive(Clone, Copy)]
struct Cuts {
    low: Warped,
    high: Warped,
}

#[derive(Clone, Copy)]
struct Crossing {
    share: f32,
    sign: f32,
    held_back: usize,
    farthest: f64,
}

#[derive(Clone, Copy)]
struct Sweep {
    off_center: f64,
    trim: f32,
}

struct Trail {
    sweeps: Vec<Sweep>,
    at: usize,
    primed: bool,
}

impl Trail {
    fn new(held_back: usize) -> Trail {
        Trail { sweeps: vec![Sweep { off_center: 0.0, trim: 1.0 }; held_back.max(1)], at: 0, primed: false }
    }

    fn behind(&mut self, now: Sweep) -> Sweep {
        if !self.primed {
            self.sweeps.fill(now);
            self.primed = true;
        }
        let then = std::mem::replace(&mut self.sweeps[self.at], now);
        self.at = (self.at + 1) % self.sweeps.len();
        then
    }
}

fn eased(u: f64) -> f64 {
    u * u * (3.0 - 2.0 * u)
}

fn twin_trim(loop_gain: f32) -> f32 {
    (1.0 - 0.5 * loop_gain * loop_gain).sqrt()
}

fn loop_gain(feedback: f64, sample_rate: f64) -> f32 {
    let dc_block_peak = 2.0 / (1.0 + dsp::lp_coeff(LOOP_DC_HZ, sample_rate));
    let gain = dsp::shaped_feedback(feedback).abs().max(feedback.abs() as f32);
    gain.min(1.0 / dc_block_peak).copysign(feedback as f32)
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
    copy_reading: Option<f64>,
    copy_allpass: f32,
    trail: Trail,
    held_lows: Ring,
    held_highs: Ring,
    dc: DcBlock,
    high_cut: Cut,
    split: Split,
    loop_split: Split,
    broken: bool,
}

impl Channel {
    fn new(samples: usize, held_back: usize) -> Channel {
        Channel {
            ring: Ring::new(samples),
            reading: None,
            allpass: 0.0,
            copy_reading: None,
            copy_allpass: 0.0,
            trail: Trail::new(held_back),
            held_lows: Ring::new(held_back + 1),
            held_highs: Ring::new(held_back + 1),
            dc: DcBlock::default(),
            high_cut: Cut::HIGH,
            split: Split::default(),
            loop_split: Split::default(),
            broken: false,
        }
    }

    fn flush(&mut self) {
        self.ring.clear();
        self.reading = None;
        self.allpass = 0.0;
        self.copy_reading = None;
        self.copy_allpass = 0.0;
        self.trail.primed = false;
        self.held_lows.clear();
        self.held_highs.clear();
        self.dc = DcBlock::default();
        self.high_cut = Cut::HIGH;
        self.split = Split::default();
        self.loop_split = Split::default();
        self.broken = false;
    }

    fn read(&mut self, to: f64) -> f64 {
        let reading = self.reading.map_or(to, |from| slewed(from, to));
        self.reading = Some(reading);
        reading
    }

    fn read_copy(&mut self, to: f64) -> f64 {
        let reading = self.copy_reading.map_or(to, |from| slewed(from, to));
        self.copy_reading = Some(reading);
        reading
    }

    fn tick(&mut self, x: f32, delay: f64, knobs: &Knobs, cuts: &Cuts, crossing: &Crossing, dc_pole: f32, tickle: f32) -> [f32; 2] {
        let at = self.read(delay);
        let delayed = allpass_read(&self.ring, at, &mut self.allpass);
        let then = self.trail.behind(Sweep { off_center: at - knobs.center, trim: twin_trim(knobs.feedback) });
        let copy_at = self.read_copy((crossing.held_back as f64 + then.off_center).clamp(MIN_READ_DELAY, crossing.farthest));
        let copy = allpass_read(&self.ring, copy_at, &mut self.copy_allpass);
        let fixed = self.ring.tap(crossing.held_back);
        let fed = x + knobs.feedback * self.dc.tick(delayed, dc_pole);
        let darkened = self.high_cut.tick(f64::from(fed), &cuts.high);
        let looped = self.loop_split.tick(darkened, &cuts.low).highs as f32 + tickle;
        let stored = if fed.is_finite() { looped } else { fed };
        self.broken |= !stored.is_finite();
        self.ring.push(stored);
        let bands = self.split.tick(f64::from(x), &cuts.low);
        let (lows, highs) = (bands.lows as f32, bands.highs as f32);
        let (held_lows, held_highs) = (self.held_lows.tap(crossing.held_back), self.held_highs.tap(crossing.held_back));
        self.held_lows.push(lows);
        self.held_highs.push(highs);
        let plain = [lows + 0.5 * (highs + delayed), lows + highs];
        if crossing.share == 0.0 {
            return plain;
        }
        let crossed = [held_lows + 0.5 * then.trim * (fixed + crossing.sign * copy), held_lows + held_highs];
        [plain[0] + crossing.share * (crossed[0] - plain[0]), plain[1] + crossing.share * (crossed[1] - plain[1])]
    }
}

pub struct FlangerN {
    sample_rate: f64,
    glide: f64,
    longest: f64,
    held_back: usize,
    farthest: f64,
    dc_pole: f32,
    left: Channel,
    right: Channel,
    knobs: Option<Knobs>,
    phase: Option<f64>,
    join: Join,
    joining: bool,
    mix: Mix,
    silence: Silence,
    tickle: f32,
}

impl Unit for FlangerN {
    type Params = params::FlangerN;

    fn new(sample_rate: f64, _: usize) -> FlangerN {
        let longest = 2.0 * params::FlangerN::MAX_CENTER_MS * 0.001 * sample_rate;
        let held_back = params::FlangerN::held_back(sample_rate);
        let samples = (longest.ceil() as usize).max(2 * held_back) + READ_PAD;
        FlangerN {
            sample_rate,
            glide: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            longest,
            held_back,
            farthest: 2.0 * held_back as f64 - MIN_READ_DELAY,
            dc_pole: dsp::lp_coeff(LOOP_DC_HZ, sample_rate),
            left: Channel::new(samples, held_back),
            right: Channel::new(samples, held_back),
            knobs: None,
            phase: None,
            join: Join::default(),
            joining: false,
            mix: Mix::new(sample_rate),
            silence: Silence::default(),
            tickle: TICKLE,
        }
    }

    fn restart(&mut self) {
        self.joining = true;
        if self.left.broken || self.right.broken || self.silence.lasting(self.sample_rate) {
            self.left.flush();
            self.right.flush();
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
        let (glide, longest, held_back, farthest, dc_pole) = (self.glide, self.longest, self.held_back, self.farthest, self.dc_pole);
        let mut tickle = self.tickle;
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            tickle = -tickle;
            knobs.toward(&target, glide);
            let swept = self.join.swept(phase);
            let (lfo_l, lfo_r) = (smoothed(swept), smoothed(swept + 0.5 * knobs.spread));
            phase = dsp::wrap(phase + knobs.rate / sr);
            let cuts = knobs.cuts(sr);
            let crossing = knobs.crossing(held_back, farthest);
            let [flanged_l, dry_l] = self.left.tick(*xl, knobs.delay(lfo_l, longest), &knobs, &cuts, &crossing, dc_pole, tickle);
            let [flanged_r, dry_r] = self.right.tick(*xr, knobs.delay(lfo_r, longest), &knobs, &cuts, &crossing, dc_pole, tickle);
            let mix = self.mix.tick(wet);
            [*xl, *xr] = [dry_l + mix * (flanged_l - dry_l), dry_r + mix * (flanged_r - dry_r)];
        }
        self.knobs = Some(knobs);
        self.phase = Some(phase);
        self.tickle = tickle;
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
