use crate::lfo_shape::{Join, begun, seconds};
use crate::params::{self, DelayNRouting};
use crate::silence::Silence;
use crate::{Clock, Unit};
use sdk::division::{Division, LEAST_BPM};
use sdk::dsp::cut::{Corner, Cut, Warped};
use sdk::dsp::{self, Mix, Ring, SINC_HALF};

const GLIDE_SECONDS: f64 = 0.030;
const FADE_SECONDS: f64 = 0.030;
const FEEDBACK_CEILING: f64 = 0.985;
const FEEDBACK_CURVE: f64 = 0.65;
const WOW_HZ: f64 = 0.5;
const WOW_SHARE: f64 = 0.03;
const WOW_CAP_MS: f64 = 30.0;
const RIGHT_AHEAD: f64 = 0.25;
const TAIL_MS: f64 = 100.0;
const PASSBAND: f64 = 0.95;
const GUARD: usize = 2 * SINC_HALF + 4;
const TICKLE: f32 = 1e-25;

fn eased(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn loop_gain(feedback: f64) -> f64 {
    FEEDBACK_CEILING * feedback.clamp(0.0, 1.0).powf(FEEDBACK_CURVE)
}

#[derive(Clone, Copy)]
struct Knobs {
    feedback: f64,
    width: f64,
    wow: f64,
    low_cut: Corner,
    high_cut: Corner,
}

impl Knobs {
    fn of(p: &params::DelayN) -> Knobs {
        Knobs {
            feedback: loop_gain(p.feedback),
            width: p.width,
            wow: p.wow,
            low_cut: Corner::low(p.low_cut_hz, p.low_cut_slope),
            high_cut: Corner::high(p.high_cut_hz, p.high_cut_slope),
        }
    }

    fn glide(&mut self, target: &Knobs, a: f64) {
        self.feedback += a * (target.feedback - self.feedback);
        self.width += a * (target.width - self.width);
        self.wow += a * (target.wow - self.wow);
        self.low_cut.glide(&target.low_cut, a);
        self.high_cut.glide(&target.high_cut, a);
    }

    fn cuts(&self, sample_rate: f64) -> Cuts {
        Cuts { low: self.low_cut.warped(sample_rate), high: self.high_cut.warped(sample_rate) }
    }
}

struct Cuts {
    low: Warped,
    high: Warped,
}

struct Wow {
    depth: f64,
    cap: f64,
    sway: f64,
}

impl Wow {
    fn read(&self, time: f64) -> f64 {
        time + self.depth * (WOW_SHARE * time).min(self.cap) * self.sway
    }
}

struct Line {
    ring: Ring,
    filled: usize,
}

impl Line {
    fn new(samples: usize) -> Line {
        Line { ring: Ring::new(samples), filled: usize::MAX }
    }

    fn clear(&mut self) {
        for _ in 0..GUARD {
            self.ring.push(0.0);
        }
        self.filled = GUARD;
    }

    fn push(&mut self, x: f32) {
        self.ring.push(x);
        self.filled = self.filled.saturating_add(1);
    }

    fn read(&self, delay: f64) -> f64 {
        if delay.floor() as usize + SINC_HALF > self.filled { 0.0 } else { f64::from(self.ring.bandlimited(delay, PASSBAND)) }
    }
}

#[derive(Clone, Copy)]
struct Leaving {
    from: f64,
    done: usize,
}

#[derive(Clone, Copy)]
struct Heads {
    at: f64,
    leaving: Option<Leaving>,
}

impl Heads {
    fn heard(&mut self, line: &Line, aim: f64, wow: &Wow, span: usize) -> f64 {
        if self.leaving.is_none() && aim != self.at {
            self.leaving = Some(Leaving { from: self.at, done: 0 });
            self.at = aim;
        }
        let now = line.read(wow.read(self.at));
        let Some(leaving) = self.leaving.as_mut() else {
            return now;
        };
        leaving.done += 1;
        let was = line.read(wow.read(leaving.from));
        let share = eased(leaving.done as f64 / span as f64);
        if leaving.done >= span {
            self.leaving = None;
        }
        was + share * (now - was)
    }

    fn deepest(&self) -> f64 {
        self.leaving.map_or(self.at, |leaving| leaving.from.max(self.at))
    }
}

struct Side {
    line: Line,
    heads: Option<Heads>,
    low_cut: Cut,
    high_cut: Cut,
}

impl Side {
    fn new(samples: usize) -> Side {
        Side { line: Line::new(samples), heads: None, low_cut: Cut::LOW, high_cut: Cut::HIGH }
    }

    fn flush(&mut self) {
        self.line.clear();
        self.heads = None;
        self.low_cut = Cut::LOW;
        self.high_cut = Cut::HIGH;
    }

    fn heard(&mut self, aim: f64, wow: &Wow, span: usize) -> f64 {
        self.heads.get_or_insert(Heads { at: aim, leaving: None }).heard(&self.line, aim, wow, span)
    }

    fn cut(&mut self, x: f64, cuts: &Cuts) -> f64 {
        let cut = self.high_cut.tick(self.low_cut.tick(x, &cuts.low), &cuts.high);
        if x.is_finite() { cut } else { x }
    }

    fn deepest(&self) -> f64 {
        self.heads.map_or(0.0, |heads| heads.deepest())
    }
}

pub struct DelayN {
    sample_rate: f64,
    glide: f64,
    span: usize,
    longest: f64,
    wow_cap: f64,
    tail: f64,
    left: Side,
    right: Side,
    knobs: Option<Knobs>,
    pong: Option<f64>,
    phase: Option<f64>,
    join: Join,
    joining: bool,
    mix: Mix,
    forward: Mix,
    silence: Silence,
    reach: usize,
    tickle: f32,
    broken: bool,
}

impl DelayN {
    fn aim(&self, sync: bool, division: Division, time_ms: f64, clock: &Clock) -> f64 {
        let ms = if sync { clock.ms(division) } else { time_ms };
        (ms * self.sample_rate / 1000.0).min(self.longest)
    }
}

impl Unit for DelayN {
    type Params = params::DelayN;

    fn new(sample_rate: f64, _: usize) -> DelayN {
        let samples = |ms: f64| ms * sample_rate / 1000.0;
        let longest = samples(params::TIME_DIVISIONS.iter().map(|division| division.ms(LEAST_BPM)).fold(params::DelayN::MAX_TIME_MS, f64::max));
        let wow_cap = samples(WOW_CAP_MS);
        let room = (longest + wow_cap).ceil() as usize + SINC_HALF + GUARD;
        DelayN {
            sample_rate,
            glide: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            span: ((FADE_SECONDS * sample_rate).round() as usize).max(1),
            longest,
            wow_cap,
            tail: samples(TAIL_MS),
            left: Side::new(room),
            right: Side::new(room),
            knobs: None,
            pong: None,
            phase: None,
            join: Join::default(),
            joining: false,
            mix: Mix::new(sample_rate),
            forward: Mix::new(sample_rate),
            silence: Silence::default(),
            reach: 0,
            tickle: TICKLE,
            broken: false,
        }
    }

    fn restart(&mut self) {
        self.joining = true;
        if self.broken || self.silence.outlasted(self.reach) {
            self.left.flush();
            self.right.flush();
            (self.knobs, self.pong, self.phase, self.join, self.joining) = (None, None, None, Join::default(), false);
            self.mix = Mix::new(self.sample_rate);
            self.forward = Mix::new(self.sample_rate);
            self.tickle = TICKLE;
            self.broken = false;
        }
    }

    fn reach(&self) -> Option<usize> {
        Some(self.reach)
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::DelayN, wet: f32, clock: &Clock) {
        dsp::sanitize(l, r);
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        let sr = self.sample_rate;
        let target = Knobs::of(p);
        let mut knobs = self.knobs.unwrap_or(target);
        let aims = [self.aim(p.left_sync, p.left_division, p.left_time_ms, clock), self.aim(p.right_sync, p.right_division, p.right_time_ms, clock)];
        let bounce = if p.routing == DelayNRouting::PingPong { 1.0 } else { 0.0 };
        let mut pong = self.pong.unwrap_or(bounce);
        let mut phase = match self.phase {
            Some(phase) if !self.joining => phase,
            was => {
                let now = begun(0.0, seconds(clock) * WOW_HZ).1;
                if let Some(was) = was {
                    self.join.begin(was, now, sr);
                }
                now
            }
        };
        self.joining = false;
        let wet = wet.clamp(0.0, 1.0);
        let (glide, span, wow_cap) = (self.glide, self.span, self.wow_cap);
        let step = 1.0 / span as f64;
        let mut tickle = self.tickle;
        let mut quiet = 0;
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            tickle = -tickle;
            knobs.glide(&target, glide);
            pong += (bounce - pong).clamp(-step, step);
            let share = eased(pong);
            let swept = self.join.swept(phase);
            phase = dsp::wrap(phase + WOW_HZ / sr);
            let depth = knobs.wow * knobs.wow;
            let heard_l = self.left.heard(aims[0], &Wow { depth, cap: wow_cap, sway: dsp::sine(swept) }, span);
            let heard_r = self.right.heard(aims[1], &Wow { depth, cap: wow_cap, sway: dsp::sine(swept + RIGHT_AHEAD) }, span);
            let cuts = knobs.cuts(sr);
            let echo_l = self.left.cut(heard_l, &cuts);
            let echo_r = heard_r + (1.0 - share) * (self.right.cut(heard_r, &cuts) - heard_r);
            let (dry_l, dry_r) = (*xl, *xr);
            let (fed_l, fed_r) = (f64::from(dry_l), f64::from(dry_r));
            let g = knobs.feedback;
            let into_l = (1.0 - share) * (fed_l + g * echo_l) + share * (0.5 * (fed_l + fed_r) + g * echo_r);
            let into_r = (1.0 - share) * (fed_r + g * echo_r) + share * echo_l;
            let (into_l, into_r) = (into_l as f32 + tickle, into_r as f32 - tickle);
            self.left.line.push(into_l);
            self.right.line.push(into_r);
            let (echo_l, echo_r) = (echo_l as f32, echo_r as f32);
            let (wide_l, wide_r) = dsp::widen(echo_l, echo_r, knobs.width as f32);
            let mix = self.mix.tick(wet);
            let forward = self.forward.tick(p.forward as f32);
            [*xl, *xr] = [dry_l + mix * (forward * wide_l - dry_l), dry_r + mix * (forward * wide_r - dry_r)];
            quiet = if [dry_l, dry_r, into_l, into_r, echo_l, echo_r].into_iter().all(Silence::faint) { quiet + 1 } else { 0 };
            self.broken |= !(into_l.is_finite() && into_r.is_finite());
        }
        self.knobs = Some(knobs);
        self.pong = Some(pong);
        self.phase = Some(phase);
        self.tickle = tickle;
        self.reach = (self.left.deepest().max(self.right.deepest()) + wow_cap + self.tail).ceil() as usize + SINC_HALF;
        self.silence.passed(quiet, n);
    }
}
