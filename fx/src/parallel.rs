use crate::bands::GLIDE_SECONDS;
use crate::params::{self, SPLIT_BANDS};
use crate::silence::Silence;
use crate::split::{Split, Voicing};
use crate::{Clock, Unit};
use sdk::dsp::{Fade, Ring, Shift, blend, crossover, db_to_gain, sanitize, settle, smoothing};
use std::ops::Range;

const BANDS: usize = SPLIT_BANDS;
const PLAIN_FADE_SECONDS: f64 = 0.010;
const READ_SECONDS: f64 = 0.005;
const DIP_SECONDS: f64 = 0.010;
const HOLD_SECONDS: f64 = 0.25;
const LEVEL_FLOOR_DB: f32 = -96.0;
const MIX_FLOOR: f32 = 1e-5;

fn level_of(peak: f32) -> f32 {
    (20.0 * peak.log10()).clamp(LEVEL_FLOOR_DB, 0.0)
}

fn voicing(params: &params::Parallel, count: usize) -> Voicing {
    Voicing::new(params.crossovers_hz, params.slope, count, params::Parallel::CROSSOVER_RATIO)
}

fn settled(seconds: f64, sample_rate: f64, on: bool) -> Fade {
    let mut fade = Fade::new(seconds, sample_rate);
    fade.settle(on);
    fade
}

fn rows(params: &params::Parallel) -> usize {
    params.chains().iter().sum()
}

fn dips(running: &params::Parallel, live: &params::Parallel) -> bool {
    running.count() != live.count() || (running.chains() != live.chains() && rows(running) == rows(live))
}

fn heard(params: &params::Parallel) -> bool {
    Levels::target(params).bands[..params.count()].iter().all(|band| band.heard == 1.0)
}

pub struct Band {
    pub index: usize,
    pub rows: Range<usize>,
    pub on: bool,
}

fn bands(layout: &params::Parallel) -> [Band; BANDS] {
    let (chains, mut start) = (layout.chains(), 0);
    std::array::from_fn(|index| {
        let rows = start..start + chains[index];
        start = rows.end;
        Band { index, rows, on: layout.bands[index].on }
    })
}

#[derive(Clone, Copy)]
struct BandLevels {
    input: f32,
    output: f32,
    level: f32,
    heard: f32,
}

impl BandLevels {
    fn values(self) -> [f32; 4] {
        [self.input, self.output, self.level, self.heard]
    }

    fn toward(&mut self, target: &BandLevels, a: f32) {
        self.input = settle(self.input, target.input, a);
        self.output = settle(self.output, target.output, a);
        self.level = settle(self.level, target.level, a);
        self.heard = settle(self.heard, target.heard, a);
    }
}

#[derive(Clone, Copy)]
struct Levels {
    bands: [BandLevels; BANDS],
}

impl Levels {
    fn target(params: &params::Parallel) -> Levels {
        let soloing = params.bands[..params.count()].iter().any(|band| band.solo);
        let bands = params.bands.each_ref().map(|band| {
            let audible = if soloing { band.solo } else { !band.mute };
            let trim = |db: f64| if band.on { db_to_gain(db) as f32 } else { 1.0 };
            let level = if band.on { band.stage.level.clamp(0.0, 1.0) as f32 } else { 1.0 };
            BandLevels { input: trim(band.input_db), output: trim(band.output_db), level, heard: if audible { 1.0 } else { 0.0 } }
        });
        Levels { bands }
    }

    fn still(&self, target: &Levels, a: f32) -> bool {
        let mut next = *self;
        for (band, t) in next.bands.iter_mut().zip(&target.bands) {
            band.toward(t, a);
        }
        next.bits().eq(self.bits())
    }

    fn bits(&self) -> impl Iterator<Item = u32> {
        self.bands.into_iter().flat_map(BandLevels::values).map(f32::to_bits)
    }
}

type Lines = [Ring; 2];

fn lines(samples: usize) -> Lines {
    std::array::from_fn(|_| Ring::new(samples))
}

fn read([l, r]: &Lines, (was, now): (usize, usize), weight: f32) -> (f32, f32) {
    if was == now { (l.tap(now), r.tap(now)) } else { (blend(l.tap(was), l.tap(now), weight), blend(r.tap(was), r.tap(now), weight)) }
}

#[derive(Clone, Copy, PartialEq)]
struct Reads {
    reach: usize,
    lags: [usize; BANDS],
    delay: usize,
}

impl Reads {
    fn of(params: &params::Parallel, latencies: [usize; BANDS], sample_rate: f64) -> Reads {
        let reach = params.slowest(latencies, sample_rate);
        Reads { reach, lags: latencies.map(|latency| reach.saturating_sub(latency) + 1), delay: params.latency(sample_rate) + reach + 1 }
    }
}

fn glide(mix: f32, aim: f32, a: f32) -> f32 {
    let next = settle(mix, aim, a);
    if (next - aim).abs() < MIX_FLOOR { aim } else { next }
}

pub type Chain<'a> = dyn FnMut(&Band, &mut [f32], &mut [f32]) -> usize + 'a;

