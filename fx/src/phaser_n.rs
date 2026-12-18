use crate::Clock;
use crate::bands::{Engine, GLIDE_SECONDS, Multiband};
use crate::lfo_shape::{begun, turns};
use crate::params::PhaserNStage;
use sdk::dsp::cut::{Bands, Corner, Cut, Split, Warped};
use sdk::dsp::{self, Mix, OnePoleHp};
use std::f64::consts::{PI, TAU};

const MAX_STAGES: usize = 16;
const FADE_SECONDS: f64 = 0.010;
const LOWEST_HEARD_HZ: f64 = 20.0;
const HIGHEST_HEARD_HZ: f64 = 20_000.0;
const NYQUIST_SHARE: f64 = 0.45;
const TICKLE: f64 = 1e-25;

#[derive(Clone, Copy)]
struct Knobs {
    rate: f64,
    depth: f64,
    center_octave: f64,
    lead_turns: f64,
    feedback: f64,
}

impl Knobs {
    fn of(p: &PhaserNStage, clock: &Clock) -> Knobs {
        Knobs {
            rate: clock.rate(p.sync, p.division, p.rate_hz),
            depth: p.depth_octaves,
            center_octave: p.center_hz.log2(),
            lead_turns: p.spread / 2.0,
            feedback: loop_gain(p.feedback),
        }
    }

    fn approach(&mut self, target: &Knobs, glide: f64) {
        self.rate += glide * (target.rate - self.rate);
        self.depth += glide * (target.depth - self.depth);
        self.center_octave += glide * (target.center_octave - self.center_octave);
        self.lead_turns += glide * (target.lead_turns - self.lead_turns);
        self.feedback += glide * (target.feedback - self.feedback);
    }
}

#[derive(Clone, Copy)]
struct Corners {
    low: Corner,
    high: Corner,
}

impl Corners {
    fn of(p: &PhaserNStage) -> Corners {
        Corners { low: Corner::low(p.low_cut_hz, p.low_cut_slope), high: Corner::high(p.high_cut_hz, p.high_cut_slope) }
    }

    fn approach(&mut self, target: &Corners, glide: f64) {
        self.low.glide(&target.low, glide);
        self.high.glide(&target.high, glide);
    }

    fn cuts(&self, sample_rate: f64) -> Cuts {
        Cuts { low: self.low.warped(sample_rate), high: self.high.warped(sample_rate) }
    }
}

#[derive(Clone, Copy)]
struct Cuts {
    low: Warped,
    high: Warped,
}

#[derive(Clone, Copy)]
struct Limits {
    inv_sr: f64,
    floor_hz: f64,
    ceiling_hz: f64,
    dc_pole: f64,
}

impl Limits {
    fn at(sample_rate: f64) -> Limits {
        Limits {
            inv_sr: 1.0 / sample_rate,
            floor_hz: LOWEST_HEARD_HZ,
            ceiling_hz: HIGHEST_HEARD_HZ.min(NYQUIST_SHARE * sample_rate),
            dc_pole: (-TAU * LOWEST_HEARD_HZ / sample_rate).exp(),
        }
    }
}

fn loop_gain(feedback: f64) -> f64 {
    f64::from(dsp::shaped_feedback(feedback)).abs().max(feedback.abs()).copysign(feedback)
}

#[derive(Clone, Copy)]
struct Lattice {
    reflect: f64,
    pass: f64,
}

impl Lattice {
    fn at(hz: f64, inv_sr: f64) -> Lattice {
        let t = (PI * hz * inv_sr).tan();
        Lattice { reflect: (t - 1.0) / (t + 1.0), pass: 2.0 * t.sqrt() / (t + 1.0) }
    }
}

#[derive(Clone, Copy, Default)]
struct Stage {
    held: f64,
}

impl Stage {
    fn tick(&mut self, x: f64, at: Lattice) -> f64 {
        let y = at.reflect * x + at.pass * self.held;
        self.held = at.pass * x - at.reflect * self.held;
        y
    }
}

#[derive(Clone, Copy)]
struct Fed {
    whole: f64,
    highs: f64,
}

#[derive(Clone, Copy)]
struct Line {
    stages: [Stage; MAX_STAGES],
    returned: f64,
    dc: OnePoleHp<f64>,
    low_cut: Split,
    high_cut: Cut,
}

impl Default for Line {
    fn default() -> Line {
        Line { stages: [Stage::default(); MAX_STAGES], returned: 0.0, dc: OnePoleHp::default(), low_cut: Split::default(), high_cut: Cut::HIGH }
    }
}

impl Line {
    fn run(&mut self, fed: Fed, count: usize, at: Lattice, feedback: f64, cuts: &Cuts, dc_pole: f64) -> f64 {
        let looped = fed.whole + feedback * self.returned;
        let mut swept = if looped.is_finite() { self.low_cut.tick(looped, &cuts.low).highs } else { looped };
        for stage in &mut self.stages[..count] {
            swept = stage.tick(swept, at);
        }
        let swept = if swept.is_finite() { self.high_cut.tick(swept, &cuts.high) } else { swept };
        self.returned = self.dc.tick(swept, dc_pole);
        (fed.highs + swept) / 2.0
    }
}

#[derive(Clone, Copy)]
struct Circuit {
    count: usize,
    phase: f64,
    lines: [Line; 2],
}

impl Circuit {
    fn new(count: usize) -> Circuit {
        Circuit { count, phase: 0.0, lines: [Line::default(); 2] }
    }

    fn rewire(&mut self, count: usize) {
        if count > self.count {
            for line in &mut self.lines {
                line.stages[self.count..count].fill(Stage::default());
            }
        }
        self.count = count;
    }

