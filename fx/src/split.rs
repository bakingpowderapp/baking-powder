use sdk::dsp::crossover::{FirSplit, Line};
use sdk::dsp::svf::{BiquadCoeffs, StereoBiquad, high_pass, high_pass_6db, low_pass, low_pass_6db};
use sdk::dsp::{Fade, blend, smoothing};
use crate::params::{FreakSlope, SPLIT_BANDS};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

pub(crate) const BANDS: usize = SPLIT_BANDS;
const SPLITS: usize = BANDS - 1;
const SPLIT_STAGES: usize = 3;
const PASS_STAGES: usize = 2;
const BUTTERWORTH_ORDER: f64 = 5.0;
const TWO_POLE_Q: f64 = 0.5;
const SMOOTH_SECONDS: f64 = 0.030;
const WARM_SECONDS: f64 = 0.050;
const FADE_SECONDS: f64 = 0.020;
const LINEAR_SECONDS: f64 = 0.005;
pub(crate) const DENORMAL: f32 = 1e-20;
const TOP_SHARE: f64 = 0.45;
const FLOOR_HZ: f64 = 20.0;
pub(crate) const HOP: usize = 64;

pub(crate) fn spaced<const N: usize>(crossovers_hz: [f64; N], ratio: f64, count: usize, sample_rate: f64) -> [f64; N] {
    let mut hz = crossovers_hz;
    for s in 1..N {
        hz[s] = hz[s].max(hz[s - 1] * ratio);
    }
    for hz in &mut hz {
        *hz = hz.clamp(FLOOR_HZ, TOP_SHARE * sample_rate);
    }
    for s in (1..count.saturating_sub(1)).rev() {
        hz[s - 1] = hz[s - 1].min(hz[s] / ratio);
    }
    hz
}

pub(crate) fn butterworth_q(k: f64) -> f64 {
    0.5 / (k * PI / BUTTERWORTH_ORDER).cos()
}

pub(crate) fn cascade(stages: &mut [StereoBiquad], coeffs: &[BiquadCoeffs], x: [f64; 2]) -> [f64; 2] {
    stages.iter_mut().zip(coeffs).fold(x, |y, (stage, c)| stage.run(*c, y))
}

pub(crate) fn coefficient_bits(c: &BiquadCoeffs) -> [u64; 5] {
    let BiquadCoeffs { b0, b1, b2, a1, a2 } = *c;
    [b0, b1, b2, a1, a2].map(f64::to_bits)
}

fn allpass_of(c: BiquadCoeffs) -> BiquadCoeffs {
    if c.a2 == 0.0 { BiquadCoeffs { b0: c.a1, b1: 1.0, b2: 0.0, a1: c.a1, a2: 0.0 } } else { BiquadCoeffs { b0: c.a2, b1: c.a1, b2: 1.0, a1: c.a1, a2: c.a2 } }
}

fn allpass_half(c: BiquadCoeffs) -> BiquadCoeffs {
    BiquadCoeffs { b0: 0.5 * c.a1, b1: 1.0, b2: 0.0, a1: 0.5 * c.a1, a2: 0.0 }
}

#[derive(Clone, Copy, Default)]
struct Stages {
    low: [[StereoBiquad; SPLIT_STAGES]; SPLITS],
    high: [[StereoBiquad; SPLIT_STAGES]; SPLITS],
    allpass: [[[StereoBiquad; PASS_STAGES]; SPLITS - 1]; SPLITS - 1],
}

impl Stages {
    fn divide(&mut self, mut rest: [f64; 2], count: usize, run: usize, f: &Filters) -> [[f64; 2]; BANDS] {
        let mut bands = [[0.0f64; 2]; BANDS];
        let mut heard = bands;
        for (s, band) in bands.iter_mut().enumerate().take(run - 1) {
            if s + 1 == count {
                heard[s] = rest;
            }
            *band = cascade(&mut self.low[s], &f.low[s], rest);
            rest = cascade(&mut self.high[s], &f.high[s], rest).map(|y| f.sign * y);
        }
        bands[run - 1] = rest;
        for s in 1..run - 1 {
            if s + 1 == count {
                heard[..s].copy_from_slice(&bands[..s]);
            }
            for (band, stages) in bands.iter_mut().zip(self.allpass[s - 1].iter_mut()).take(s) {
                *band = cascade(stages, &f.pass[s], *band);
            }
        }
        if run == count { bands } else { heard }
    }