pub struct Parallel {
    sample_rate: f64,
    room: usize,
    smooth: f32,
    level: Option<Levels>,
    level_settled_for: Option<Levels>,
    mixes: Option<[f32; BANDS]>,
    reads: Option<Shift<Reads>>,
    split: Split,
    running: Option<params::Parallel>,
    dip: Fade,
    open: Fade,
    wait: usize,
    reach: usize,
    dry: [Lines; BANDS],
    chained: [Lines; BANDS],
    plain: Lines,
    plain_fade: Option<usize>,
    strips: [[f32; 2]; BANDS],
    silence: Silence,
    held: usize,
    released: bool,
}

impl Parallel {
    pub fn hold(&mut self, held: bool) {
        self.released |= self.held > 0 && !held && self.low();
        self.held = if held { (HOLD_SECONDS * self.sample_rate) as usize } else { 0 };
    }

    pub fn low(&self) -> bool {
        !self.dip.sounding()
    }

    pub fn route(&mut self, l: &mut [f32], r: &mut [f32], params: &params::Parallel, wet: f32, chain: &mut Chain) {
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
            self.block(&mut l[start..end], &mut r[start..end], params, wet, chain);
            start = end;
            if start >= n {
                break;
            }
        }
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }

    fn until_bottom(&self, live: &params::Parallel) -> usize {
        if self.running.is_some_and(|running| dips(&running, live)) { self.dip.left(false) } else { 0 }
    }

    fn heard_routing(&mut self, live: &params::Parallel) -> (params::Parallel, Option<usize>) {
        let was = self.running;
        let running = match was {
            Some(running) if dips(&running, live) && self.dip.sounding() => running,
            _ => *live,
        };
        self.running = Some(running);
        (running, was.filter(|was| dips(was, live) && !dips(&running, live)).map(|was| was.count()))
    }

    fn block(&mut self, l: &mut [f32], r: &mut [f32], live: &params::Parallel, wet: f32, chain: &mut Chain) {
        let n = l.len();
        let sr = self.sample_rate;
        let (running, switched) = self.heard_routing(live);
        let held = self.held > 0;
        self.held = self.held.saturating_sub(n);
        let dipping = dips(&running, live) || held;
        let params = if dipping { &running } else { live };
        let layout = if rows(&running) == rows(live) { params } else { live };
        let count = params.count();
        if let Some(was) = switched {
            let appeared = was.min(count)..count;
            for line in self.dry[appeared.clone()].iter_mut().chain(&mut self.chained[appeared.clone()]).flatten() {
                line.clear();
            }
            if let Some(mixes) = self.mixes.as_mut() {
                mixes[appeared].fill(0.0);
            }
        }
        let engaged = params.engaged();
        let smooth = self.smooth;
        let target = Levels::target(params);
        let mut level = *self.level.get_or_insert(target);
        level.bands[count..].copy_from_slice(&target.bands[count..]);
        let level_moves = !self.level_settled_for.is_some_and(|settled| settled.bits().eq(target.bits())) && !level.still(&target, smooth);
        let start = level;
        let aims: [f32; BANDS] = std::array::from_fn(|b| if params.bands[b].on { wet * params.bands[b].wet as f32 } else { 0.0 });
        let mut mixes = *self.mixes.get_or_insert(aims);
        mixes[count..].copy_from_slice(&aims[count..]);
        self.split.run_toward(l, r, voicing(params, count), live.count());
        let bands = bands(layout);
        let Parallel { split, dry, chained, .. } = self;
        let mut latencies = [0; BANDS];
        for (b, latency) in latencies.iter_mut().enumerate().take(count) {
            let to = target.bands[b].input;
            let [bl, br] = &mut split.bands_mut()[b];
            let (bl, br) = (&mut bl[..n], &mut br[..n]);
            let mut input = start.bands[b].input;
            let [dry_l, dry_r] = &mut dry[b];
            for (xl, xr) in bl.iter_mut().zip(br.iter_mut()) {
                if level_moves {
                    input = settle(input, to, smooth);
                }
                *xl *= input;
                *xr *= input;
                dry_l.push(*xl);
                dry_r.push(*xr);
            }
            level.bands[b].input = input;
            *latency = chain(&bands[b], bl, br);
        }
        let aimed = Reads::of(params, latencies, sr);
        if switched.is_some() || std::mem::take(&mut self.released) {
            self.wait = aimed.reach;
        }
        let reads = self.reads.get_or_insert(Shift::new(aimed, READ_SECONDS, sr));
        reads.retarget(aimed);
        let reads = *reads;
        let mut peaks = [0.0f32; BANDS];
        for (b, peak) in peaks.iter_mut().enumerate().take(count) {
            let (from, to) = (start.bands[b], target.bands[b]);
            let [bl, br] = &mut split.bands_mut()[b];
            let (bl, br) = (&mut bl[..n], &mut br[..n]);
            let wet = &mut chained[b];
            let mut mix = mixes[b];
            let mut reading = reads;
            let (mut output, mut fader, mut heard) = (from.output, from.level, from.heard);
            for (i, (xl, xr)) in bl.iter_mut().zip(br.iter_mut()).enumerate() {
                wet[0].push(*xl);
                wet[1].push(*xr);
                mix = glide(mix, aims[b], smooth);
                let weight = reading.tick();
                let (was, now) = reading.ends();
                let (plain_l, plain_r) = read(&dry[b], (n - i + was.reach, n - i + now.reach), weight);
                let (chain_l, chain_r) = read(wet, (was.lags[b], now.lags[b]), weight);
                if level_moves {
                    output = settle(output, to.output, smooth);
                    fader = settle(fader, to.level, smooth);
                    heard = settle(heard, to.heard, smooth);
                }
                let gain = output * fader * heard;
                *xl = (plain_l + mix * (chain_l - plain_l)) * gain;
                *xr = (plain_r + mix * (chain_r - plain_r)) * gain;
                *peak = peak.max(xl.abs()).max(xr.abs());
            }
            mixes[b] = mix;
            (level.bands[b].output, level.bands[b].level, level.bands[b].heard) = (output, fader, heard);
        }
        let plain_len = ((PLAIN_FADE_SECONDS * sr) as usize).max(1);
        let mut plain_fade = *self.plain_fade.get_or_insert(if engaged { plain_len } else { 0 });
        let mut reading = reads;
        let mut wait = self.wait;
        let dip_still = self.dip.done(!dipping) && wait == 0 && !held;
        let opened = !dip_still && heard(&running) && heard(live) && running.latency(sr) == live.latency(sr);
        if dipping && self.dip.done(true) {
            self.open.settle(opened);
        }
        for i in 0..n {
            self.plain[0].push(l[i]);
            self.plain[1].push(r[i]);
            let weight = reading.tick();
            let (was, now) = reading.ends();
            let plain = read(&self.plain, (was.delay, now.delay), weight);
            let plain = [plain.0, plain.1];
            let bands = self.split.bands();
            let mut sum = [bands[0][0][i], bands[0][1][i]];
            for signal in &bands[1..count] {
                sum[0] += signal[0][i];
                sum[1] += signal[1][i];
            }
            plain_fade = if engaged { (plain_fade + 1).min(plain_len) } else { plain_fade.saturating_sub(1) };
            let mut out = if plain_fade >= plain_len {
                sum
            } else if plain_fade == 0 {
                plain
            } else {
                let m = plain_fade as f32 / plain_len as f32;
                [plain[0] + m * (sum[0] - plain[0]), plain[1] + m * (sum[1] - plain[1])]
            };
            if !dip_still {
                let shown = self.dip.tick(!dipping && wait == 0) as f32;
                wait = if dipping { wait } else { wait.saturating_sub(1) };
                let open = self.open.tick(opened) as f32;
                out = [blend(open * plain[0], out[0], shown), blend(open * plain[1], out[1], shown)];
            }
            l[i] = out[0];
            r[i] = out[1];
        }
        self.reach = aimed.reach;
        self.wait = wait;
        self.reads = Some(reading);
        self.level = Some(level);
        self.level_settled_for = (!level_moves).then_some(target);
        self.mixes = Some(mixes);
        self.plain_fade = Some(plain_fade);
        self.strips = peaks.map(|peak| [0.0, level_of(peak)]);
    }
}

