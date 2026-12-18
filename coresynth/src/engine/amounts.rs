use super::{CAPACITY, MOD_CUTOFF_OCTAVES};
use crate::params::{Filter, Modulation};
use sdk::dsp::Fade;
use sdk::dsp::envelope::{GLIDE_SECONDS, Ramp, frames};
use sdk::dsp::svf::DRIVE_ENGAGE;

const ENV_OCTAVES: f64 = 5.0;

#[derive(Debug)]
pub(super) struct Eased {
    ramp: Ramp,
    pub(super) at: Vec<f64>,
}

impl Eased {
    fn new(value: f64) -> Eased {
        Eased { ramp: Ramp::new(value), at: vec![value; CAPACITY] }
    }

    fn run(&mut self, aim: f64, frames: u32, glide: bool, n: usize) {
        self.ramp.aim(aim, frames);
        if !glide {
            self.ramp.snap();
        }
        for at in &mut self.at[..n] {
            *at = self.ramp.tick();
        }
    }
}

#[derive(Debug)]
pub(super) struct Slew {
    fade: Fade,
    alpha: f64,
    live: bool,
    laned: bool,
    pub(super) share: Vec<f64>,
}

pub(super) struct Slewing {
    pub(super) alpha: Option<f64>,
    pub(super) joins: bool,
}

fn slews(filter: &Filter) -> bool {
    filter.mod_slew_ms > 0.0
}

impl Slew {
    fn new(alpha: Option<f64>, sample_rate: f64) -> Slew {
        let mut fade = Fade::new(f64::from(GLIDE_SECONDS), sample_rate);
        fade.settle(alpha.is_some());
        Slew { fade, alpha: alpha.unwrap_or(1.0), live: alpha.is_some(), laned: false, share: vec![fade.share(); CAPACITY] }
    }

    pub(super) fn run(&mut self, alpha: Option<f64>, filtering: bool, glide: bool, n: usize) -> Slewing {
        let on = alpha.is_some();
        if let Some(alpha) = alpha {
            self.alpha = alpha;
        }
        if !(filtering && glide) {
            self.fade.settle(on);
        }
        if !filtering {
            return Slewing { alpha, joins: false };
        }
        let live = on || self.fade.sounding();
        for share in &mut self.share[..n] {
            *share = self.fade.tick(on);
        }
        let joins = live && !self.live && !self.laned;
        (self.live, self.laned) = (live, false);
        Slewing { alpha: live.then_some(self.alpha), joins }
    }
}

#[derive(Debug)]
pub(super) struct Shaping {
    fade: Fade,
    laned: bool,
    pub(super) share: Vec<f64>,
}

impl Shaping {
    fn new(drive: f64, sample_rate: f64) -> Shaping {
        let mut fade = Fade::new(f64::from(GLIDE_SECONDS), sample_rate);
        fade.settle(drive > DRIVE_ENGAGE);
        Shaping { fade, laned: false, share: vec![fade.share(); CAPACITY] }
    }

    pub(super) fn follow(&mut self, i: usize, drive: f64, glide: bool) {
        let on = drive > DRIVE_ENGAGE;
        if !glide || self.laned {
            self.fade.settle(on);
        }
        self.share[i] = self.fade.tick(on);
    }
}

#[derive(Debug)]
pub(super) struct Amounts {
    pub(super) env: Eased,
    pub(super) key: Eased,
    pub(super) fm: Eased,
    pub(super) resonance: Eased,
    pub(super) mod_cutoff: Eased,
    pub(super) slew: Slew,
    pub(super) shaping: Shaping,
    frames: u32,
}

fn aims(filter: &Filter, modulation: &Modulation) -> [f64; 5] {
    [filter.env_amount * ENV_OCTAVES, filter.key_track, filter.fm * MOD_CUTOFF_OCTAVES, filter.resonance_velocity, modulation.cutoff]
}

impl Amounts {
    pub(super) fn new(filter: &Filter, modulation: &Modulation, slew: Option<f64>, sample_rate: f64) -> Amounts {
        let [env, key, fm, resonance, mod_cutoff] = aims(filter, modulation).map(Eased::new);
        let shaping = Shaping::new(f64::from(filter.drive as f32), sample_rate);
        Amounts { env, key, fm, resonance, mod_cutoff, slew: Slew::new(slew, sample_rate), shaping, frames: frames(GLIDE_SECONDS, sample_rate as f32) }
    }

    fn all(&mut self) -> [&mut Eased; 5] {
        [&mut self.env, &mut self.key, &mut self.fm, &mut self.resonance, &mut self.mod_cutoff]
    }

    pub(super) fn run(&mut self, filter: &Filter, modulation: &Modulation, filtering: bool, glide: bool, n: usize) {
        let frames = self.frames;
        let n = if filtering { n } else { 0 };
        for (eased, aim) in self.all().into_iter().zip(aims(filter, modulation)) {
            eased.run(aim, frames, filtering && glide, n);
        }
    }

    pub(super) fn land(&mut self, was: (&Filter, &Modulation), now: (&Filter, &Modulation)) {
        for (eased, (from, to)) in self.all().into_iter().zip(aims(was.0, was.1).into_iter().zip(aims(now.0, now.1))) {
            if from != to {
                eased.ramp = Ramp::new(to);
            }
        }
        if slews(was.0) != slews(now.0) {
            self.slew.fade.settle(slews(now.0));
            self.slew.laned = true;
        }
        if was.0.drive != now.0.drive {
            self.shaping.laned = true;
        }
    }

    pub(super) fn handle(&mut self, was: &Filter, now: &Filter) {
        if slews(was) != slews(now) {
            self.slew.laned = false;
        }
        if was.drive != now.drive {
            self.shaping.laned = false;
        }
    }

    pub(super) fn fm_sounding(&self) -> bool {
        self.fm.ramp.now() != 0.0
    }
}