    fn idle(&mut self, count: usize) {
        let splits = self.low.iter_mut().skip(count - 1).chain(self.high.iter_mut().skip(count - 1)).flatten();
        let passes = self.allpass.iter_mut().skip(count.saturating_sub(2)).flatten().flatten();
        for stage in splits.chain(passes) {
            stage.reset();
        }
    }
}

#[derive(Clone, Copy)]
struct Leaving {
    stages: Stages,
    filters: Filters,
    wait: usize,
    fade: Fade,
}

pub(crate) struct Crossover {
    stages: Stages,
    line: [Line; 2],
    leaving: Option<Leaving>,
    warm: usize,
    fade: Fade,
    linear: Option<Fade>,
    turn: Fade,
}

impl Clone for Crossover {
    fn clone(&self) -> Crossover {
        Crossover { stages: self.stages, line: self.line.clone(), leaving: self.leaving, warm: self.warm, fade: self.fade, linear: self.linear, turn: self.turn }
    }

    fn clone_from(&mut self, source: &Crossover) {
        (self.stages, self.leaving, self.warm, self.fade, self.linear, self.turn) = (source.stages, source.leaving, source.warm, source.fade, source.linear, source.turn);
        self.line.clone_from(&source.line);
    }
}

fn fir_bands(windows: [&[f32]; 2], count: usize, fir: &FirSplit) -> [[f32; 2]; BANDS] {
    let mut split = [[0.0f32; BANDS]; 2];
    let [split_l, split_r] = &mut split;
    fir.split_each(windows, [&mut split_l[..count], &mut split_r[..count]]);
    std::array::from_fn(|b| [split[0][b], split[1][b]])
}

fn eased_bands(windows: [&[f32]; 2], count: usize, fir: &FirSplit, was: Option<(&FirSplit, f32)>) -> [[f32; 2]; BANDS] {
    let now = fir_bands(windows, count, fir);
    match was {
        Some((was, share)) => {
            let before = fir_bands(windows, count, was);
            std::array::from_fn(|b| std::array::from_fn(|side| blend(before[b][side], now[b][side], share)))
        }
        None => now,
    }
}

impl Crossover {
    pub(crate) fn new(fir: &FirSplit, sample_rate: f64) -> Crossover {
        let warm = (WARM_SECONDS * sample_rate).round() as usize;
        Crossover { stages: Stages::default(), line: std::array::from_fn(|_| Line::new(fir.taps())), leaving: None, warm, fade: Fade::new(FADE_SECONDS, sample_rate), linear: None, turn: Fade::new(LINEAR_SECONDS, sample_rate) }
    }

    fn split(&mut self, fed: [f32; 2], count: usize, run: usize, f: &Filters, fir: &FirSplit) -> [[f32; 2]; BANDS] {
        let live = self.heard(fed.map(f64::from), count, run, f);
        let [line_l, line_r] = &mut self.line;
        let windows = [line_l.push(fed[0]), line_r.push(fed[1])];
        let turn = self.turn;
        let linear = self.linear.get_or_insert_with(|| {
            let mut linear = turn;
            linear.settle(f.linear);
            linear
        });
        if linear.done(f.linear) {
            return if f.linear { fir_bands(windows, count, fir) } else { live.map(|band| band.map(|y| y as f32)) };
        }
        let share = linear.tick(f.linear);
        let phased = fir_bands(windows, count, fir);
        std::array::from_fn(|b| std::array::from_fn(|side| (live[b][side] + share * (f64::from(phased[b][side]) - live[b][side])) as f32))
    }

    pub(crate) fn glide(&mut self, filters: &mut Filters, target: &Filters, a: f64, count: usize) {
        self.ease(filters, target, a, count > 1 && !target.linear);
    }

    fn ease(&mut self, filters: &mut Filters, target: &Filters, a: f64, leave: bool) {
        if filters.shape != target.shape && leave {
            match self.leaving.as_mut() {
                None => self.leaving = Some(Leaving { stages: self.stages, filters: *filters, wait: self.warm, fade: self.fade }),
                Some(leaving) if leaving.wait > 0 => leaving.wait = self.warm,
                Some(_) => return,
            }
        }
        filters.toward(target, a);
    }

