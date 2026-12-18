use super::{OSCS, Sound, fm_turns, mix_compensation, mod_levels, sign};
use crate::osc::Stepped;
use crate::params::{Osc, Params, WAVES, Wave};
use sdk::dsp::envelope::{GLIDE_SECONDS, frames};
use sdk::dsp::noise::NoiseColor;
use sdk::dsp::unison::{MAX_UNISON, Spread};

pub(super) trait Lerp: Copy + PartialEq {
    fn toward(self, to: Self, share: f64) -> Self;
}

impl Lerp for f64 {
    fn toward(self, to: f64, share: f64) -> f64 {
        self + (to - self) * share
    }
}

impl<const N: usize> Lerp for [f64; N] {
    fn toward(self, to: [f64; N], share: f64) -> [f64; N] {
        std::array::from_fn(|k| self[k].toward(to[k], share))
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Ramp<T> {
    pub(super) from: T,
    pub(super) to: T,
    done: usize,
    span: usize,
}

impl<T: Copy + PartialEq> Ramp<T> {
    fn new(value: T, span: usize) -> Ramp<T> {
        Ramp { from: value, to: value, done: span, span }
    }

    pub(super) fn moving(&self) -> bool {
        self.done < self.span
    }

    pub(super) fn share(&self, i: usize) -> Option<f64> {
        let done = self.done + i + 1;
        (done < self.span).then(|| done as f64 / self.span as f64)
    }

    fn snap(&mut self, value: T) {
        *self = Ramp::new(value, self.span);
    }

    fn set(&mut self, value: T, heard: bool)
    where
        T: Lerp,
    {
        if heard {
            self.aim(value);
        } else {
            self.snap(value);
        }
    }

    fn pass(&mut self, n: usize) {
        self.done = (self.done + n).min(self.span);
    }

    fn follow(&mut self, to: T) {
        if to == self.to {
            return;
        }
        if !self.moving() {
            (self.from, self.to, self.done) = (self.to, to, 0);
        } else if to == self.from {
            (self.from, self.to, self.done) = (self.to, self.from, self.span - self.done);
        }
    }
}

impl<T: Lerp> Ramp<T> {
    fn now(&self) -> T {
        if self.moving() { self.from.toward(self.to, self.done as f64 / self.span as f64) } else { self.to }
    }

    fn aim(&mut self, to: T) {
        if to != self.to {
            (self.from, self.to, self.done) = (self.now(), to, 0);
        }
    }

    pub(super) fn at(&self, i: usize) -> Option<T> {
        self.share(i).map(|share| self.from.toward(self.to, share))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mixed {
    level: f64,
    mod_level: f64,
    levels: [f64; WAVES],
    comp: f64,
}

impl Mixed {
    fn of(osc: &Osc, mod_level: f64) -> Mixed {
        Mixed { level: osc.level, mod_level, levels: osc.levels, comp: mix_compensation(osc.levels) }
    }

    fn heard(&self) -> bool {
        self.comp > 0.0 && (self.level > 0.0 || self.mod_level != 0.0)
    }
}

impl Lerp for Mixed {
    fn toward(self, to: Mixed, share: f64) -> Mixed {
        Mixed { level: self.level.toward(to.level, share), mod_level: self.mod_level.toward(to.mod_level, share), levels: self.levels.toward(to.levels, share), comp: self.comp.toward(to.comp, share) }
    }
}

impl Ramp<Mixed> {
    fn land(&mut self, was: Mixed, now: Mixed) {
        if was == now {
            return;
        }
        let pin = |from: &mut f64, to: &mut f64, was: f64, now: f64| {
            if was != now {
                (*from, *to) = (now, now);
            }
        };
        pin(&mut self.from.level, &mut self.to.level, was.level, now.level);
        pin(&mut self.from.mod_level, &mut self.to.mod_level, was.mod_level, now.mod_level);
        for slot in 0..WAVES {
            pin(&mut self.from.levels[slot], &mut self.to.levels[slot], was.levels[slot], now.levels[slot]);
        }
        if was.levels != now.levels {
            self.to.comp = mix_compensation(self.to.levels);
            self.from.comp = if self.from.levels == self.to.levels { self.to.comp } else { mix_compensation(self.from.levels) };
        }
        if self.from == self.to {
            self.done = self.span;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Gains {
    l: [f64; MAX_UNISON],
    r: [f64; MAX_UNISON],
}

impl Gains {
    fn of(spread: &Spread) -> Gains {
        Gains { l: spread.gain_l, r: spread.gain_r }
    }

    fn live(&self) -> usize {
        (0..MAX_UNISON).rev().find(|u| self.l[*u] != 0.0 || self.r[*u] != 0.0).map_or(0, |u| u + 1)
    }
}

impl Lerp for Gains {
    fn toward(self, to: Gains, share: f64) -> Gains {
        Gains { l: self.l.toward(to.l, share), r: self.r.toward(to.r, share) }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Ramps {
    mixes: [Ramp<Mixed>; OSCS],
    signs: [Ramp<f64>; OSCS],
    fm: [Ramp<f64>; OSCS],
    noise: Ramp<f64>,
    color: Ramp<NoiseColor>,
    stack: Ramp<f64>,
    pan: Ramp<f64>,
    purity: [Ramp<f64>; OSCS],
    counts: [Ramp<usize>; OSCS],
    gains: [Ramp<Gains>; OSCS],
}

fn noise_gate(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

fn purity(osc: &Osc) -> f64 {
    if osc.pure() { 1.0 } else { 0.0 }
}

fn mixes_of(params: &Params) -> [Mixed; OSCS] {
    let oscs = params.oscs();
    let mod_level = mod_levels(&params.modulation);
    std::array::from_fn(|k| Mixed::of(&oscs[k], mod_level[k]))
}

impl Ramps {
    pub(super) fn new(params: &Params, sample_rate: f64) -> Ramps {
        let span = frames(GLIDE_SECONDS, sample_rate as f32).max(1) as usize;
        Ramps {
            mixes: mixes_of(params).map(|mixed| Ramp::new(mixed, span)),
            signs: params.oscs().map(|osc| Ramp::new(sign(&osc), span)),
            fm: params.oscs().map(|osc| Ramp::new(osc.fm, span)),
            noise: Ramp::new(noise_gate(params.noise.on), span),
            color: Ramp::new(params.noise.color, span),
            stack: Ramp::new(params.stack_spread, span),
            pan: Ramp::new(params.modulation.pan, span),
            purity: params.oscs().map(|osc| Ramp::new(purity(&osc), span)),
            counts: params.oscs().map(|osc| Ramp::new(osc.unison.clamp(1, MAX_UNISON), span)),
            gains: [Ramp::new(Gains::default(), span); OSCS],
        }
    }

    pub(super) fn aim(&mut self, params: &Params, heard: bool) {
        for (ramp, mixed) in self.mixes.iter_mut().zip(mixes_of(params)) {
            ramp.set(mixed, heard);
        }
        for (((sign_ramp, fm_ramp), purity_ramp), osc) in self.signs.iter_mut().zip(&mut self.fm).zip(&mut self.purity).zip(params.oscs()) {
            sign_ramp.set(sign(&osc), heard);
            fm_ramp.set(osc.fm, heard);
            purity_ramp.set(purity(&osc), heard);
        }
        self.stack.set(params.stack_spread, heard);
        self.pan.set(params.modulation.pan, heard);
        let hissing = self.noise.to > 0.0 || self.noise.moving();
        self.noise.set(noise_gate(params.noise.on), heard);
        if heard && hissing {
            self.color.follow(params.noise.color);
        } else {
            self.color.snap(params.noise.color);
        }
    }

    pub(super) fn land(&mut self, was: &Params, now: &Params) {
        for ((ramp, from), to) in self.mixes.iter_mut().zip(mixes_of(was)).zip(mixes_of(now)) {
            ramp.land(from, to);
        }
        for (k, (from, to)) in was.oscs().iter().zip(now.oscs()).enumerate() {
            if from.fm != to.fm {
                self.fm[k].snap(to.fm);
            }
            if purity(from) != purity(&to) {
                self.purity[k].snap(purity(&to));
            }
        }
        if was.stack_spread != now.stack_spread {
            self.stack.snap(now.stack_spread);
        }
        if was.modulation.pan != now.modulation.pan {
            self.pan.snap(now.modulation.pan);
        }
    }

    pub(super) fn pass(&mut self, n: usize) {
        for ramp in &mut self.mixes {
            ramp.pass(n);
        }
        for ramp in self.signs.iter_mut().chain(&mut self.fm).chain(&mut self.purity).chain([&mut self.noise, &mut self.stack, &mut self.pan]) {
            ramp.pass(n);
        }
        self.color.pass(n);
        for ramp in &mut self.counts {
            ramp.pass(n);
        }
        for ramp in &mut self.gains {
            ramp.pass(n);
        }
    }

    pub(super) fn recount(&mut self, params: &Params, heard: [bool; OSCS]) {
        for ((ramp, osc), heard) in self.counts.iter_mut().zip(params.oscs()).zip(heard) {
            let count = osc.unison.clamp(1, MAX_UNISON);
            if heard {
                ramp.follow(count);
            } else {
                ramp.snap(count);
            }
        }
    }

    pub(super) fn count(&self, osc: usize) -> usize {
        self.counts[osc].to
    }

    pub(super) fn spread(&mut self, spread: &[Spread; OSCS], heard: [bool; OSCS]) {
        for ((ramp, spread), heard) in self.gains.iter_mut().zip(spread).zip(heard) {
            ramp.set(Gains::of(spread), heard);
        }
    }

    pub(super) fn copies(&self, osc: usize) -> usize {
        let (counts, gains) = (&self.counts[osc], &self.gains[osc]);
        let leaving = if counts.moving() { counts.from } else { 0 };
        let fading = if gains.moving() { gains.from.live() } else { 0 };
        counts.to.max(leaving).max(fading)
    }

    pub(super) fn unison_share(&self, osc: usize, i: usize) -> Option<f64> {
        self.gains[osc].share(i)
    }

    pub(super) fn unison_gains(&self, osc: usize, u: usize, share: Option<f64>, spread: &Spread) -> (f64, f64) {
        match share {
            Some(share) => {
                let Ramp { from, to, .. } = &self.gains[osc];
                (from.l[u].toward(to.l[u], share), from.r[u].toward(to.r[u], share))
            }
            None => (spread.gain_l[u], spread.gain_r[u]),
        }
    }

    pub(super) fn remap(&self, osc: usize, i: usize) -> Option<(usize, usize, f64)> {
        let counts = &self.counts[osc];
        counts.share(i).map(|share| (counts.from, counts.to, share))
    }

    pub(super) fn moving(&self, osc: usize) -> bool {
        self.mixes[osc].moving() || self.signs[osc].moving() || self.fm[osc].moving()
    }

    pub(super) fn fm_leaving(&self, osc: usize) -> bool {
        let fm = &self.fm[osc];
        fm.moving() && fm.from != 0.0
    }

    pub(super) fn stack_moving(&self) -> bool {
        self.stack.moving()
    }

    pub(super) fn stack_spread(&self, i: usize) -> Option<f64> {
        self.stack.at(i)
    }

    pub(super) fn purifying(&self) -> bool {
        self.purity.iter().any(Ramp::moving)
    }

    pub(super) fn purity(&self, osc: usize, i: usize) -> Option<f64> {
        self.purity[osc].at(i)
    }

    pub(super) fn mod_pan(&self, i: usize) -> Option<f64> {
        self.pan.at(i)
    }

    pub(super) fn noise_fading(&self) -> bool {
        self.noise.moving()
    }

    pub(super) fn noise_lingers(&self) -> bool {
        self.noise.moving() && self.noise.from > 0.0
    }

    pub(super) fn noise_gate(&self, i: usize) -> f64 {
        self.noise.at(i).unwrap_or(self.noise.to)
    }

    pub(super) fn noise_color(&self) -> NoiseColor {
        self.color.to
    }

    pub(super) fn noise_from(&self, i: usize) -> Option<(NoiseColor, f64)> {
        self.color.share(i).map(|share| (self.color.from, share))
    }

    pub(super) fn slot_heard(&self, osc: usize, slot: usize) -> bool {
        let mix = &self.mixes[osc];
        mix.to.levels[slot] > 0.0 || mix.moving() && mix.from.levels[slot] > 0.0
    }

    pub(super) fn leaving(&self, osc: usize) -> bool {
        let mix = &self.mixes[osc];
        mix.moving() && mix.from.heard()
    }

    pub(super) fn sound(&self, osc: usize, i: usize, raw: &Sound, shapes: &[Wave; WAVES]) -> Option<Sound> {
        let (mixed, sign, fm) = (self.mixes[osc].at(i), self.signs[osc].at(i), self.fm[osc].at(i));
        if mixed.is_none() && sign.is_none() && fm.is_none() {
            return None;
        }
        let mut sound = *raw;
        if let Some(mixed) = mixed {
            sound = Sound { level: mixed.level, mod_level: mixed.mod_level, levels: mixed.levels, comp: mixed.comp, stepped: Stepped::of(shapes, &mixed.levels), ..sound };
        }
        if let Some(sign) = sign {
            sound.sign = sign;
        }
        if let Some(fm) = fm {
            sound.fm_turns = fm_turns(fm);
        }
        Some(sound)
    }
}
