use sdk::dsp::svf::{self, BiquadCoeffs};
use sdk::dsp::{self, Fade, Ring, Slide};
use crate::band_pass::BandPass;
use crate::compressor::{gain_reduction, slope_of};
use crate::params::{Channel, EQ_BANDS, EqBand, Shape};
use crate::silence::Silence;
use crate::{Clock, Unit, params};
use std::f64::consts::{FRAC_1_SQRT_2, LN_2, PI, TAU};

const GLIDE_SECONDS: f64 = 0.01;
const FADE_SECONDS: f64 = 0.02;
const HISTORY_SECONDS: f64 = 0.04;
const PLUS_STAGES: usize = 4;
const LEAD_STAGES: i32 = PLUS_STAGES as i32 - 1;
const STEEP_FLAT_Q: f64 = 0.75;
const SEARCH_STEPS: usize = 48;
const GOLDEN: f64 = 0.618_033_988_749_894_8;
const SCAN_LOW_HZ: f64 = 10.0;
const SCAN_TOP: f64 = 0.4999;
const SCAN_PER_OCTAVE: f64 = 24.0;
const MARK_REACH: f64 = LN_2 / 6.0;
const PASS_TOP: f64 = 0.45;
const TICKLE: f32 = 1e-25;
const SHELF_Q: f64 = FRAC_1_SQRT_2;
const HOP: usize = 16;
const SURROUND_Q: f64 = 0.7;
const SURROUND_SHARE: f64 = 0.5;
const SURROUND_FLOOR: f64 = 1e-3;
const POWER_EPS: f64 = 1e-30;
const SILENCE: f64 = 1e-10;
const RELEASE_PERIODS: f64 = 10.0;
const AVERAGE_CYCLES: f64 = 4.0;
const AVERAGE_LONGEST: f64 = 0.1;