    fn run(&mut self, fed: [Fed; 2], knobs: &Knobs, cuts: &Cuts, limits: &Limits) -> [f64; 2] {
        let phases = [self.phase, self.phase + knobs.lead_turns];
        self.phase += knobs.rate * limits.inv_sr;
        self.phase -= self.phase.floor();
        let mut out = [0.0; 2];
        for ((out, line), (fed, phase)) in out.iter_mut().zip(&mut self.lines).zip(fed.into_iter().zip(phases)) {
            let octave = knobs.center_octave + knobs.depth / 2.0 * dsp::sine(phase);
            let hz = octave.exp2().clamp(limits.floor_hz, limits.ceiling_hz);
            *out = line.run(fed, self.count, Lattice::at(hz, limits.inv_sr), knobs.feedback, cuts, limits.dc_pole);
        }
        out
    }
}

pub type PhaserN = Multiband<PhaserNEngine>;

pub struct PhaserNEngine {
    sample_rate: f64,
    limits: Limits,
    glide: f64,
    fade_len: usize,
    circuit: Circuit,
    outgoing: Circuit,
    fade_left: usize,
    knobs: Option<Knobs>,
    corners: Option<Corners>,
    split: [Split; 2],
    mix: Mix,
    tickle: f64,
    restarting: bool,
    joining: bool,
    broken: bool,
}

fn summed(bands: [Bands; 2]) -> [f32; 2] {
    bands.map(|band| (band.lows + band.highs) as f32)
}

impl PhaserNEngine {
    fn resting(&self, wet: f32) -> bool {
        wet <= 0.0 && self.mix.z <= 0.0
    }

    fn parted(&mut self, dry: [f64; 2], aim: &Corners) -> ([Bands; 2], Cuts) {
        let corners = self.corners.get_or_insert(*aim);
        corners.approach(aim, self.glide);
        let cuts = corners.cuts(self.sample_rate);
        let [left, right] = &mut self.split;
        ([left.tick(dry[0], &cuts.low), right.tick(dry[1], &cuts.low)], cuts)
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], p: &PhaserNStage, wet: f32, clock: &Clock) {
        let aim = Corners::of(p);
        if self.resting(wet) {
            self.restarting = true;
            self.joining = false;
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                [*l, *r] = summed(self.parted([f64::from(*l), f64::from(*r)], &aim).0);
            }
            return;
        }
        let count = p.stage_count();
        let target = Knobs::of(p, clock);
        let mut knobs = self.knobs.unwrap_or(target);
        let joins = self.joining && self.knobs.is_some();
        let waits = joins && self.fade_left > 0;
        if self.restarting && !waits {
            self.restarting = false;
            let (_, phase) = begun(0.0, turns(clock, p.sync, p.division, target.rate));
            if joins {
                self.outgoing = self.circuit;
                self.fade_left = self.fade_len;
            } else {
                self.outgoing.phase = phase;
            }
            self.circuit.phase = phase;
        }
        self.joining &= self.restarting;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let dry = [f64::from(*l), f64::from(*r)];
            let (bands, cuts) = self.parted(dry, &aim);
            if self.resting(wet) {
                self.restarting = true;
                self.joining = false;
                [*l, *r] = summed(bands);
                continue;
            }
            if self.fade_left == 0 && !self.restarting && count != self.circuit.count {
                self.outgoing = self.circuit;
                self.circuit.rewire(count);
                self.fade_left = self.fade_len;
            }
            self.tickle = -self.tickle;
            knobs.approach(&target, self.glide);
            let tickle = self.tickle;
            let fed = [0, 1].map(|side| Fed { whole: dry[side] + tickle, highs: bands[side].highs + tickle });
            let mut phased = self.circuit.run(fed, &knobs, &cuts, &self.limits);
            if self.fade_left > 0 {
                let fading = self.outgoing.run(fed, &knobs, &cuts, &self.limits);
                let gain = (self.fade_len - self.fade_left) as f64 / self.fade_len as f64;
                for (now, was) in phased.iter_mut().zip(fading) {
                    *now = gain * *now + (1.0 - gain) * was;
                }
                self.fade_left -= 1;
            }
            let mix = f64::from(self.mix.tick(wet));
            [*l, *r] = [0, 1].map(|side| ((1.0 - mix) * (bands[side].lows + bands[side].highs) + mix * (bands[side].lows + phased[side])) as f32);
            self.broken |= !l.is_finite() || !r.is_finite();
        }
        self.knobs = Some(knobs);
    }
}

impl Engine for PhaserNEngine {
    type Stage = PhaserNStage;

    fn new(sample_rate: f64, _: usize) -> PhaserNEngine {
        let circuit = Circuit::new(PhaserNStage::DEFAULT.stage_count());
        PhaserNEngine {
            sample_rate,
            limits: Limits::at(sample_rate),
            glide: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            fade_len: ((FADE_SECONDS * sample_rate) as usize).max(1),
            circuit,
            outgoing: circuit,
            fade_left: 0,
            knobs: None,
            corners: None,
            split: [Split::default(); 2],
            mix: Mix::new(sample_rate),
            tickle: TICKLE,
            restarting: true,
            joining: false,
            broken: false,
        }
    }

    fn clear(&mut self) {
        *self = PhaserNEngine::new(self.sample_rate, 0);
    }

    fn restart(&mut self) {
        if self.broken {
            self.clear();
        }
        self.restarting = true;
        self.joining = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], stage: &PhaserNStage, wet: f32, clock: &Clock) {
        dsp::sanitize(l, r);
        let n = l.len().min(r.len());
        self.run(&mut l[..n], &mut r[..n], stage, wet.clamp(0.0, 1.0), clock);
    }
}