    pub(crate) fn divide(&mut self, fed: [f32; 2], rest: [f64; 2], count: usize, f: &Filters, fir: &FirSplit, was: Option<(&FirSplit, f32)>) -> ([[f64; 2]; BANDS], Option<[f32; 2]>) {
        let bands = self.heard(rest, count, count, f);
        let [line_l, line_r] = &mut self.line;
        let windows = [line_l.push(fed[0]), line_r.push(fed[1])];
        if f.linear {
            return (eased_bands(windows, count, fir, was).map(|band| band.map(f64::from)), Some([windows[0][fir.half()], windows[1][fir.half()]]));
        }
        (bands, None)
    }

    fn heard(&mut self, rest: [f64; 2], count: usize, run: usize, f: &Filters) -> [[f64; 2]; BANDS] {
        let mut bands = self.stages.divide(rest, count, run, f);
        if let Some(leaving) = self.leaving.as_mut() {
            let before = leaving.stages.divide(rest, count, run, &leaving.filters);
            let share = if leaving.wait > 0 {
                leaving.wait -= 1;
                0.0
            } else {
                leaving.fade.tick(true)
            };
            if leaving.fade.done(true) {
                self.leaving = None;
            } else {
                for (band, before) in bands.iter_mut().zip(before).take(count) {
                    *band = [before[0] + share * (band[0] - before[0]), before[1] + share * (band[1] - before[1])];
                }
            }
        }
        bands
    }

    fn warm(&mut self, x: [f32; 2], tickle: f32, run: usize, f: &Filters) {
        let [line_l, line_r] = &mut self.line;
        line_l.push(x[0]);
        line_r.push(x[1]);
        self.leaving = None;
        self.linear = None;
        if run > 1 {
            self.stages.divide([x[0] + tickle, x[1] + tickle].map(f64::from), 1, run, f);
        }
    }

    pub(crate) fn idle(&mut self, count: usize) {
        self.stages.idle(count);
        if let Some(leaving) = self.leaving.as_mut() {
            leaving.stages.idle(count);
        }
    }

