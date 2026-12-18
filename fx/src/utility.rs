use sdk::dsp::svf::{Biquad, high_pass};
use sdk::dsp::{self, Fade, Greatest, Halfband, Mix, Ring, blend};
use crate::compressor::{ring_frames, sounding};
use crate::{Clock, Unit, diluted, params};
use std::f64::consts::{FRAC_1_SQRT_2, LOG2_10, PI};

const WIDTH_EPSILON: f32 = 0.001;
const SIDE_HP_HZ: f64 = 80.0;
const DB_TO_EXP2: f32 = (LOG2_10 / 20.0) as f32;
const MAX_LOOKAHEAD_SECONDS: f64 = 0.010;
const TAIL_SNAP_DB: f32 = 1e-4;
const SWAP_SNAP: f32 = 1e-4;
const CEILING_SNAP_DB: f32 = 1e-4;
const TAIL_TIME_SNAP_MS: f32 = 1e-3;
const POWER_SECONDS: f64 = 0.200;
const POWER_FLOOR: f32 = 1e-10;
const COMPENSATION_SECONDS: f64 = 0.010;
const SWITCH_SECONDS: f64 = 0.020;
const RETIME_SECONDS: f64 = 0.005;

fn glided(now: f32, aim: f32, coeff: f32, snap: f32) -> f32 {
    let next = now + coeff * (aim - now);
    if (aim - next).abs() < snap { aim } else { next }
}

#[derive(Clone, Copy)]
struct Release {
    step: f32,
    hold: u64,
    tail_pole: f32,
    tail_share: f32,
}

impl Release {
    fn of(p: &params::Utility, sample_rate: f64) -> Release {
        Release {
            step: (p.release_db_per_s / sample_rate) as f32,
            hold: (p.hold_ms * 0.001 * sample_rate).round() as u64,
            tail_pole: (-1.0 / (p.tail_ms * 0.001 * sample_rate)).exp() as f32,
            tail_share: p.tail_share as f32,
        }
    }

    fn tailed(self, tail_ms: f32, sample_rate: f64) -> Release {
        Release { tail_pole: (-1.0 / (f64::from(tail_ms) * 0.001 * sample_rate)).exp() as f32, ..self }
    }
}

#[derive(Clone, Copy)]
struct Ceiling {
    db: f32,
    gain: f32,
}

