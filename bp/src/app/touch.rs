use super::*;
use super::automation::Armed;
use super::serve::{armed_landed, landings};
use super::session::host_landed;
use std::borrow::Cow;

pub(super) struct Touch {
    bases: Vec<(Grip, Option<f64>)>,
    held: Vec<Grip>,
    seeded: Option<Box<(Project, Project)>>,
}

fn armed_of(grip: &Grip) -> Armed {
    Armed { aim: grip.aim.clone(), lfo: grip.lfo }
}

fn aimed(mut lanes: Automation, aim: &Aim) -> Automation {
    lanes.curves.iter_mut().for_each(|curve| curve.aim = aim.clone());
    lanes.lfos.iter_mut().for_each(|lfo| lfo.aim = aim.clone());
    lanes
}

fn carry(grips: &mut Vec<(Grip, Option<Automation>)>, touch: &mut Option<Touch>, follow: impl Fn(&Grip) -> Option<Grip>) {
    *grips = grips.iter().filter_map(|(grip, kept)| follow(grip).map(|now| (now.clone(), kept.clone().map(|kept| aimed(kept, &now.aim))))).collect();
    *touch = touch.take().map(|touch| Touch { bases: touch.bases.iter().filter_map(|(grip, base)| follow(grip).map(|now| (now, *base))).collect(), held: touch.held.iter().filter_map(&follow).collect(), seeded: touch.seeded });
}

fn touchable(target: Hover) -> bool {
    matches!(target, Hover::Face | Hover::Rack | Hover::Bands | Hover::Chain(_) | Hover::Lfo(_) | Hover::Volume(_) | Hover::Master | Hover::TrackSend(..))
}

impl App {
    pub(super) fn touch_down(&mut self, target: Hover) {
        self.touch = None;
        if !touchable(target) {
            return;
        }
        let lanes: Vec<Grip> = self.project.hosts().flat_map(|host| self.project.automation(host).gripped(host)).collect();
        let bases = lanes.into_iter().map(|grip| {
            let base = self.base_travel(grip.host, &armed_of(&grip));
            (grip, base)
        });
        self.touch = Some(Touch { bases: bases.collect(), held: Vec::new(), seeded: None });
    }

    pub(super) fn gripped(&self) -> Vec<Grip> {
        let held = self.touch.iter().flat_map(|touch| touch.held.iter());
        let mut gripped: Vec<Grip> = Vec::new();
        for grip in self.grips.iter().map(|(grip, _)| grip).chain(held) {
            if !gripped.contains(grip) {
                gripped.push(grip.clone());
            }
        }
        gripped
    }