#[derive(Clone, Copy, PartialEq)]
struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coeffs {
    const FLAT: Coeffs = Coeffs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };
    const ZERO: Coeffs = Coeffs { b0: 0.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    fn narrow(c: BiquadCoeffs) -> Coeffs {
        Coeffs { b0: c.b0 as f32, b1: c.b1 as f32, b2: c.b2 as f32, a1: c.a1 as f32, a2: c.a2 as f32 }
    }

    fn zip(self, other: Coeffs, f: impl Fn(f32, f32) -> f32) -> Coeffs {
        Coeffs { b0: f(self.b0, other.b0), b1: f(self.b1, other.b1), b2: f(self.b2, other.b2), a1: f(self.a1, other.a1), a2: f(self.a2, other.a2) }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Pair {
    lead: Coeffs,
    last: Coeffs,
}

impl Pair {
    const FLAT: Pair = Pair { lead: Coeffs::FLAT, last: Coeffs::FLAT };
    const ZERO: Pair = Pair { lead: Coeffs::ZERO, last: Coeffs::ZERO };

    fn both(c: Coeffs) -> Pair {
        Pair { lead: c, last: c }
    }

    fn narrow(sections: Sections) -> Pair {
        Pair { lead: Coeffs::narrow(sections.lead), last: Coeffs::narrow(sections.last) }
    }

    fn zip(self, other: Pair, f: impl Fn(f32, f32) -> f32 + Copy) -> Pair {
        Pair { lead: self.lead.zip(other.lead, f), last: self.last.zip(other.last, f) }
    }
}

#[derive(Clone, Copy)]
struct Glide {
    from: Pair,
    delta: Pair,
    target: Pair,
    run: Pair,
    steps: f32,
    left: usize,
}

impl Glide {
    const fn snap(target: Pair) -> Glide {
        Glide { from: target, delta: Pair::ZERO, target, run: target, steps: 0.0, left: 0 }
    }

    fn aim(&mut self, target: Pair, frames: usize) {
        if target == self.target {
            return;
        }
        let step = 1.0 / frames as f32;
        (self.from, self.delta, self.target, self.steps, self.left) = (self.run, target.zip(self.run, move |t, r| (t - r) * step), target, 0.0, frames);
    }

    fn next(&mut self) -> Pair {
        if self.left > 0 {
            self.left -= 1;
            self.steps += 1.0;
            let steps = self.steps;
            self.run = if self.left == 0 { self.target } else { self.from.zip(self.delta, move |from, delta| from + delta * steps) };
        }
        self.run
    }
}

fn frames_of(seconds: f64, sample_rate: f64) -> usize {
    ((seconds * sample_rate).round() as usize).max(1)
}

struct History {
    l: Ring,
    r: Ring,
    reach: usize,
}

impl History {
    fn new(sample_rate: f64) -> History {
        let reach = frames_of(HISTORY_SECONDS, sample_rate);
        History { l: Ring::new(reach), r: Ring::new(reach), reach }
    }

    fn push(&mut self, l: f32, r: f32) {
        self.l.push(l);
        self.r.push(r);
    }

    fn clear(&mut self) {
        self.l.clear();
        self.r.clear();
    }

    fn replay(&self, mut heard: impl FnMut(f32, f32)) {
        for delay in (1..=self.reach).rev() {
            heard(self.l.tap(delay), self.r.tap(delay));
        }
    }
}

fn crossfade(was: (f32, f32), now: (f32, f32), share: f32) -> (f32, f32) {
    let keep = 1.0 - share;
    (keep * was.0 + share * now.0, keep * was.1 + share * now.1)
}

#[derive(Clone, Copy)]
pub struct Sections {
    pub lead: BiquadCoeffs,
    pub last: BiquadCoeffs,
    pub stages: usize,
}

impl Sections {
    fn one(c: BiquadCoeffs) -> Sections {
        Sections { lead: c, last: c, stages: 1 }
    }

    pub fn magnitude_db(&self, hz: f64, sample_rate: f64) -> f64 {
        self.lead.magnitude_db(hz, sample_rate) * (self.stages - 1) as f64 + self.last.magnitude_db(hz, sample_rate)
    }

    fn power(&self, turn: &Turn) -> f64 {
        turn.power(&self.lead).powi(self.stages as i32 - 1) * turn.power(&self.last)
    }
}

struct Turn {
    cos1: f64,
    sin1: f64,
    cos2: f64,
    sin2: f64,
}

impl Turn {
    fn at(hz: f64, sample_rate: f64) -> Turn {
        let w = TAU * hz / sample_rate;
        Turn { cos1: w.cos(), sin1: w.sin(), cos2: (2.0 * w).cos(), sin2: (2.0 * w).sin() }
    }

    fn response(&self, c: &BiquadCoeffs) -> (f64, f64) {
        let (top_re, top_im) = (c.b0 + c.b1 * self.cos1 + c.b2 * self.cos2, -c.b1 * self.sin1 - c.b2 * self.sin2);
        let (low_re, low_im) = (1.0 + c.a1 * self.cos1 + c.a2 * self.cos2, -c.a1 * self.sin1 - c.a2 * self.sin2);
        let size = (low_re * low_re + low_im * low_im).max(f64::MIN_POSITIVE);
        ((top_re * low_re + top_im * low_im) / size, (top_im * low_re - top_re * low_im) / size)
    }

    fn power(&self, c: &BiquadCoeffs) -> f64 {
        let (re, im) = self.response(c);
        re * re + im * im
    }
}

fn resonance(q: f64) -> f64 {
    if q <= FRAC_1_SQRT_2 { 1.0 } else { q / (1.0 - 0.25 / (q * q)).sqrt() }
}

fn steep_rise(q: f64) -> f64 {
    resonance(q.min(STEEP_FLAT_Q)).powi(LEAD_STAGES) * resonance(q)
}

fn ceiling() -> f64 {
    steep_rise(Shape::HighPassPlus.max_q())
}

fn spread(x: f64, q: f64) -> f64 {
    (1.0 - x) * (1.0 - x) + x / (q * q)
}

fn most(f: impl Fn(f64) -> f64, mut low: f64, mut high: f64) -> f64 {
    let mut a = high - GOLDEN * (high - low);
    let mut b = low + GOLDEN * (high - low);
    let (mut fa, mut fb) = (f(a), f(b));
    let mut best = fa.max(fb);
    for _ in 0..SEARCH_STEPS {
        if fa > fb {
            (high, b, fb) = (b, a, fa);
            a = high - GOLDEN * (high - low);
            fa = f(a);
            best = best.max(fa);
        } else {
            (low, a, fa) = (a, b, fb);
            b = low + GOLDEN * (high - low);
            fb = f(b);
            best = best.max(fb);
        }
    }
    best
}

fn steep_peak(last: f64) -> f64 {
    most(|x| 1.0 / (spread(x, last) * spread(x, STEEP_FLAT_Q).powi(LEAD_STAGES)), 0.0, 1.0).sqrt()
}

fn steep_q(q: f64) -> f64 {
    if q <= STEEP_FLAT_Q {
        return q;
    }
    let aim = steep_rise(q);
    let (mut low, mut high) = (q, aim / STEEP_FLAT_Q.powi(LEAD_STAGES));
    for _ in 0..SEARCH_STEPS {
        let mid = (low * high).sqrt();
        if steep_peak(mid) < aim { low = mid } else { high = mid }
    }
    low
}

fn rise(band: &EqBand, sample_rate: f64) -> f64 {
    let (_, q) = clamped(band, sample_rate);
    match band.shape {
        Shape::HighPass | Shape::LowPass | Shape::LowShelfQ | Shape::HighShelfQ => resonance(q),
        Shape::HighPassPlus | Shape::LowPassPlus => steep_rise(q),
        Shape::LowShelf | Shape::HighShelf | Shape::Bell | Shape::Notch => 1.0,
    }
}

fn stages(shape: Shape) -> usize {
    if shape.is_plus() { PLUS_STAGES } else { 1 }
}

fn clamped(band: &EqBand, sample_rate: f64) -> (f64, f64) {
    (band.hz.min((0.45 * sample_rate).min(20_000.0)).max(20.0), band.q.clamp(0.1, band.shape.max_q()))
}

fn stacked(band: &EqBand, sample_rate: f64, section: impl Fn(f64, f64) -> BiquadCoeffs) -> Sections {
    let (hz, q) = clamped(band, sample_rate);
    if band.shape.is_plus() { Sections { lead: section(hz, q.min(STEEP_FLAT_Q)), last: section(hz, steep_q(q)), stages: PLUS_STAGES } } else { Sections::one(section(hz, q)) }
}

pub fn listen(band: &EqBand, sample_rate: f64) -> Sections {
    stacked(band, sample_rate, |hz, q| match band.shape {
        Shape::HighPass | Shape::HighPassPlus | Shape::LowShelfQ => svf::low_pass(hz, q, sample_rate),
        Shape::LowPass | Shape::LowPassPlus | Shape::HighShelfQ => svf::high_pass(hz, q, sample_rate),
        Shape::LowShelf => svf::low_pass(hz, SHELF_Q, sample_rate),
        Shape::HighShelf => svf::high_pass(hz, SHELF_Q, sample_rate),
        Shape::Bell | Shape::Notch => svf::band_pass(hz, q, sample_rate),
    })
}

fn coefficients(band: &EqBand, scale: f64, sample_rate: f64) -> Pair {
    Pair::narrow(design(band, band.gain_db * scale, sample_rate))
}

pub fn design(band: &EqBand, gain_db: f64, sample_rate: f64) -> Sections {
    stacked(band, sample_rate, |hz, q| match band.shape {
        Shape::HighPass | Shape::HighPassPlus => svf::high_pass(hz, q, sample_rate),
        Shape::LowShelf => svf::low_shelf(gain_db, hz, sample_rate),
        Shape::LowShelfQ => svf::low_shelf_q(gain_db, hz, q, sample_rate),
        Shape::Bell => svf::bell(hz, q, gain_db, sample_rate),
        Shape::Notch => svf::notch(hz, q, sample_rate),
        Shape::HighShelf => svf::high_shelf(gain_db, hz, sample_rate),
        Shape::HighShelfQ => svf::high_shelf_q(gain_db, hz, q, sample_rate),
        Shape::LowPass | Shape::LowPassPlus => svf::low_pass(hz, q, sample_rate),
    })
}

fn shaped(band: &EqBand, gain_db: f64, sample_rate: f64) -> Coeffs {
    Coeffs::narrow(design(band, gain_db, sample_rate).last)
}

struct Part {
    sections: Sections,
    hz: f64,
    floor: f64,
    channel: Channel,
}

impl Part {
    fn shaping(band: &EqBand, scale: f64, sample_rate: f64) -> Part {
        let gain_db = band.gain_db * scale;
        let floor = if band.shape.has_gain() { dsp::db_to_gain(2.0 * gain_db.max(0.0)) } else { 1.0 };
        Part { sections: design(band, gain_db, sample_rate), hz: clamped(band, sample_rate).0, floor, channel: band.channel }
    }

    fn heard(band: &EqBand, sample_rate: f64) -> Part {
        Part { sections: listen(band, sample_rate), hz: clamped(band, sample_rate).0, floor: 1.0, channel: band.channel }
    }

    fn lift(&self, turn: &Turn) -> f64 {
        (self.sections.power(turn) / self.floor).max(1.0)
    }
}

struct Passing {
    coeffs: BiquadCoeffs,
    gain: f64,
    hz: f64,
}

fn passing(pass: &params::BandPass, sample_rate: f64) -> [Option<Passing>; params::PASS_BANDS] {
    pass.bands.map(|band| {
        let hz = band.hz.min(PASS_TOP * sample_rate);
        (pass.on && band.level > 0.0).then(|| Passing { coeffs: svf::band_pass(hz, band.q, sample_rate), gain: band.level * band.q, hz })
    })
}

fn loudest(excess: impl Fn(f64) -> f64, marks: impl Iterator<Item = f64>, sample_rate: f64) -> f64 {
    let (low, high) = (SCAN_LOW_HZ.ln(), (SCAN_TOP * sample_rate).ln());
    let step = LN_2 / SCAN_PER_OCTAVE;
    let at = |ln_hz: f64| excess(ln_hz.exp());
    let (mut best, mut best_at, mut ln_hz) = (f64::NEG_INFINITY, low, low);
    while ln_hz < high {
        let level = at(ln_hz);
        if level > best {
            (best, best_at) = (level, ln_hz);
        }
        ln_hz += step;
    }
    let around = |centre: f64, reach: f64| most(at, (centre - reach).max(low), (centre + reach).min(high));
    marks.map(|hz| around(hz.ln(), MARK_REACH)).fold(around(best_at, step), f64::max).max(best)
}

pub fn headroom(eq: &params::Eq, sample_rate: f64) -> f64 {
    let top = ceiling();
    let soloed = eq.solo.and_then(|at| eq.bands.get(at)).filter(|band| band.on);
    let passes = passing(&eq.pass, sample_rate);
    let pass_rise = passes.iter().flatten().map(|passing| passing.gain).sum::<f64>().max(1.0);
    let rises: f64 = eq.bands.iter().filter(|band| band.on).chain(soloed).map(|band| rise(band, sample_rate)).product();
    if rises * pass_rise <= top {
        return 1.0;
    }
    let parts = eq.bands.map(|band| band.on.then(|| Part::shaping(&band, eq.scale, sample_rate)));
    let heard = soloed.map(|band| Part::heard(band, sample_rate));
    let excess = |hz: f64| {
        let turn = Turn::at(hz, sample_rate);
        let summed = passes.iter().flatten().fold((0.0, 0.0), |(re, im), passing| {
            let (band_re, band_im) = turn.response(&passing.coeffs);
            (re + passing.gain * band_re, im + passing.gain * band_im)
        });
        let pass_lift = (summed.0 * summed.0 + summed.1 * summed.1).max(1.0);
        let mut lanes = [pass_lift; 2];
        for part in parts.iter().flatten() {
            let lift = part.lift(&turn);
            match part.channel {
                Channel::Stereo => lanes.iter_mut().for_each(|lane| *lane *= lift),
                Channel::Mid => lanes[0] *= lift,
                Channel::Side => lanes[1] *= lift,
            }
        }
        let shaped = lanes[0].max(lanes[1]);
        heard.as_ref().map_or(shaped, |part| shaped.max(pass_lift * part.lift(&turn)))
    };
    let marks = parts.iter().chain([&heard]).flatten().map(|part| part.hz).chain(passes.iter().flatten().map(|passing| passing.hz));
    let peak = loudest(excess, marks, sample_rate).sqrt();
    (top / peak).min(1.0)
}

struct Pad {
    slide: Slide,
    then: f32,
    wait: usize,
    hold: usize,
}

impl Pad {
    fn new(sample_rate: f64) -> Pad {
        Pad { slide: Slide::new(1.0, GLIDE_SECONDS, sample_rate), then: 1.0, wait: 0, hold: frames_of(FADE_SECONDS, sample_rate) }
    }

    fn snap(&mut self, value: f32) {
        self.slide.snap(value);
        (self.then, self.wait) = (value, 0);
    }

    fn aim(&mut self, value: f32) {
        self.then = value;
        if value <= self.slide.target() {
            self.slide.aim(value);
            self.wait = 0;
        } else {
            self.wait = self.hold;
        }
    }

    fn tick(&mut self) -> f32 {
        if self.wait > 0 {
            self.wait -= 1;
            if self.wait == 0 {
                self.slide.aim(self.then);
            }
        }
        self.slide.tick()
    }
}

fn surround_q(q: f64) -> f64 {
    SURROUND_Q.min(q * SURROUND_SHARE)
}

fn noise_gain(c: &BiquadCoeffs) -> f64 {
    let (a1, a2) = (c.a1, c.a2);
    let d = (1.0 - a2) * ((1.0 + a2) * (1.0 + a2) - a1 * a1);
    let r0 = (1.0 + a2) / d;
    let r1 = -a1 / d;
    let r2 = (a1 * a1 - a2 * (1.0 + a2)) / d;
    (c.b0 * c.b0 + c.b1 * c.b1 + c.b2 * c.b2) * r0 + 2.0 * (c.b0 * c.b1 + c.b1 * c.b2) * r1 + 2.0 * c.b0 * c.b2 * r2
}

#[derive(Clone, Copy, Default)]
struct Stage {
    s1: f32,
    s2: f32,
}

impl Stage {
    fn tick(&mut self, x: f32, c: Coeffs) -> f32 {
        let y = c.b0 * x + self.s1;
        self.s1 = c.b1 * x - c.a1 * y + self.s2;
        self.s2 = c.b2 * x - c.a2 * y;
        y
    }
}

fn cascade(stages: &mut [Stage], x: f32, c: Pair) -> f32 {
    let Some((last, leading)) = stages.split_last_mut() else { return x };
    let y = leading.iter_mut().fold(x, |y, stage| stage.tick(y, c.lead));
    last.tick(y, c.last)
}

struct Block {
    scale: f64,
    sample_rate: f64,
    glide: usize,
    tickle: f32,
    fresh: bool,
    rescaled: bool,
}

#[derive(Clone, Copy)]
struct Law {
    power: f64,
    attack: f64,
    release: f64,
    threshold_db: f64,
    slope: f64,
    knee_db: f64,
    range_db: f64,
    sign: f64,
    offset_db: f64,
    link: f64,
    weight: [f64; 2],
}

impl Law {
    const REST: Law = Law { power: 1.0, attack: 0.0, release: 0.0, threshold_db: 0.0, slope: 0.0, knee_db: 0.0, range_db: 0.0, sign: 1.0, offset_db: 0.0, link: 1.0, weight: [1.0, 1.0] };

    fn of(band: &EqBand, scale: f64, share: f64, sample_rate: f64) -> Law {
        let (hz, q) = clamped(band, sample_rate);
        let spread = (1000.0 / hz).sqrt();
        let attack = (band.attack_ms * 0.001 * spread).max(q / (PI * hz));
        let release = (band.release_ms * 0.001 * spread).max(RELEASE_PERIODS / hz);
        let average = attack.max((AVERAGE_CYCLES * q / hz).min(AVERAGE_LONGEST));
        let hop = HOP as f64;
        Law {
            power: dsp::smoothing(average, sample_rate),
            attack: (-hop / (attack * sample_rate)).exp(),
            release: (-hop / (release * sample_rate)).exp(),
            threshold_db: band.threshold_db,
            slope: slope_of(band.ratio),
            knee_db: band.knee_db,
            range_db: (band.gain_db * scale).abs(),
            sign: if band.gain_db < 0.0 { -1.0 } else { 1.0 },
            offset_db: 10.0 * ((1.0 - share) / share).log10(),
            link: band.link,
            weight: [(1.0 - band.balance).min(1.0), (1.0 + band.balance).min(1.0)],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Tuning {
    band: EqBand,
    scale: f64,
}

impl Tuning {
    fn toward(&self, to: &Tuning, share: f64) -> Tuning {
        let line = |was: f64, aim: f64| was + share * (aim - was);
        let bend = |was: f64, aim: f64| was * (aim / was).powf(share);
        let (from, aim) = (&self.band, &to.band);
        let band = EqBand {
            hz: bend(from.hz, aim.hz),
            q: bend(from.q, aim.q),
            gain_db: line(from.gain_db * self.scale, aim.gain_db * to.scale),
            threshold_db: line(from.threshold_db, aim.threshold_db),
            ratio: bend(from.ratio, aim.ratio),
            knee_db: line(from.knee_db, aim.knee_db),
            attack_ms: bend(from.attack_ms, aim.attack_ms),
            release_ms: bend(from.release_ms, aim.release_ms),
            link: line(from.link, aim.link),
            balance: line(from.balance, aim.balance),
            ..*aim
        };
        Tuning { band, scale: 1.0 }
    }
}

struct Dynamic {
    sample_rate: f64,
    law: Law,
    narrow: Coeffs,
    wide: Coeffs,
    tuning: Tuning,
    from: Tuning,
    to: Tuning,
    left: usize,
    span: usize,
    ears: [[Stage; 2]; 2],
    power: [[f64; 2]; 2],
    held: [f64; 2],
    env: [f64; 2],
    run: [Coeffs; 2],
    delta: [Coeffs; 2],
    countdown: usize,
}

impl Dynamic {
    fn new(band: EqBand, sample_rate: f64) -> Dynamic {
        let tuning = Tuning { band, scale: 1.0 };
        Dynamic {
            sample_rate,
            law: Law::REST,
            narrow: Coeffs::FLAT,
            wide: Coeffs::FLAT,
            tuning,
            from: tuning,
            to: tuning,
            left: 0,
            span: 1,
            ears: [[Stage::default(); 2]; 2],
            power: [[0.0; 2]; 2],
            held: [0.0; 2],
            env: [0.0; 2],
            run: [Coeffs::FLAT; 2],
            delta: [Coeffs::ZERO; 2],
            countdown: HOP,
        }
    }

    fn tune(&mut self, tuning: Tuning) {
        let (hz, q) = clamped(&tuning.band, self.sample_rate);
        let narrow = svf::band_pass(hz, q, self.sample_rate);
        let wide = svf::band_pass(hz, surround_q(q), self.sample_rate);
        self.law = Law::of(&tuning.band, tuning.scale, noise_gain(&narrow) / noise_gain(&wide), self.sample_rate);
        self.narrow = Coeffs::narrow(narrow);
        self.wide = Coeffs::narrow(wide);
        self.tuning = tuning;
    }

    fn retune(&mut self, band: &EqBand, scale: f64) {
        let tuning = Tuning { band: *band, scale };
        (self.from, self.to, self.left) = (tuning, tuning, 0);
        self.tune(tuning);
    }

    fn steer(&mut self, band: &EqBand, scale: f64, frames: usize) {
        let to = Tuning { band: *band, scale };
        if to != self.to {
            (self.from, self.to, self.span, self.left) = (self.tuning, to, frames, frames);
        }
    }

    fn glide(&mut self) {
        if self.left == 0 {
            return;
        }
        self.left = self.left.saturating_sub(HOP);
        let tuning = if self.left == 0 { self.to } else { self.from.toward(&self.to, 1.0 - self.left as f64 / self.span as f64) };
        self.tune(tuning);
    }

    fn reset(&mut self) {
        self.ears = [[Stage::default(); 2]; 2];
        self.power = [[0.0; 2]; 2];
        self.held = [0.0; 2];
        self.env = [0.0; 2];
        self.run = [shaped(&self.tuning.band, 0.0, self.sample_rate); 2];
        self.delta = [Coeffs::ZERO; 2];
        self.countdown = HOP;
    }

    fn hear(&mut self, channel: usize, x: f32) {
        let [narrow, wide] = &mut self.ears[channel];
        let n = f64::from(narrow.tick(x, self.narrow));
        let w = f64::from(wide.tick(x, self.wide));
        let [heard_narrow, heard_wide] = &mut self.power[channel];
        *heard_narrow += self.law.power * (n * n - *heard_narrow);
        *heard_wide += self.law.power * (w * w - *heard_wide);
    }

    fn cut_db(&mut self, channel: usize, narrow: f64, wide: f64) -> f64 {
        let law = self.law;
        let over = if wide < SILENCE {
            0.0
        } else {
            let surround = (wide - narrow).max(wide * SURROUND_FLOOR);
            let level_db = 10.0 * ((narrow + POWER_EPS) / surround).log10() + law.offset_db;
            gain_reduction(level_db, law.threshold_db, law.slope, law.knee_db)
        };
        let held = over.max(law.release * self.held[channel] + (1.0 - law.release) * over);
        self.held[channel] = held;
        self.env[channel] = law.attack * self.env[channel] + (1.0 - law.attack) * held;
        self.env[channel].min(law.range_db) * law.weight[channel]
    }

    fn aim(&mut self, channels: usize) {
        self.glide();
        let mean = [0.5 * (self.power[0][0] + self.power[1][0]), 0.5 * (self.power[0][1] + self.power[1][1])];
        let step = 1.0 / HOP as f32;
        for channel in 0..channels {
            let [mut narrow, mut wide] = self.power[channel];
            if channels == 2 {
                narrow += self.law.link * (mean[0] - narrow);
                wide += self.law.link * (mean[1] - wide);
            }
            let cut = self.cut_db(channel, narrow, wide);
            let target = shaped(&self.tuning.band, self.law.sign * cut, self.sample_rate);
            self.delta[channel] = target.zip(self.run[channel], |t, r| (t - r) * step);
        }
        self.countdown = HOP;
    }

    fn advance(&mut self, channels: usize) {
        if self.countdown == 0 {
            self.aim(channels);
        }
        self.countdown -= 1;
        for (run, delta) in self.run.iter_mut().zip(&self.delta).take(channels) {
            *run = run.zip(*delta, |c, d| c + d);
        }
    }
}

struct Voice {
    applied: EqBand,
    glide: Glide,
    left: [Stage; PLUS_STAGES],
    right: [Stage; PLUS_STAGES],
    dynamic: Dynamic,
}

impl Voice {
    fn idle(applied: EqBand, sample_rate: f64) -> Voice {
        Voice { applied, glide: Glide::snap(Pair::FLAT), left: [Stage::default(); PLUS_STAGES], right: [Stage::default(); PLUS_STAGES], dynamic: Dynamic::new(applied, sample_rate) }
    }

    fn new(applied: EqBand, block: &Block) -> Voice {
        let mut voice = Voice::idle(applied, block.sample_rate);
        voice.glide = Glide::snap(coefficients(&applied, block.scale, block.sample_rate));
        if applied.moving() {
            voice.dynamic.retune(&applied, block.scale);
            voice.dynamic.reset();
        }
        voice
    }

    fn primed(applied: EqBand, block: &Block, history: &History) -> Voice {
        let mut voice = Voice::new(applied, block);
        history.replay(|l, r| {
            voice.tick(l, r, block.tickle, 1.0);
        });
        voice
    }

    fn fits(&self, next: &EqBand) -> bool {
        next.shape == self.applied.shape && next.channel == self.applied.channel && next.moving() == self.applied.moving()
    }

    fn retarget(&mut self, next: EqBand, block: &Block) {
        self.glide.aim(coefficients(&next, block.scale, block.sample_rate), block.glide);
        if next.moving() {
            self.dynamic.steer(&next, block.scale, block.glide);
        }
        self.applied = next;
    }

    fn stages(&self) -> usize {
        stages(self.applied.shape)
    }

    fn clear(&mut self) {
        self.left = [Stage::default(); PLUS_STAGES];
        self.right = [Stage::default(); PLUS_STAGES];
        if self.applied.moving() {
            self.dynamic.reset();
        }
    }

    fn tick(&mut self, l: f32, r: f32, tickle: f32, blend: f32) -> (f32, f32) {
        let coeffs = self.glide.next();
        if self.applied.moving() {
            return self.tick_moving(l, r, tickle, blend);
        }
        let stages = self.stages();
        let dry = 1.0 - blend;
        match self.applied.channel {
            Channel::Stereo => {
                let (in_l, in_r) = (l + tickle, r + tickle);
                let out_l = cascade(&mut self.left[..stages], in_l, coeffs);
                let out_r = cascade(&mut self.right[..stages], in_r, coeffs);
                (dry * in_l + blend * out_l, dry * in_r + blend * out_r)
            }
            channel => {
                let mid = 0.5 * (l + r);
                let side = 0.5 * (l - r);
                let (input, keep) = if channel == Channel::Mid { (mid + tickle, side) } else { (side + tickle, mid) };
                let out = cascade(&mut self.left[..stages], input, coeffs);
                let filtered = dry * input + blend * out;
                let (mid, side) = if channel == Channel::Mid { (filtered, keep) } else { (keep, filtered) };
                (mid + side, mid - side)
            }
        }
    }

    fn tick_moving(&mut self, l: f32, r: f32, tickle: f32, blend: f32) -> (f32, f32) {
        let stages = self.stages();
        let dry = 1.0 - blend;
        match self.applied.channel {
            Channel::Stereo => {
                let (in_l, in_r) = (l + tickle, r + tickle);
                self.dynamic.hear(0, in_l);
                self.dynamic.hear(1, in_r);
                self.dynamic.advance(2);
                let out_l = cascade(&mut self.left[..stages], in_l, Pair::both(self.dynamic.run[0]));
                let out_r = cascade(&mut self.right[..stages], in_r, Pair::both(self.dynamic.run[1]));
                (dry * in_l + blend * out_l, dry * in_r + blend * out_r)
            }
            channel => {
                let mid = 0.5 * (l + r);
                let side = 0.5 * (l - r);
                let (input, keep) = if channel == Channel::Mid { (mid + tickle, side) } else { (side + tickle, mid) };
                self.dynamic.hear(0, input);
                self.dynamic.advance(1);
                let out = cascade(&mut self.left[..stages], input, Pair::both(self.dynamic.run[0]));
                let filtered = dry * input + blend * out;
                let (mid, side) = if channel == Channel::Mid { (filtered, keep) } else { (keep, filtered) };
                (mid + side, mid - side)
            }
        }
    }
}

struct Band {
    voice: Voice,
    leaving: Option<Voice>,
    swap: Fade,
    on: bool,
    blend: Fade,
}

impl Band {
    fn new(applied: EqBand, sample_rate: f64) -> Band {
        let fade = Fade::new(FADE_SECONDS, sample_rate);
        Band { voice: Voice::idle(applied, sample_rate), leaving: None, swap: fade, on: applied.on, blend: fade }
    }

    fn prepare(&mut self, next: EqBand, block: &Block, history: &History) {
        self.on = next.on;
        if block.fresh {
            self.voice = Voice::new(next, block);
            self.leaving = None;
            self.blend.settle(next.on);
        } else if self.voice.fits(&next) {
            if block.rescaled || next != self.voice.applied {
                self.voice.retarget(next, block);
            }
        } else if self.leaving.is_none() {
            let entering = Voice::primed(next, block, history);
            self.leaving = Some(std::mem::replace(&mut self.voice, entering));
            self.swap.restart();
        }
    }

    fn tick(&mut self, l: f32, r: f32, tickle: f32) -> (f32, f32) {
        let blend = self.blend.tick(self.on) as f32;
        let now = self.voice.tick(l, r, tickle, blend);
        let Some(leaving) = self.leaving.as_mut() else {
            return now;
        };
        let was = leaving.tick(l, r, tickle, blend);
        let share = self.swap.tick(true) as f32;
        if self.swap.done(true) {
            self.leaving = None;
        }
        crossfade(was, now, share)
    }

    fn clear(&mut self) {
        self.voice.clear();
        self.leaving = None;
    }

    fn sounds(&self) -> bool {
        self.on || self.blend.sounding()
    }
}

struct Hearing {
    index: usize,
    applied: EqBand,
    glide: Glide,
    left: [Stage; PLUS_STAGES],
    right: [Stage; PLUS_STAGES],
}

impl Hearing {
    fn new(index: usize, applied: EqBand, block: &Block) -> Hearing {
        Hearing { index, applied, glide: Glide::snap(Pair::narrow(listen(&applied, block.sample_rate))), left: [Stage::default(); PLUS_STAGES], right: [Stage::default(); PLUS_STAGES] }
    }

    fn primed(index: usize, applied: EqBand, block: &Block, history: &History) -> Hearing {
        let mut hearing = Hearing::new(index, applied, block);
        history.replay(|l, r| {
            hearing.tick(l, r, block.tickle);
        });
        hearing
    }

    fn fits(&self, index: usize, next: &EqBand) -> bool {
        index == self.index && next.shape == self.applied.shape && next.channel == self.applied.channel
    }

    fn retarget(&mut self, next: EqBand, block: &Block) {
        self.glide.aim(Pair::narrow(listen(&next, block.sample_rate)), block.glide);
        self.applied = next;
    }

    fn clear(&mut self) {
        self.left = [Stage::default(); PLUS_STAGES];
        self.right = [Stage::default(); PLUS_STAGES];
    }

    fn tick(&mut self, dry_l: f32, dry_r: f32, tickle: f32) -> (f32, f32) {
        let coeffs = self.glide.next();
        let stages = stages(self.applied.shape);
        match self.applied.channel {
            Channel::Stereo => (cascade(&mut self.left[..stages], dry_l + tickle, coeffs), cascade(&mut self.right[..stages], dry_r + tickle, coeffs)),
            Channel::Mid => {
                let mid = cascade(&mut self.left[..stages], 0.5 * (dry_l + dry_r) + tickle, coeffs);
                (mid, mid)
            }
            Channel::Side => {
                let side = cascade(&mut self.left[..stages], 0.5 * (dry_l - dry_r) + tickle, coeffs);
                (side, -side)
            }
        }
    }
}

struct Listen {
    hearing: Option<Hearing>,
    leaving: Option<Hearing>,
    swap: Fade,
    heard: bool,
    blend: Fade,
}

impl Listen {
    fn new(sample_rate: f64) -> Listen {
        let fade = Fade::new(FADE_SECONDS, sample_rate);
        Listen { hearing: None, leaving: None, swap: fade, heard: false, blend: fade }
    }

    fn prepare(&mut self, next: Option<(usize, EqBand)>, block: &Block, history: &History) {
        self.heard = next.is_some();
        if block.fresh {
            self.hearing = next.map(|(index, band)| Hearing::new(index, band, block));
            self.leaving = None;
            self.blend.settle(self.heard);
            return;
        }
        let Some((index, band)) = next else {
            return;
        };
        match self.hearing.as_mut() {
            None => self.hearing = Some(Hearing::primed(index, band, block, history)),
            Some(hearing) if hearing.fits(index, &band) => {
                if hearing.applied != band {
                    hearing.retarget(band, block);
                }
            }
            Some(_) => {
                if self.leaving.is_none() {
                    self.leaving = self.hearing.replace(Hearing::primed(index, band, block, history));
                    self.swap.restart();
                }
            }
        }
    }

    fn tick(&mut self, dry_l: f32, dry_r: f32, eq_l: f32, eq_r: f32, tickle: f32) -> (f32, f32) {
        let Some(hearing) = self.hearing.as_mut() else {
            return (eq_l, eq_r);
        };
        let blend = self.blend.tick(self.heard) as f32;
        let mut heard = hearing.tick(dry_l, dry_r, tickle);
        if let Some(leaving) = self.leaving.as_mut() {
            heard = crossfade(leaving.tick(dry_l, dry_r, tickle), heard, self.swap.tick(true) as f32);
            if self.swap.done(true) {
                self.leaving = None;
            }
        }
        if !self.blend.sounding() {
            (self.hearing, self.leaving) = (None, None);
        }
        let keep = 1.0 - blend;
        (keep * eq_l + blend * heard.0, keep * eq_r + blend * heard.1)
    }

    fn clear(&mut self) {
        if let Some(hearing) = self.hearing.as_mut() {
            hearing.clear();
        }
        self.leaving = None;
    }

    fn sounds(&self) -> bool {
        self.hearing.is_some()
    }
}

fn shape(bands: &mut [Band; EQ_BANDS], histories: &mut [History], listen: &mut Listen, l: f32, r: f32, tickle: f32) -> (f32, f32) {
    let (mut x_l, mut x_r) = (l, r);
    for (band, history) in bands.iter_mut().zip(histories.iter_mut()) {
        history.push(x_l, x_r);
        (x_l, x_r) = band.tick(x_l, x_r, tickle);
    }
    let (out_l, out_r) = listen.tick(l, r, x_l, x_r, tickle);
    if (out_l * out_l + out_r * out_r).is_finite() {
        return (out_l, out_r);
    }
    for band in bands {
        band.clear();
    }
    for history in histories {
        history.clear();
    }
    listen.clear();
    (0.0, 0.0)
}

pub struct Eq {
    sample_rate: f64,
    glide: usize,
    bands: [Band; EQ_BANDS],
    histories: Vec<History>,
    listen: Listen,
    padded: Option<params::Eq>,
    headroom: f32,
    pad: Pad,
    pass: BandPass,
    passing: Fade,
    scale: f64,
    trim: Slide,
    mix: dsp::Mix,
    tickle: f32,
    primed: bool,
    silence: Silence,
}

impl Eq {
    fn with(sample_rate: f64, histories: Vec<History>) -> Eq {
        Eq {
            sample_rate,
            glide: frames_of(GLIDE_SECONDS, sample_rate),
            bands: params::Eq::DEFAULT.bands.map(|band| Band::new(band, sample_rate)),
            histories,
            listen: Listen::new(sample_rate),
            padded: None,
            headroom: 1.0,
            pad: Pad::new(sample_rate),
            pass: BandPass::new(sample_rate),
            passing: Fade::new(FADE_SECONDS, sample_rate),
            scale: 1.0,
            trim: Slide::new(1.0, GLIDE_SECONDS, sample_rate),
            mix: dsp::Mix::new(sample_rate),
            tickle: TICKLE,
            primed: false,
            silence: Silence::default(),
        }
    }
}

impl Unit for Eq {
    type Params = params::Eq;

    fn new(sample_rate: f64, _: usize) -> Eq {
        Eq::with(sample_rate, (0..EQ_BANDS).map(|_| History::new(sample_rate)).collect())
    }

    fn restart(&mut self) {
        if self.silence.lasting(self.sample_rate) {
            let mut histories = std::mem::take(&mut self.histories);
            histories.iter_mut().for_each(History::clear);
            *self = Eq::with(self.sample_rate, histories);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &params::Eq, wet: f32, _: &Clock) {
        let n = l.len().min(r.len());
        let on = params.pass.on;
        if !self.primed {
            self.passing.settle(on);
        }
        let pass = (on || self.passing.sounding()).then(|| self.pass.begin(&params.pass));
        if pass.is_none() {
            self.pass.rest();
        }
        if n == 0 {
            return;
        }
        dsp::sanitize(l, r);
        let quiet = Silence::trailing(l, r);
        self.tickle = -self.tickle;
        let tickle = self.tickle;
        let block = Block { scale: params.scale, sample_rate: self.sample_rate, glide: self.glide, tickle, fresh: !self.primed, rescaled: params.scale != self.scale };
        for ((band, next), history) in self.bands.iter_mut().zip(params.bands).zip(&self.histories) {
            band.prepare(next, &block, history);
        }
        let soloed = params.solo.and_then(|index| params.bands.get(index).filter(|band| band.on).map(|band| (index, *band)));
        self.listen.prepare(soloed, &block, &self.histories[0]);
        let before = self.headroom;
        if self.padded != Some(*params) {
            self.headroom = headroom(params, self.sample_rate) as f32;
            self.padded = Some(*params);
        }
        if block.fresh {
            self.pad.snap(self.headroom);
        } else if self.headroom != before {
            self.pad.aim(self.headroom);
        }
        self.scale = params.scale;
        let gain_target = dsp::db_to_gain(params.trim_db) as f32;
        if block.fresh {
            self.trim.snap(gain_target);
        } else {
            self.trim.aim(gain_target);
        }
        let mix_target = wet.clamp(0.0, 1.0);
        let mut done = 0;
        if let Some(trim) = pass {
            while done < n && !self.passing.done(on) {
                let share = self.passing.tick(on);
                if self.passing.done(on) {
                    break;
                }
                let (dry_l, dry_r) = (f64::from(l[done]), f64::from(r[done]));
                let pad = f64::from(self.pad.tick());
                let (in_l, in_r) = (pad * dry_l, pad * dry_r);
                let passed = self.pass.tick(in_l, in_r, &params.pass, trim);
                let (x_l, x_r) = shape(&mut self.bands, &mut self.histories, &mut self.listen, (in_l + share * (passed.gain * passed.l - in_l)) as f32, (in_r + share * (passed.gain * passed.r - in_r)) as f32, tickle);
                let gain = self.trim.tick();
                let mix = f64::from(self.mix.tick(mix_target));
                let wet = mix * f64::from(gain);
                l[done] = ((1.0 - mix) * dry_l + wet * f64::from(x_l)) as f32;
                r[done] = ((1.0 - mix) * dry_r + wet * f64::from(x_r)) as f32;
                done += 1;
            }
        }
        match pass.filter(|_| on) {
            None => {
                for i in done..n {
                    let (dry_l, dry_r) = (l[i], r[i]);
                    let pad = self.pad.tick();
                    let (x_l, x_r) = shape(&mut self.bands, &mut self.histories, &mut self.listen, pad * dry_l, pad * dry_r, tickle);
                    let gain = self.trim.tick();
                    let mix = self.mix.tick(mix_target);
                    let dry = 1.0 - mix;
                    l[i] = dry_l * dry + x_l * gain * mix;
                    r[i] = dry_r * dry + x_r * gain * mix;
                }
            }
            Some(trim) => {
                let shaped = self.bands.iter().any(Band::sounds) || self.listen.sounds();
                for i in done..n {
                    let (dry_l, dry_r) = (f64::from(l[i]), f64::from(r[i]));
                    let pad = f64::from(self.pad.tick());
                    let mut passed = self.pass.tick(pad * dry_l, pad * dry_r, &params.pass, trim);
                    let (x_l, x_r) = shape(&mut self.bands, &mut self.histories, &mut self.listen, passed.l as f32, passed.r as f32, tickle);
                    if shaped {
                        (passed.l, passed.r) = (f64::from(x_l), f64::from(x_r));
                    }
                    let gain = self.trim.tick();
                    let mix = f64::from(self.mix.tick(mix_target));
                    let wet = mix * passed.gain * f64::from(gain);
                    l[i] = ((1.0 - mix) * dry_l + wet * passed.l) as f32;
                    r[i] = ((1.0 - mix) * dry_r + wet * passed.r) as f32;
                }
            }
        }
        self.primed = true;
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