    pub(crate) fn rest(&mut self) {
        self.idle(1);
        for line in &mut self.line {
            line.clear();
        }
        self.leaving = None;
        self.linear = None;
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Filters {
    low: [[BiquadCoeffs; SPLIT_STAGES]; SPLITS],
    high: [[BiquadCoeffs; SPLIT_STAGES]; SPLITS],
    pass: [[BiquadCoeffs; PASS_STAGES]; SPLITS],
    sign: f64,
    pub(crate) hz: [f64; SPLITS],
    pub(crate) linear: bool,
    shape: FreakSlope,
}

impl Filters {
    pub(crate) fn target(voicing: Voicing, sr: f64) -> Filters {
        let hz = spaced(voicing.crossovers.map(f64::from_bits), f64::from_bits(voicing.ratio), voicing.count, sr);
        let unity = BiquadCoeffs::default();
        let (low, high, sign) = match voicing.slope {
            FreakSlope::Linkwitz | FreakSlope::Linear => {
                let low = hz.map(|hz| [low_pass(hz, FRAC_1_SQRT_2, sr), low_pass(hz, FRAC_1_SQRT_2, sr), unity]);
                let high = hz.map(|hz| [high_pass(hz, FRAC_1_SQRT_2, sr), high_pass(hz, FRAC_1_SQRT_2, sr), unity]);
                (low, high, 1.0)
            }
            FreakSlope::Butterworth => {
                let low = hz.map(|hz| [low_pass_6db(hz, sr), low_pass(hz, butterworth_q(1.0), sr), low_pass(hz, butterworth_q(2.0), sr)]);
                let high = hz.map(|hz| [high_pass_6db(hz, sr), high_pass(hz, butterworth_q(1.0), sr), high_pass(hz, butterworth_q(2.0), sr)]);
                (low, high, -1.0)
            }
            FreakSlope::TwoPole => {
                let low = hz.map(|hz| [low_pass(hz, TWO_POLE_Q, sr), unity, unity]);
                let high = hz.map(|hz| [high_pass(hz, TWO_POLE_Q, sr), unity, unity]);
                (low, high, -1.0)
            }
        };
        let pass = low.map(|stages| match voicing.slope {
            FreakSlope::Linkwitz | FreakSlope::Linear => [allpass_of(stages[0]), unity],
            FreakSlope::Butterworth => [allpass_of(stages[0]), allpass_of(stages[2])],
            FreakSlope::TwoPole => [allpass_half(stages[0]), unity],
        });
        let shape = if voicing.slope == FreakSlope::Linear { FreakSlope::Linkwitz } else { voicing.slope };
        Filters { low, high, pass, sign, hz, linear: voicing.slope == FreakSlope::Linear && voicing.count > 1, shape }
    }

    pub(crate) fn toward(&mut self, target: &Filters, a: f64) {
        if self.shape != target.shape {
            *self = *target;
            return;
        }
        self.sign = target.sign;
        self.linear = target.linear;
        for (hz, t) in self.hz.iter_mut().zip(target.hz) {
            *hz += a * (t - *hz);
        }
        let splits = self.low.iter_mut().flatten().zip(target.low.iter().flatten()).chain(self.high.iter_mut().flatten().zip(target.high.iter().flatten())).chain(self.pass.iter_mut().flatten().zip(target.pass.iter().flatten()));
        for (c, t) in splits {
            c.toward(*t, a);
        }
    }

    fn still(&self, target: &Filters, a: f64) -> bool {
        let mut next = *self;
        next.toward(target, a);
        next.bits().eq(self.bits())
    }

    pub(crate) fn bits(&self) -> impl Iterator<Item = u64> {
        let Filters { low, high, pass, sign, hz, linear, shape } = self;
        let coefficients = low.iter().chain(high).flatten().chain(pass.iter().flatten());
        coefficients.flat_map(coefficient_bits).chain(hz.iter().chain([sign]).map(|x| x.to_bits())).chain([u64::from(*linear), shape.index() as u64])
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Voicing {
    crossovers: [u64; SPLITS],
    slope: FreakSlope,
    count: usize,
    ratio: u64,
}

impl Voicing {
    pub(crate) fn new(crossovers_hz: [f64; SPLITS], slope: FreakSlope, count: usize, ratio: f64) -> Voicing {
        Voicing { crossovers: crossovers_hz.map(f64::to_bits), slope, count, ratio: ratio.to_bits() }
    }
}

pub(crate) struct Taps {
    fir: FirSplit,
    leaving: FirSplit,
    easing: usize,
    until_hop: usize,
    held_hz: Option<[f64; SPLITS]>,
}

impl Clone for Taps {
    fn clone(&self) -> Taps {
        Taps { fir: self.fir.clone(), leaving: self.leaving.clone(), easing: self.easing, until_hop: self.until_hop, held_hz: self.held_hz }
    }

    fn clone_from(&mut self, source: &Taps) {
        self.fir.clone_from(&source.fir);
        self.leaving.clone_from(&source.leaving);
        (self.easing, self.until_hop, self.held_hz) = (source.easing, source.until_hop, source.held_hz);
    }
}

impl Taps {
    pub(crate) fn new(sample_rate: f64) -> Taps {
        let fir = FirSplit::new(sample_rate);
        Taps { leaving: fir.clone(), fir, easing: 0, until_hop: 0, held_hz: None }
    }

    pub(crate) fn fir(&self) -> &FirSplit {
        &self.fir
    }

    pub(crate) fn restart(&mut self) {
        (self.easing, self.until_hop, self.held_hz) = (0, 0, None);
    }

    pub(crate) fn begin(&mut self, count: usize, filters: &Filters, design: &Filters) {
        if let Some(hz) = self.held_hz
            && (filters.linear || design.linear)
            && self.fir.differs(&hz[..count - 1])
        {
            self.easing = 0;
            self.fir.design(&hz[..count - 1]);
        }
    }

    fn turn(&mut self, count: usize, filters: &Filters, design: &Filters, eases: bool) {
        if self.until_hop == 0 {
            self.held_hz = Some(filters.hz);
            if (filters.linear || design.linear) && self.fir.differs(&filters.hz[..count - 1]) {
                if eases && filters.linear {
                    self.leaving.clone_from(&self.fir);
                    self.easing = HOP;
                }
                self.fir.design(&filters.hz[..count - 1]);
            }
            self.until_hop = HOP;
        }
        self.until_hop -= 1;
    }

    fn hop(&mut self, count: usize, filters: &Filters, design: &Filters) -> &FirSplit {
        self.turn(count, filters, design, false);
        &self.fir
    }

    pub(crate) fn tick(&mut self, count: usize, filters: &Filters, design: &Filters) -> (&FirSplit, Option<(&FirSplit, f32)>) {
        self.turn(count, filters, design, true);
        let was = if self.easing > 0 {
            self.easing -= 1;
            Some((&self.leaving, 1.0 - self.easing as f32 / HOP as f32))
        } else {
            None
        };
        (&self.fir, was)
    }
}


pub(crate) struct Split {
    sample_rate: f64,
    smooth: f32,
    designed: Option<(Voicing, Filters)>,
    filters: Option<Filters>,
    filters_settled_for: Option<Voicing>,
    count: usize,
    crossover: Crossover,
    taps: Taps,
    bands: [[Vec<f32>; 2]; BANDS],
    tickle: f32,
}

impl Split {
    pub(crate) fn new(sample_rate: f64, room: usize) -> Split {
        let taps = Taps::new(sample_rate);
        Split {
            sample_rate,
            smooth: smoothing(SMOOTH_SECONDS, sample_rate) as f32,
            designed: None,
            filters: None,
            filters_settled_for: None,
            count: 0,
            crossover: Crossover::new(taps.fir(), sample_rate),
            taps,
            bands: std::array::from_fn(|_| std::array::from_fn(|_| vec![0.0; room])),
            tickle: DENORMAL,
        }
    }

    pub(crate) fn bands(&self) -> &[[Vec<f32>; 2]; BANDS] {
        &self.bands
    }

    pub(crate) fn bands_mut(&mut self) -> &mut [[Vec<f32>; 2]; BANDS] {
        &mut self.bands
    }

    pub(crate) fn restart(&mut self) {
        self.crossover.rest();
        self.taps.restart();
    }

    pub(crate) fn renew(&mut self) {
        self.restart();
        self.filters = None;
        self.filters_settled_for = None;
        self.tickle = DENORMAL;
    }

    fn design(&mut self, voicing: Voicing) -> Filters {
        match self.designed {
            Some((designed_for, design)) if designed_for == voicing => design,
            _ => {
                let design = Filters::target(voicing, self.sample_rate);
                self.designed = Some((voicing, design));
                design
            }
        }
    }

    pub(crate) fn run_toward(&mut self, l: &[f32], r: &[f32], voicing: Voicing, coming: usize) {
        let n = l.len();
        let count = voicing.count;
        let run = count.max(coming).min(BANDS);
        if self.count != run {
            self.crossover.idle(run);
            self.count = run;
        }
        let design = self.design(voicing);
        if count == 1 {
            self.bands[0][0][..n].copy_from_slice(l);
            self.bands[0][1][..n].copy_from_slice(r);
            let mut tickle = self.tickle;
            for (x, y) in l.iter().zip(r) {
                if run > 1 {
                    tickle = -tickle;
                }
                self.crossover.warm([*x, *y], tickle, run, &design);
            }
            self.tickle = tickle;
            self.filters = Some(design);
            self.filters_settled_for = Some(voicing);
            return;
        }
        let glide = f64::from(self.smooth);
        let mut filters = *self.filters.get_or_insert(design);
        let filters_move = self.filters_settled_for != Some(voicing) && !filters.still(&design, glide);
        self.taps.begin(count, &filters, &design);
        let mut tickle = self.tickle;
        for i in 0..n {
            let fir = self.taps.hop(count, &filters, &design);
            if filters_move {
                self.crossover.ease(&mut filters, &design, glide, true);
            }
            tickle = -tickle;
            let split = self.crossover.split([l[i] + tickle, r[i] + tickle], count, run, &filters, fir);
            for (signal, split) in self.bands.iter_mut().zip(split).take(count) {
                signal[0][i] = split[0];
                signal[1][i] = split[1];
            }
        }
        self.tickle = tickle;
        self.filters = Some(filters);
        self.filters_settled_for = (!filters_move).then_some(voicing);
    }

}
