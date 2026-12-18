use super::split::{Split, Voicing};
use crate::bound::Guard;
use sdk::dsp::crossover;
use sdk::dsp::{Fade, Ring, WIDTH_UNITY_EPS, blend, db_to_gain, sanitize, settle, smoothing, widen};
use crate::params::bands::{Band, Bands, Stage};
use crate::params::{self, FreakSlope, SPLIT_BANDS};
use crate::silence::Silence;
use crate::{Beat, Clock, Unit};

const BANDS: usize = SPLIT_BANDS;
pub(crate) const GLIDE_SECONDS: f64 = 0.030;
const PLAIN_FADE_SECONDS: f64 = 0.010;
const SWITCH_SECONDS: f64 = 0.020;
const DIP_SECONDS: f64 = 0.010;
const LATE_SECONDS: f64 = 0.005;
const LEVEL_FLOOR_DB: f32 = -96.0;

pub trait Engine {
    type Stage: Stage;

    fn new(sample_rate: f64, max_frames: usize) -> Self;

    fn clear(&mut self);

    fn restart(&mut self);

    fn process(&mut self, l: &mut [f32], r: &mut [f32], stage: &Self::Stage, wet: f32, clock: &Clock);

    fn bounded(out: [f32; 2], _: [f32; 2], _: &mut Guard) -> [f32; 2] {
        out
    }
}

pub(crate) fn widened(l: f32, r: f32, width: f32) -> (f32, f32) {
    if (width - 1.0).abs() > WIDTH_UNITY_EPS { widen(l, r, width) } else { (l, r) }
}

pub(crate) fn kept(mix: f32, dry: f64) -> f32 {
    1.0 - mix + dry as f32 * mix
}

fn level_of(peak: f32) -> f32 {
    (20.0 * peak.log10()).clamp(LEVEL_FLOOR_DB, 0.0)
}

#[derive(Clone, Copy)]
struct BandLevels {
    input: f32,
    output: f32,
    heard: f32,
}

impl BandLevels {
    fn target<S: Stage>(band: &Band<S>, soloing: bool) -> BandLevels {
        let audible = if soloing { band.solo } else { !band.mute };
        let trim = |db: f64| if band.on { db_to_gain(db) as f32 } else { 1.0 };
        BandLevels { input: trim(band.input_db), output: trim(band.output_db), heard: if audible { 1.0 } else { 0.0 } }
    }

    fn values(self) -> [f32; 3] {
        [self.input, self.output, self.heard]
    }

    fn toward(&mut self, target: &BandLevels, a: f32) {
        self.input = settle(self.input, target.input, a);
        self.output = settle(self.output, target.output, a);
        self.heard = settle(self.heard, target.heard, a);
    }
}

#[derive(Clone, Copy)]
struct Levels {
    bands: [BandLevels; BANDS],
}

impl Levels {
    fn target<S: Stage>(params: &Bands<S>) -> Levels {
        let soloing = params.bands[..params.count()].iter().any(|band| band.solo);
        Levels { bands: params.bands.each_ref().map(|band| BandLevels::target(band, soloing)) }
    }

    fn toward(&mut self, target: &Levels, a: f32) {
        for (band, t) in self.bands.iter_mut().zip(&target.bands) {
            band.toward(t, a);
        }
    }

    fn still(&self, target: &Levels, a: f32) -> bool {
        let mut next = *self;
        next.toward(target, a);
        next.bits().eq(self.bits())
    }

    fn bits(&self) -> impl Iterator<Item = u32> {
        self.bands.into_iter().flat_map(BandLevels::values).map(f32::to_bits)
    }
}

pub struct Multiband<E> {
    sample_rate: f64,
    room: usize,
    smooth: f32,
    level: Option<Levels>,
    level_settled_for: Option<Levels>,
    split: Split,
    stages: [E; BANDS],
    running: [bool; BANDS],
    plain_fade: Option<usize>,
    line: [Ring; 2],
    guard: Guard,
    strips: [[f32; 2]; BANDS],
    silence: Silence,
    switches: Option<[Fade; BANDS]>,
    raw: [Vec<f32>; 2],
    count: Option<usize>,
    dip: Fade,
    open: Fade,
    late: Option<Fade>,
    half: usize,
}

fn voicing<S: Stage>(params: &Bands<S>, count: usize) -> Voicing {
    Voicing::new(params.crossovers_hz, params.slope, count, Bands::<S>::CROSSOVER_RATIO)
}