    pub(super) fn heard_lanes(&self, host: Host) -> Cow<'_, Automation> {
        let lanes = self.project.automation(host);
        let gripped = self.gripped();
        if gripped.iter().any(|grip| grip.host == host) { Cow::Owned(lanes.loosened(host, &gripped)) } else { Cow::Borrowed(lanes) }
    }

    fn set_base_travel(&mut self, host: Host, aim: &Aim, travel: f64) {
        match aim {
            Aim::Gain => {
                let gain = position_to_gain(travel as f32);
                match host {
                    Host::Track(track) => self.project.tracks[track].gain = gain,
                    Host::Send(send) => self.project.sends[send].gain = gain,
                    Host::Master => self.project.master.gain = gain,
                }
            }
            Aim::Send(send) => {
                if let Some(level) = host.track().and_then(|track| self.project.tracks[track].sends.get_mut(*send)) {
                    *level = travel as f32;
                }
            }
            Aim::Level(row) | Aim::Wet(row) => {
                if let Some(entry) = self.project.rack_mut(host).get_mut(*row) {
                    entry.set_mix(travel);
                }
            }
            Aim::Knob { row, band, name } => {
                if let Some(entry) = self.project.rack_mut(host).get_mut(*row) {
                    entry.set_travel(band, name, travel);
                }
            }
        }
    }

    pub(super) fn seed(&mut self, host: Host, aim: Aim) {
        if self.touch.as_ref().is_none_or(|touch| touch.seeded.is_some()) {
            return;
        }
        let Some(heard) = self.strip_travel(host, &aim) else {
            return;
        };
        let before = self.project.clone();
        self.set_base_travel(host, &aim, heard);
        if self.project == before {
            return;
        }
        let seeded = Box::new((before, self.project.clone()));
        if let Some(touch) = &mut self.touch {
            touch.seeded = Some(seeded);
        }
    }

    pub(super) fn step_as_press(&mut self, host: Host, aim: Option<Aim>, step: impl FnOnce(&mut App) -> bool) -> bool {
        let pressed = self.touch.take();
        self.touch_down(Hover::Face);
        if let Some(aim) = aim {
            self.seed(host, aim);
        }
        let stepped = step(self);
        self.lift_touch();
        self.touch = pressed;
        stepped
    }

    pub(super) fn hold_touch(&mut self) {
        let Some(touch) = &self.touch else {
            return;
        };
        let lanes: Vec<Grip> = self.project.hosts().flat_map(|host| self.project.automation(host).gripped(host)).collect();
        let reshaped = !lanes.iter().eq(touch.bases.iter().map(|(grip, _)| grip));
        let moved: Vec<Grip> = touch.bases.iter().filter(|(grip, base)| !reshaped && !touch.held.contains(grip) && self.base_travel(grip.host, &armed_of(grip)) != *base).map(|(grip, _)| grip.clone()).collect();
        if let Some(touch) = &mut self.touch {
            if reshaped {
                touch.bases.clear();
                touch.held.clear();
            }
            touch.held.extend(moved);
        }
    }

    pub(super) fn lift_touch(&mut self) {
        self.hold_touch();
        let Some(touch) = self.touch.take() else {
            return;
        };
        if let Some(seeded) = touch.seeded {
            let (before, after) = *seeded;
            if self.project == after {
                self.project = before;
                return;
            }
        }
        if self.playing {
            return;
        }
        for grip in touch.held {
            if !self.grips.iter().any(|(kept, _)| *kept == grip) {
                self.grips.push((grip, None));
            }
        }
    }

    pub(super) fn settle_grips(&mut self) {
        let project = &self.project;
        self.grips.retain_mut(|(grip, lanes)| {
            if !project.hosts_here(grip.host) {
                return false;
            }
            let now = project.automation(grip.host).lanes_of(&grip.aim);
            match lanes {
                Some(kept) => *kept == now,
                None => {
                    *lanes = Some(now);
                    true
                }
            }
        });
    }

    pub(super) fn follow_grips(&mut self, landed: &Project, origins: &[Option<usize>], rebanded: &[(Host, usize, Rebanded)]) {
        let follow = |grip: &Grip| {
            let at = host_landed(origins, grip.host)?;
            let rows = landings(self.project.rack(grip.host), landed.rack(at));
            armed_landed(landed, rebanded, &rows, at, armed_of(grip)).map(|Armed { aim, lfo }| Grip { host: at, aim, lfo })
        };
        carry(&mut self.grips, &mut self.touch, follow);
    }

    pub(super) fn grips_moved(&mut self, host: Host, to: &impl Fn(usize) -> Option<usize>) {
        carry(&mut self.grips, &mut self.touch, |grip: &Grip| {
            let mut aim = grip.aim.clone();
            (grip.host != host || aim.remap(to)).then(|| Grip { aim, ..grip.clone() })
        });
    }

    pub(super) fn release_grips(&mut self) {
        self.grips.clear();
        self.touch = None;
    }

    pub(super) fn heard_rack(&self, host: Host) -> Vec<Row> {
        let mut rack = self.project.rack(host).clone();
        for (at, entry) in rack.iter_mut().enumerate() {
            if let Some(travel) = entry.mix_aim(at).and_then(|aim| self.strip_travel(host, &aim)) {
                entry.set_mix(travel);
            }
        }
        rack
    }
}
