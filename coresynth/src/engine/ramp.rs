use super::{OSCS, Sound, fm_turns, mix_compensation, mod_levels, sign};
use crate::osc::Stepped;
use crate::params::{Osc, Params, WAVES, Wave};
use sdk::dsp::envelope::{GLIDE_SECONDS, frames};
use sdk::dsp::noise::NoiseColor;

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

#[derive(Clone, Copy, Debug)]
pub(super) struct Ramps {
    mixes: [Ramp<Mixed>; OSCS],
    signs: [Ramp<f64>; OSCS],
    fm: [Ramp<f64>; OSCS],
    noise: Ramp<f64>,
    color: Ramp<NoiseColor>,
    stack: Ramp<f64>,
}

fn noise_gate(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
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
        }
    }

    pub(super) fn aim(&mut self, params: &Params, heard: bool) {
        for (ramp, mixed) in self.mixes.iter_mut().zip(mixes_of(params)) {
            ramp.set(mixed, heard);
        }
        for ((sign_ramp, fm_ramp), osc) in self.signs.iter_mut().zip(&mut self.fm).zip(params.oscs()) {
            sign_ramp.set(sign(&osc), heard);
            fm_ramp.set(osc.fm, heard);
        }
        self.stack.set(params.stack_spread, heard);
        let hissing = self.noise.to > 0.0 || self.noise.moving();
        self.noise.set(noise_gate(params.noise.on), heard);
        if heard && hissing {
            self.color.follow(params.noise.color);
        } else {
            self.color.snap(params.noise.color);
        }
    }

    pub(super) fn pass(&mut self, n: usize) {
        for ramp in &mut self.mixes {
            ramp.pass(n);
        }
        for ramp in self.signs.iter_mut().chain(&mut self.fm).chain([&mut self.noise, &mut self.stack]) {
            ramp.pass(n);
        }
        self.color.pass(n);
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
