use crate::bound::Guard;
use crate::lfo_shape::{Join, begun, turns};
use crate::params;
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
const LOW_CUT_FLOOR_HZ: f64 = 1.0;
const SPLIT_FADE: f64 = 0.25;

#[derive(Clone, Copy)]
struct Knobs {
    rate: f64,
    depth: f64,
    center: f64,
    spread: f64,
    feedback: f32,
    low_cut: Corner,
    low_cut_on: f32,
    high_cut: Corner,
}

impl Knobs {
    fn of(p: &params::FlangerN, clock: &Clock, sample_rate: f64) -> Knobs {
        Knobs {
            rate: clock.rate(p.sync, p.division, p.rate_hz),
            depth: p.depth,
            center: p.center_ms * 0.001 * sample_rate,
            spread: p.spread,
            feedback: dsp::shaped_feedback(p.feedback),
            low_cut: Corner::new(p.low_cut_hz, p.low_cut_slope),
            low_cut_on: f32::from(u8::from(p.cuts_lows())),
            high_cut: Corner::new(p.high_cut_hz, p.high_cut_slope),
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
        self.low_cut_on = settle(self.low_cut_on, target.low_cut_on, b);
        self.high_cut.glide(&target.high_cut, a);
    }

    fn cuts(&self, sample_rate: f64) -> Cuts {
        let on = f64::from(self.low_cut_on);
        let lift = ((on - SPLIT_FADE) / (1.0 - SPLIT_FADE)).max(0.0);
        Cuts {
            low: self.low_cut.lifted(LOW_CUT_FLOOR_HZ, lift).warped(sample_rate),
            split: (on / SPLIT_FADE).min(1.0),
            high: self.high_cut.warped(sample_rate),
        }
    }

    fn delay(&self, lfo: f64, longest: f64) -> f64 {
        let swing = self.depth * (self.center - MIN_READ_DELAY).max(0.0);
        (self.center + swing * lfo).clamp(MIN_READ_DELAY, longest)
    }
}

#[derive(Clone, Copy)]
struct Cuts {
    low: Warped,
    split: f64,
    high: Warped,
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
    dc: DcBlock,
    high_cut: Cut,
    split: Split,
    loop_split: Split,
}

impl Channel {
    fn new(samples: usize) -> Channel {
        Channel { ring: Ring::new(samples), reading: None, allpass: 0.0, dc: DcBlock::default(), high_cut: Cut::HIGH, split: Split::default(), loop_split: Split::default() }
    }

    fn flush(&mut self) {
        self.ring.clear();
        self.reading = None;
        self.allpass = 0.0;
        self.dc = DcBlock::default();
        self.high_cut = Cut::HIGH;
        self.split = Split::default();
        self.loop_split = Split::default();
    }

    fn read(&mut self, to: f64) -> f64 {
        let reading = self.reading.map_or(to, |from| slewed(from, to));
        self.reading = Some(reading);
        reading
    }

    fn tick(&mut self, x: f32, delay: f64, knobs: &Knobs, cuts: &Cuts, dc_pole: f32, tickle: f32) -> [f32; 2] {
        let at = self.read(delay);
        let delayed = allpass_read(&self.ring, at, &mut self.allpass);
        let back = (knobs.feedback * self.dc.tick(delayed, dc_pole)).tanh();
        let tickle = f64::from(tickle);
        let darkened = self.high_cut.tick(f64::from(x + back) + tickle, &cuts.high) + tickle;
        let looped = self.loop_split.tick(darkened, &cuts.low).highs;
        self.ring.push(dsp::finite((darkened + cuts.split * (looped - darkened)) as f32));
        let bands = self.split.tick(f64::from(x) + tickle, &cuts.low);
        let lows = (cuts.split * bands.lows) as f32;
        let highs = (f64::from(x) + cuts.split * (bands.highs - f64::from(x))) as f32;
        let dry = lows + highs;
        [lows + 0.5 * (highs + delayed), dry]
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
            let cuts = knobs.cuts(sr);
            let [flanged_l, dry_l] = self.left.tick(*xl, knobs.delay(lfo_l, longest), &knobs, &cuts, dc_pole, tickle);
            let [flanged_r, dry_r] = self.right.tick(*xr, knobs.delay(lfo_r, longest), &knobs, &cuts, dc_pole, tickle);
            let mix = self.mix.tick(wet);
            let mixed = [dry_l + mix * (flanged_l - dry_l), dry_r + mix * (flanged_r - dry_r)];
            blown |= !mixed[0].is_finite() || !mixed[1].is_finite();
            [*xl, *xr] = self.guard.held(mixed.map(dsp::finite), [dry_l, dry_r]);
        }
        if blown {
            self.flush();
        }
        self.knobs = Some(knobs);
        self.phase = Some(phase);
        self.tickle = tickle;
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