fn settled(seconds: f64, sample_rate: f64, on: bool) -> Fade {
    let mut fade = Fade::new(seconds, sample_rate);
    fade.settle(on);
    fade
}

impl<E: Engine> Multiband<E> {
    fn heard_count(&mut self, wanted: usize) -> usize {
        let count = match self.count {
            Some(count) if count != wanted && self.dip.sounding() => count,
            _ => wanted,
        };
        self.count = Some(count);
        count
    }

    fn until_bottom(&self, params: &Bands<E::Stage>) -> usize {
        if self.count.is_some_and(|count| count != params.count()) { self.dip.left(false) } else { 0 }
    }

    fn block(&mut self, l: &mut [f32], r: &mut [f32], params: &Bands<E::Stage>, wet: f32, clock: &Clock) {
        let n = l.len();
        let sr = self.sample_rate;
        let wanted = params.count();
        let count = self.heard_count(wanted);
        let dipping = count != wanted;
        let late = params.slope == FreakSlope::Linear && count > 1;
        let engaged = params.engaged();
        let smooth = self.smooth;
        let target = Levels::target(params);
        let mut level = *self.level.get_or_insert(target);
        level.bands[count..].copy_from_slice(&target.bands[count..]);
        let level_moves = !self.level_settled_for.is_some_and(|settled| settled.bits().eq(target.bits())) && !level.still(&target, smooth);
        let start = level;
        self.split.run_toward(l, r, voicing(params, count), wanted);
        let mut switches = *self.switches.get_or_insert_with(|| params.bands.each_ref().map(|band| settled(SWITCH_SECONDS, sr, band.on)));
        let mut peaks = [0.0f32; BANDS];
        for (b, peak) in peaks.iter_mut().enumerate().take(count) {
            let band = &params.bands[b];
            let (from, to) = (start.bands[b], target.bands[b]);
            let [bl, br] = &mut self.split.bands_mut()[b];
            let (bl, br) = (&mut bl[..n], &mut br[..n]);
            let mut input = from.input;
            for (xl, xr) in bl.iter_mut().zip(br.iter_mut()) {
                if level_moves {
                    input = settle(input, to.input, smooth);
                }
                *xl *= input;
                *xr *= input;
            }
            let switch = &mut switches[b];
            if band.on || switch.sounding() {
                if !self.running[b] {
                    self.stages[b].clear();
                }
                if switch.done(band.on) {
                    self.stages[b].process(bl, br, &band.stage, wet * band.wet as f32, clock);
                } else {
                    let [raw_l, raw_r] = &mut self.raw;
                    let (raw_l, raw_r) = (&mut raw_l[..n], &mut raw_r[..n]);
                    raw_l.copy_from_slice(bl);
                    raw_r.copy_from_slice(br);
                    self.stages[b].process(bl, br, &band.stage, wet * band.wet as f32, clock);
                    for ((xl, xr), (dl, dr)) in bl.iter_mut().zip(br.iter_mut()).zip(raw_l.iter().zip(raw_r.iter())) {
                        let share = switch.tick(band.on) as f32;
                        *xl = blend(*dl, *xl, share);
                        *xr = blend(*dr, *xr, share);
                    }
                }
            }
            self.running[b] = switch.sounding();
            let (mut output, mut heard) = (from.output, from.heard);
            for (xl, xr) in bl.iter_mut().zip(br.iter_mut()) {
                if level_moves {
                    output = settle(output, to.output, smooth);
                    heard = settle(heard, to.heard, smooth);
                }
                let gain = output * heard;
                *xl *= gain;
                *xr *= gain;
                *peak = peak.max(xl.abs()).max(xr.abs());
            }
            level.bands[b] = BandLevels { input, output, heard };
        }
        for ((running, switch), band) in self.running[count..].iter_mut().zip(&mut switches[count..]).zip(&params.bands[count..]) {
            *running = false;
            switch.settle(band.on);
        }
        self.switches = Some(switches);
        let plain_len = ((PLAIN_FADE_SECONDS * sr) as usize).max(1);
        let mut plain_fade = *self.plain_fade.get_or_insert(if engaged { plain_len } else { 0 });
        let half = self.half;
        let mut lateness = *self.late.get_or_insert_with(|| settled(LATE_SECONDS, sr, late));
        let late_still = lateness.done(late);
        let delay = if late { half } else { 0 } + 1;
        let opened = target.bands[..count.max(wanted)].iter().all(|band| band.heard == 1.0);
        if dipping && self.dip.done(true) {
            self.open.settle(opened);
        }
        let dip_still = self.dip.done(!dipping);
        for i in 0..n {
            let x = [l[i], r[i]];
            let mut plain = [0.0f32; 2];
            let share = if late_still { 0.0 } else { lateness.tick(late) as f32 };
            for (line, (slot, x)) in self.line.iter_mut().zip(plain.iter_mut().zip(x)) {
                line.push(x);
                *slot = if late_still { line.tap(delay) } else { blend(line.tap(1), line.tap(half + 1), share) };
            }
            let bands = self.split.bands();
            let mut sum = [bands[0][0][i], bands[0][1][i]];
            for signal in &bands[1..count] {
                sum[0] += signal[0][i];
                sum[1] += signal[1][i];
            }
            plain_fade = if engaged { (plain_fade + 1).min(plain_len) } else { plain_fade.saturating_sub(1) };
            let mut mixed = if plain_fade >= plain_len {
                sum
            } else if plain_fade == 0 {
                plain
            } else {
                let m = plain_fade as f32 / plain_len as f32;
                [plain[0] + m * (sum[0] - plain[0]), plain[1] + m * (sum[1] - plain[1])]
            };
            if !dip_still {
                let shown = self.dip.tick(!dipping) as f32;
                let open = self.open.tick(opened) as f32;
                mixed = [blend(open * plain[0], mixed[0], shown), blend(open * plain[1], mixed[1], shown)];
            }
            let out = E::bounded(mixed, plain, &mut self.guard);
            l[i] = out[0];
            r[i] = out[1];
        }
        self.level = Some(level);
        self.level_settled_for = (!level_moves).then_some(target);
        self.plain_fade = Some(plain_fade);
        self.late = Some(lateness);
        self.strips = peaks.map(|peak| [0.0, level_of(peak)]);
    }
}