impl Unit for Parallel {
    type Params = params::Parallel;

    fn new(sample_rate: f64, max_frames: usize) -> Parallel {
        let room = max_frames.max(1);
        let longest = params::Parallel::longest(sample_rate);
        Parallel {
            sample_rate,
            room,
            smooth: smoothing(GLIDE_SECONDS, sample_rate) as f32,
            level: None,
            level_settled_for: None,
            mixes: None,
            reads: None,
            split: Split::new(sample_rate, room),
            running: None,
            dip: settled(DIP_SECONDS, sample_rate, true),
            open: Fade::new(DIP_SECONDS, sample_rate),
            wait: 0,
            reach: 0,
            dry: std::array::from_fn(|_| lines(room + longest + 1)),
            chained: std::array::from_fn(|_| lines(longest + 2)),
            plain: lines(crossover::half(sample_rate) + longest + 2),
            plain_fade: None,
            strips: [[0.0; 2]; BANDS],
            silence: Silence::default(),
            held: 0,
            released: false,
        }
    }

    fn restart(&mut self) {
        if self.silence.lasting(self.sample_rate) {
            self.split.renew();
            for line in self.dry.iter_mut().chain(&mut self.chained).flatten().chain(&mut self.plain) {
                line.clear();
            }
            (self.level, self.level_settled_for, self.mixes, self.reads, self.running, self.plain_fade, self.wait) = (None, None, None, None, None, None, 0);
            self.dip.settle(true);
        }
    }

    fn reach(&self) -> Option<usize> {
        Some(self.reach)
    }

    fn strips(&self) -> [[f32; 2]; params::FREAK_BANDS] {
        self.strips
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &params::Parallel, wet: f32, _: &Clock) {
        self.route(l, r, params, wet, &mut |_, _, _| 0);
    }
}