impl Ceiling {
    fn of(db: f32) -> Ceiling {
        Ceiling { db, gain: (db * DB_TO_EXP2).exp2() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Plain,
    Clip,
    Limit(usize),
}

impl Route {
    fn of(p: &params::Utility, sample_rate: f64) -> Route {
        match (p.limit, p.hard) {
            (false, _) => Route::Plain,
            (true, true) => Route::Clip,
            (true, false) => Route::Limit(p.lookahead_samples(sample_rate)),
        }
    }

    fn reach(self) -> usize {
        match self {
            Route::Limit(lookahead) => lookahead,
            Route::Plain | Route::Clip => 0,
        }
    }

    fn latency(self) -> usize {
        self.reach().saturating_sub(1)
    }

    fn limits(self) -> bool {
        matches!(self, Route::Limit(_))
    }
}

#[derive(Clone, Copy)]
struct Frame {
    wet: [f32; 2],
    dry: [f32; 2],
    mix: f32,
}

struct Stage {
    lookahead: usize,
    weights: Vec<f32>,
    moving_sum: f32,
    idle: usize,
}

impl Stage {
    fn new(longest: usize) -> Stage {
        let mut weights = Vec::with_capacity(longest);
        weights.push(1.0);
        Stage { lookahead: 1, weights, moving_sum: 0.0, idle: 1 }
    }

    fn aim(&mut self, lookahead: usize, env: &Ring) {
        if lookahead == self.lookahead {
            return;
        }
        self.lookahead = lookahead;
        let rise = |k: usize| (PI * k as f64 / (lookahead + 1) as f64).sin().powi(2);
        let total: f64 = (1..=lookahead).map(rise).sum();
        self.weights.clear();
        self.weights.extend((1..=lookahead).map(|k| (rise(k) / total) as f32));
        self.moving_sum = (1..=lookahead).map(|k| env.tap(k)).sum();
        self.idle = self.idle.min(lookahead);
    }

    fn copy_from(&mut self, other: &Stage) {
        self.lookahead = other.lookahead;
        self.weights.clone_from(&other.weights);
        self.moving_sum = other.moving_sum;
        self.idle = other.idle;
    }

    fn rest(&mut self) {
        self.moving_sum = 0.0;
        self.idle = self.lookahead;
    }

    fn push(&mut self, env_db: f32, env: &Ring) {
        let lookahead = self.lookahead;
        let leaving = env.tap(lookahead);
        self.moving_sum += env_db - leaving;
        if env_db == 0.0 {
            self.idle = (self.idle + 1).min(lookahead);
            if self.idle >= lookahead {
                self.moving_sum = 0.0;
            }
        } else {
            self.idle = 0;
        }
    }

    fn gain(&self, env: &Ring, curve: f32) -> (f32, f32) {
        if self.idle >= self.lookahead {
            return (1.0, 0.0);
        }
        let linear = || self.moving_sum / self.lookahead as f32;
        let smooth = || self.weights.iter().enumerate().map(|(k, w)| w * env.tap(k + 1)).sum::<f32>();
        let reduction_db = if curve <= 0.0 {
            linear()
        } else if curve >= 1.0 {
            smooth()
        } else {
            blend(linear(), smooth(), curve)
        };
        (10f32.powf(reduction_db / 20.0), -reduction_db)
    }
}

struct Limiter {
    stage: Stage,
    former: Stage,
    peaking: bool,
    smoothing: bool,
    true_peak: Fade,
    smooth: Fade,
    up: [[Halfband; 2]; 2],
    wet_l: Ring,
    wet_r: Ring,
    env: Ring,
    dry_l: Ring,
    dry_r: Ring,
    ceilings: Ring,
    hold: Greatest,
    env_db: f32,
    tail_db: f32,
    on: bool,
}

impl Limiter {
    fn new(sample_rate: f64, max_frames: usize) -> Limiter {
        let longest = (MAX_LOOKAHEAD_SECONDS * sample_rate).ceil() as usize + 1;
        let ring = || Ring::new(max_frames + longest + 2);
        let hold = Greatest::new((params::Utility::MAX_HOLD_MS * 0.001 * sample_rate).ceil() as usize + 1);
        Limiter {
            stage: Stage::new(longest),
            former: Stage::new(longest),
            peaking: false,
            smoothing: false,
            true_peak: Fade::new(SWITCH_SECONDS, sample_rate),
            smooth: Fade::new(SWITCH_SECONDS, sample_rate),
            up: [[Halfband::default(); 2]; 2],
            wet_l: ring(),
            wet_r: ring(),
            env: ring(),
            dry_l: ring(),
            dry_r: ring(),
            ceilings: ring(),
            hold,
            env_db: 0.0,
            tail_db: 0.0,
            on: false,
        }
    }

    fn aim(&mut self, p: &params::Utility) {
        self.peaking = p.true_peak;
        self.smoothing = p.lookahead_curve == params::LookaheadCurve::Smooth;
    }

    fn arm(&mut self, p: &params::Utility, lookahead: usize, ceiling: f32) {
        self.aim(p);
        self.up = [[Halfband::default(); 2]; 2];
        self.env.clear();
        self.hold.clear();
        self.env_db = 0.0;
        self.tail_db = 0.0;
        self.ceilings.fill(ceiling);
        self.true_peak.settle(self.peaking);
        self.smooth.settle(self.smoothing);
        self.stage.aim(lookahead, &self.env);
        self.stage.rest();
        self.on = true;
    }

    fn prime(&mut self, ceiling: Ceiling, release: Release) {
        for back in (1..self.stage.lookahead).rev() {
            let env_db = self.detect(self.wet_l.tap(back), self.wet_r.tap(back), ceiling, release);
            self.stage.push(env_db, &self.env);
            self.env.push(env_db);
        }
    }

    fn feed(&mut self, frame: Frame, ceiling: Ceiling, release: Release) {
        let ([x_l, x_r], [d_l, d_r]) = (frame.wet, frame.dry);
        self.wet_l.push(x_l);
        self.wet_r.push(x_r);
        self.dry_l.push(d_l);
        self.dry_r.push(d_r);
        self.ceilings.push(ceiling.gain);
        if self.peaking && !self.true_peak.sounding() {
            self.up = [[Halfband::default(); 2]; 2];
        }
        self.true_peak.tick(self.peaking);
        self.smooth.tick(self.smoothing);
        let env_db = self.detect(x_l, x_r, ceiling, release);
        self.stage.push(env_db, &self.env);
        self.former.push(env_db, &self.env);
        self.env.push(env_db);
    }

    fn detect(&mut self, x_l: f32, x_r: f32, ceiling: Ceiling, release: Release) -> f32 {
        let peak = self.peak(x_l, x_r);
        let wanted = if peak > ceiling.gain { (ceiling.db - 20.0 * peak.log10()).min(0.0) } else { 0.0 };
        let held = -(self.hold.greatest(f64::from(-wanted), release.hold) as f32);
        self.env_db = held.min(self.env_db + release.step);
        self.tail_db = (self.tail_db * release.tail_pole).min(release.tail_share * held);
        if self.tail_db > -TAIL_SNAP_DB {
            self.tail_db = 0.0;
        }
        self.env_db.min(self.tail_db)
    }

    fn peak(&mut self, x_l: f32, x_r: f32) -> f32 {
        let share = self.true_peak.share() as f32;
        let sample = x_l.abs().max(x_r.abs());
        if share <= 0.0 {
            return sample;
        }
        blend(sample, self.between(x_l, x_r), share)
    }

    fn between(&mut self, x_l: f32, x_r: f32) -> f32 {
        let mut peak = x_l.abs().max(x_r.abs());
        for (up, x) in self.up.iter_mut().zip([x_l, x_r]) {
            let [first, second] = up;
            let (a, b) = first.upsample(x);
            for half in [a, b] {
                let (c, d) = second.upsample(half);
                peak = peak.max(c.abs()).max(d.abs());
            }
        }
        peak
    }

    fn read(&self, stage: &Stage) -> ([f32; 2], [f32; 2], f32) {
        let lookahead = stage.lookahead;
        let (gain, reduced_db) = stage.gain(&self.env, self.smooth.share() as f32);
        let ceiling = self.ceilings.tap(lookahead);
        let limited = |x: f32| (x * gain).clamp(-ceiling, ceiling);
        ([limited(self.wet_l.tap(lookahead)), limited(self.wet_r.tap(lookahead))], [self.dry_l.tap(lookahead), self.dry_r.tap(lookahead)], reduced_db)
    }

    fn advance(&mut self, frame: Frame) {
        self.wet_l.push(frame.wet[0]);
        self.wet_r.push(frame.wet[1]);
        self.dry_l.push(frame.dry[0]);
        self.dry_r.push(frame.dry[1]);
    }
}

fn heard(route: Route, limiter: &Limiter, stage: &Stage, frame: Frame, ceiling: f32) -> ([f32; 2], f32) {
    let (wet, dry, reduced_db) = match route {
        Route::Plain => (frame.wet, frame.dry, 0.0),
        Route::Clip => {
            let peak = frame.wet[0].abs().max(frame.wet[1].abs());
            let reduced_db = if peak > ceiling { 20.0 * (peak / ceiling).log10() } else { 0.0 };
            (frame.wet.map(|x| x.clamp(-ceiling, ceiling)), frame.dry, reduced_db)
        }
        Route::Limit(_) => limiter.read(stage),
    };
    (std::array::from_fn(|side| dry[side] + frame.mix * (wet[side] - dry[side])), reduced_db)
}

pub struct Utility {
    sample_rate: f64,
    knob_coeff: f32,
    power_coeff: f32,
    compensation_coeff: f32,
    gain_db: f32,
    balance: f32,
    swap: f32,
    ceiling_db: f32,
    tail_ms: f32,
    lookahead: usize,
    mix: Mix,
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    side_hp: Biquad,
    width: f32,
    widened: Fade,
    plain: Fade,
    weighed: f32,
    power_m: f32,
    power_s: f32,
    compensation: f32,
    limiter: Limiter,
    route: Route,
    leaving: Option<(Route, Fade, bool)>,
    primed: bool,
    reduction_db: f32,
}

impl Unit for Utility {
    type Params = params::Utility;

    fn gauge(&self) -> f32 {
        let mix = f64::from(self.mix.z);
        diluted(self.reduction_db, 1.0 - mix, mix * dsp::db_to_gain(f64::from(self.gain_db)))
    }

    fn new(sample_rate: f64, max_frames: usize) -> Utility {
        let frames = max_frames.max(1);
        Utility {
            sample_rate,
            knob_coeff: dsp::smoothing(0.005, sample_rate) as f32,
            power_coeff: dsp::smoothing(POWER_SECONDS, sample_rate) as f32,
            compensation_coeff: dsp::smoothing(COMPENSATION_SECONDS, sample_rate) as f32,
            gain_db: 0.0,
            balance: 0.0,
            swap: 0.0,
            ceiling_db: 0.0,
            tail_ms: 0.0,
            lookahead: 1,
            mix: Mix::new(sample_rate),
            dry_l: vec![0.0; frames],
            dry_r: vec![0.0; frames],
            side_hp: Biquad::with(high_pass(SIDE_HP_HZ, FRAC_1_SQRT_2, sample_rate)),
            width: 1.0,
            widened: Fade::new(SWITCH_SECONDS, sample_rate),
            plain: Fade::new(SWITCH_SECONDS, sample_rate),
            weighed: 0.0,
            power_m: 0.0,
            power_s: 0.0,
            compensation: 1.0,
            limiter: Limiter::new(sample_rate, frames),
            route: Route::Plain,
            leaving: None,
            primed: false,
            reduction_db: 0.0,
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::Utility, wet: f32, _: &Clock) {
        let n = l.len().min(r.len()).min(self.dry_l.len());
        if n == 0 {
            return;
        }
        let (l, r) = (&mut l[..n], &mut r[..n]);
        dsp::sanitize(l, r);
        let width_target = p.width as f32;
        let wide = (width_target - 1.0).abs() >= WIDTH_EPSILON;
        if !self.primed {
            self.prime(p, width_target, wide);
        }
        self.dry_l[..n].copy_from_slice(l);
        self.dry_r[..n].copy_from_slice(r);
        if p.swap || self.swap > 0.0 {
            self.swap(l, r, p.swap);
        }
        if wide || self.widened.sounding() {
            if !self.widened.sounding() {
                self.width = 1.0;
            }
            self.widen(l, r, width_target, wide, p.plain);
        } else {
            self.narrow();
            self.plain.settle(p.plain);
        }
        self.finish(l, r, p, wet);
    }

    fn restart(&mut self) {
        let leaving = self.leaving.map_or(0, |(route, ..)| route.reach());
        let queued = self.lookahead.max(self.route.reach()).max(leaving).max(ring_frames(self.sample_rate));
        if !sounding(&self.limiter.dry_l, &self.limiter.dry_r, queued) && !sounding(&self.limiter.wet_l, &self.limiter.wet_r, queued) {
            self.narrow();
            self.limiter.on = false;
            self.mix = Mix::new(self.sample_rate);
            self.primed = false;
        }
    }
}

impl Utility {
    fn prime(&mut self, p: &params::Utility, width_target: f32, wide: bool) {
        self.gain_db = p.gain_db as f32;
        self.balance = p.balance as f32;
        self.swap = f32::from(u8::from(p.swap));
        self.ceiling_db = p.ceiling_db as f32;
        self.tail_ms = p.tail_ms as f32;
        self.width = width_target;
        self.widened.settle(wide);
        self.plain.settle(p.plain);
        self.route = Route::of(p, self.sample_rate);
        self.leaving = None;
        self.limiter.on = false;
        if let Route::Limit(lookahead) = self.route {
            self.limiter.arm(p, lookahead, dsp::db_to_gain(p.ceiling_db) as f32);
        }
        self.primed = true;
    }

    fn narrow(&mut self) {
        self.side_hp.reset();
        self.weighed = 0.0;
        self.power_m = 0.0;
        self.power_s = 0.0;
        self.compensation = 1.0;
    }

    fn swap(&mut self, l: &mut [f32], r: &mut [f32], on: bool) {
        let target = if on { 1.0 } else { 0.0 };
        let coeff = self.knob_coeff;
        let mut s = self.swap;
        for i in 0..l.len() {
            s += coeff * (target - s);
            if (target - s).abs() < SWAP_SNAP {
                s = target;
            }
            let (x_l, x_r) = (l[i], r[i]);
            l[i] = x_l + s * (x_r - x_l);
            r[i] = x_r + s * (x_l - x_r);
        }
        self.swap = s;
    }

    fn widen(&mut self, l: &mut [f32], r: &mut [f32], target: f32, wide: bool, plain: bool) {
        let (knob_coeff, power_coeff, compensation_coeff) = (self.knob_coeff, self.power_coeff, self.compensation_coeff);
        let mut width = self.width;
        let (mut weighed, mut power_m, mut power_s, mut compensation) = (self.weighed, self.power_m, self.power_s, self.compensation);
        for i in 0..l.len() {
            width += knob_coeff * (target - width);
            let widened = self.widened.tick(wide) as f32;
            let plainness = self.plain.tick(plain) as f32;
            let (x_l, x_r) = (l[i], r[i]);
            let mid = (x_l + x_r) * 0.5;
            let side = self.side_hp.tick(f64::from((x_l - x_r) * 0.5)) as f32;
            weighed += 1.0;
            let fresh = 1.0 / weighed;
            let share = power_coeff.max(fresh);
            power_m += share * (mid * mid + POWER_FLOOR - power_m);
            power_s += share * (side * side + POWER_FLOOR - power_s);
            let level = ((power_m + power_s) / (power_m + width * width * power_s)).sqrt().clamp(0.5, 1.25);
            compensation += compensation_coeff.max(fresh) * (level - compensation);
            let side = side * width;
            let (mut wide_l, mut wide_r) = ((mid + side) * compensation, (mid - side) * compensation);
            if plainness > 0.0 {
                let side = (x_l - x_r) * 0.5 * width;
                (wide_l, wide_r) = (blend(wide_l, mid + side, plainness), blend(wide_r, mid - side, plainness));
            }
            l[i] = blend(x_l, wide_l, widened);
            r[i] = blend(x_r, wide_r, widened);
        }
        self.width = width;
        self.weighed = weighed;
        self.power_m = power_m;
        self.power_s = power_s;
        self.compensation = compensation;
    }

    fn reroute(&mut self, p: &params::Utility, ceiling: Ceiling, release: Release) {
        let wanted = Route::of(p, self.sample_rate);
        if wanted == self.route {
            return;
        }
        match self.leaving.as_mut() {
            Some((leaving, _, rising)) if *leaving == wanted => {
                *leaving = self.route;
                self.route = wanted;
                *rising = !*rising;
                std::mem::swap(&mut self.limiter.stage, &mut self.limiter.former);
            }
            Some(_) => {}
            None => {
                let seconds = if wanted.latency() == self.route.latency() { SWITCH_SECONDS } else { RETIME_SECONDS };
                if self.route.limits() {
                    self.limiter.former.copy_from(&self.limiter.stage);
                }
                self.leaving = Some((self.route, Fade::new(seconds, self.sample_rate), true));
                self.route = wanted;
                if let Route::Limit(lookahead) = wanted {
                    if self.limiter.on {
                        self.limiter.stage.aim(lookahead, &self.limiter.env);
                    } else {
                        self.limiter.arm(p, lookahead, ceiling.gain);
                        self.limiter.prime(ceiling, release);
                    }
                }
            }
        }
    }

    fn land(&mut self) {
        self.leaving = None;
        if !self.route.limits() {
            self.limiter.on = false;
        }
    }

    fn finish(&mut self, l: &mut [f32], r: &mut [f32], p: &params::Utility, wet: f32) {
        let sample_rate = self.sample_rate;
        let (gain_target, balance_target) = (p.gain_db as f32, p.balance as f32);
        let (ceiling_target, tail_target) = (p.ceiling_db as f32, p.tail_ms as f32);
        let settled = Ceiling { db: ceiling_target, gain: dsp::db_to_gain(p.ceiling_db) as f32 };
        let release = Release::of(p, sample_rate);
        let ceiling_of = |db: f32| if db == ceiling_target { settled } else { Ceiling::of(db) };
        let release_of = |tail_ms: f32| if tail_ms == tail_target { release } else { release.tailed(tail_ms, sample_rate) };
        self.lookahead = p.lookahead_samples(sample_rate);
        self.limiter.aim(p);
        self.reroute(p, ceiling_of(self.ceiling_db), release_of(self.tail_ms));
        let knob_coeff = self.knob_coeff;
        let (mut gain_db, mut balance, mut deepest) = (self.gain_db, self.balance, 0.0f32);
        let (mut ceiling_db, mut tail_ms) = (self.ceiling_db, self.tail_ms);
        for i in 0..l.len() {
            gain_db += knob_coeff * (gain_target - gain_db);
            balance += knob_coeff * (balance_target - balance);
            ceiling_db = glided(ceiling_db, ceiling_target, knob_coeff, CEILING_SNAP_DB);
            tail_ms = glided(tail_ms, tail_target, knob_coeff, TAIL_TIME_SNAP_MS);
            let ceiling = ceiling_of(ceiling_db);
            let mix = self.mix.tick(wet);
            let gain = (gain_db * DB_TO_EXP2).exp2();
            let frame = Frame { wet: [l[i] * gain * (1.0 - balance.max(0.0)), r[i] * gain * (1.0 + balance.min(0.0))], dry: [self.dry_l[i], self.dry_r[i]], mix };
            if self.limiter.on {
                self.limiter.feed(frame, ceiling, release_of(tail_ms));
            } else {
                self.limiter.advance(frame);
            }
            let (mut out, mut reduced_db) = heard(self.route, &self.limiter, &self.limiter.stage, frame, ceiling.gain);
            let mut landed = false;
            if let Some((leaving, fade, rising)) = self.leaving.as_mut() {
                let share = fade.tick(*rising);
                let weight = (if *rising { share } else { 1.0 - share }) as f32;
                let (was, was_reduced_db) = heard(*leaving, &self.limiter, &self.limiter.former, frame, ceiling.gain);
                out = std::array::from_fn(|side| blend(was[side], out[side], weight));
                reduced_db = reduced_db.max(was_reduced_db);
                landed = fade.done(*rising);
            }
            if landed {
                self.land();
            }
            [l[i], r[i]] = out;
            deepest = deepest.max(reduced_db);
        }
        self.gain_db = gain_db;
        self.balance = balance;
        self.ceiling_db = ceiling_db;
        self.tail_ms = tail_ms;
        self.reduction_db = deepest;
    }
}