impl<E: Engine> Unit for Multiband<E> {
    type Params = Bands<E::Stage>;

    fn new(sample_rate: f64, max_frames: usize) -> Multiband<E> {
        let room = max_frames.max(1);
        let half = crossover::half(sample_rate);
        Multiband {
            sample_rate,
            room,
            smooth: smoothing(GLIDE_SECONDS, sample_rate) as f32,
            level: None,
            level_settled_for: None,
            split: Split::new(sample_rate, room),
            stages: std::array::from_fn(|_| E::new(sample_rate, max_frames)),
            running: [false; BANDS],
            plain_fade: None,
            line: std::array::from_fn(|_| Ring::new(half + 1)),
            guard: Guard::new(sample_rate),
            strips: [[0.0; 2]; BANDS],
            silence: Silence::default(),
            switches: None,
            raw: std::array::from_fn(|_| vec![0.0; room]),
            count: None,
            dip: settled(DIP_SECONDS, sample_rate, true),
            open: Fade::new(DIP_SECONDS, sample_rate),
            late: None,
            half,
        }
    }

    fn restart(&mut self) {
        for stage in &mut self.stages {
            stage.restart();
        }
        if self.silence.lasting(self.sample_rate) {
            self.split.renew();
            for line in &mut self.line {
                line.clear();
            }
            self.guard.clear();
            (self.level, self.level_settled_for, self.plain_fade) = (None, None, None);
            self.running = [false; BANDS];
            (self.switches, self.count, self.late) = (None, None, None);
            self.dip.settle(true);
        }
    }

    fn strips(&self) -> [[f32; 2]; params::FREAK_BANDS] {
        self.strips
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &Bands<E::Stage>, wet: f32, clock: &Clock) {
        sanitize(l, r);
        let quiet = Silence::trailing(l, r);
        let n = l.len().min(r.len());
        let mut start = 0;
        loop {
            let reach = match self.until_bottom(params) {
                0 => self.room,
                left => left.min(self.room),
            };
            let end = (start + reach).min(n);
            let clock = Clock { beat: clock.beat.map(|beat| Beat { since: beat.since + start as i64, ..beat }), ..*clock };
            self.block(&mut l[start..end], &mut r[start..end], params, wet, &clock);
            start = end;
            if start >= n {
                break;
            }
        }
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
