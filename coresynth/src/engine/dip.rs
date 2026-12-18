use super::filters::{self, Law};
use super::{Core, NoiseSmooth, OSCS, level_target, mod_levels};
use crate::params::{Modulator, Osc, PARAMS, Params, Target, WAVES};
use sdk::dsp::svf::DRIVE_ENGAGE;
use sdk::dsp::{Fade, OnePoleHp};

const DIP_SECONDS: f64 = 0.010;

#[derive(Debug)]
pub(super) struct Dip {
    fade: Fade,
    falling: bool,
    waiting: Option<Params>,
}

impl Dip {
    pub(super) fn new(sample_rate: f64) -> Dip {
        let mut fade = Fade::new(DIP_SECONDS, sample_rate);
        fade.settle(true);
        Dip { fade, falling: false, waiting: None }
    }

    pub(super) fn still(&self) -> bool {
        !self.falling && self.fade.done(true)
    }

    pub(super) fn ahead(&self) -> usize {
        if self.waiting.is_some() { self.fade.left(false).saturating_sub(1).max(1) } else { usize::MAX }
    }

    pub(super) fn tick(&mut self) -> f64 {
        let gain = self.fade.tick(!self.falling);
        self.falling &= self.fade.sounding();
        gain
    }

    fn fall(&mut self, params: Params) {
        self.waiting = Some(params);
        self.falling = true;
    }

    fn bottom(&self) -> bool {
        self.waiting.is_some() && self.fade.left(false) <= 1
    }

    fn rest(&mut self) -> Option<Params> {
        self.fade.settle(true);
        self.falling = false;
        self.waiting.take()
    }
}

fn osc(p: &Params, k: usize) -> &Osc {
    [&p.osc1, &p.osc2, &p.osc3, &p.osc4][k]
}

struct Heard {
    modulator: usize,
    bends: [bool; OSCS],
    synced: [bool; OSCS],
    sounds: [bool; OSCS],
    modulates: bool,
}

impl Heard {
    fn of(p: &Params) -> Heard {
        let modulator = if p.modulator == Modulator::Osc3 { 2 } else { 1 };
        let mod_level = mod_levels(&p.modulation);
        let bends = std::array::from_fn(|k| k != modulator && (osc(p, k).fm > 0.0 || p.motion.moves(Target::fm_of(k))));
        let synced = std::array::from_fn(|k| k != modulator && osc(p, k).sync);
        let sounds = std::array::from_fn(|k| {
            let osc = osc(p, k);
            osc.sounding() && (osc.level > 0.0 || mod_level[k] != 0.0 || p.motion.moves(level_target(k)))
        });
        let modulates = bends.contains(&true) || synced.contains(&true) || p.filter.on && p.filter.fm != 0.0;
        Heard { modulator, bends, synced, sounds, modulates }
    }
}

impl Core {
    pub fn set_params(&mut self, params: Params) {
        let latest = self.dip.waiting.unwrap_or(self.params);
        self.amounts.handle(&latest.filter, &params.filter);
        if self.dip.waiting.is_some() || self.heard && self.switches(&params) {
            self.dip.fall(params);
        } else {
            self.params = params;
            self.respread(self.heard);
        }
    }

    pub fn set_params_by_lane(&mut self, params: Params) {
        let was = self.params;
        match &mut self.dip.waiting {
            Some(waiting) => {
                for param in PARAMS {
                    let value = (param.get)(&params);
                    if value != (param.get)(waiting) {
                        (param.set)(&mut self.params, value);
                    }
                }
                *waiting = params;
            }
            None => self.params = params,
        }
        self.snap_lane_moves(&was);
    }

    fn switches(&self, to: &Params) -> bool {
        let from = &self.params;
        if Law::heard(&from.filter) != Law::heard(&to.filter) {
            return true;
        }
        let flipped = |k: usize| {
            let (was, next) = (osc(from, k), osc(to, k));
            was.shapes != next.shapes || was.linear_fm != next.linear_fm || was.sync != next.sync
        };
        if from.modulator == to.modulator && !(0..OSCS).any(flipped) {
            return false;
        }
        let (a, b) = (Heard::of(from), Heard::of(to));
        let modulated = a.modulates || b.modulates || from.filter.on && self.amounts.fm_sounding() || (0..OSCS).any(|k| self.ramps.fm_leaving(k));
        let changed = |k: usize| {
            let (was, next) = (osc(from, k), osc(to, k));
            let heard = a.sounds[k] || b.sounds[k] || self.ramps.leaving(k) || modulated && (k == a.modulator || k == b.modulator);
            let shaped = (0..WAVES).any(|slot| was.shapes[slot] != next.shapes[slot] && (was.levels[slot] > 0.0 || next.levels[slot] > 0.0 || self.ramps.slot_heard(k, slot)));
            let linear = was.linear_fm != next.linear_fm && (a.bends[k] || b.bends[k] || self.ramps.fm_leaving(k));
            heard && (shaped || linear || a.synced[k] != b.synced[k])
        };
        from.modulator != to.modulator && modulated || (0..OSCS).any(changed)
    }

    pub(super) fn ready(&mut self) {
        if self.dip.still() {
            return;
        }
        if !self.heard {
            self.calm();
        } else if self.dip.bottom() {
            self.land();
        }
    }

    pub(super) fn calm(&mut self) {
        if let Some(next) = self.dip.rest() {
            self.params = next;
            self.respread(false);
        }
    }

    fn land(&mut self) {
        let Some(next) = self.dip.waiting.take() else {
            return;
        };
        let was = std::mem::replace(&mut self.params, next);
        let (from, to) = (Law::heard(&was.filter), Law::heard(&next.filter));
        let shaped = f64::from(next.filter.drive as f32) > DRIVE_ENGAGE;
        let (before, after) = (Heard::of(&was).synced, Heard::of(&next).synced);
        let woken: [bool; OSCS] = std::array::from_fn(|k| after[k] && !before[k]);
        for voice in self.voices.iter_mut().filter(|voice| voice.active) {
            filters::land(&mut voice.filters, from, to, shaped);
            for (hp, woken) in voice.sync_hp.iter_mut().zip(woken) {
                if woken {
                    *hp = [OnePoleHp::default(); 2];
                }
            }
            voice.scatter.reset();
        }
        let (filter, noise) = (next.filter, next.noise);
        (self.last_filter_on, self.last_filter_mode) = (filter.on, filter.mode);
        self.cutoff.z = filter.cutoff_hz as f32;
        self.resonance.z = filter.resonance as f32;
        self.drive.z = filter.drive as f32;
        self.back.z = filter.feedback as f32;
        self.vel_amp.z = next.amp.velocity as f32;
        self.vel_filter.z = filter.env.velocity as f32;
        self.noise_smooth = NoiseSmooth { level: noise.level, tone: noise.tone, width: noise.width, high_pass_hz: noise.high_pass_hz, low_pass_hz: noise.low_pass_hz };
        self.curves.heat.land(&next.analog);
        self.landed = true;
        self.respread(false);
    }
}
