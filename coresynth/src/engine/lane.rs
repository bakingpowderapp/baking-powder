use super::drift::rate_moved;
use super::{Core, OSCS};
use crate::params::{Osc, Params};

fn unison_of(osc: &Osc) -> (usize, f64, f64, bool, f64) {
    (osc.unison, osc.detune, osc.width, osc.alternate, osc.blend)
}

impl Core {
    pub(super) fn snap_lane_moves(&mut self, was: &Params) {
        let now = self.params;
        if *was == now {
            return;
        }
        self.ramps.land(was, &now);
        self.amounts.land((&was.filter, &was.modulation), (&now.filter, &now.modulation));
        self.drift_depth.land(&was.analog, &now.analog);
        let rate = rate_moved(&was.analog, &now.analog);
        let (amp, filter) = ((was.amp.sustain, now.amp.sustain), (was.filter.env.sustain, now.filter.env.sustain));
        for voice in self.voices.iter_mut().filter(|voice| voice.active) {
            if let Some(rate) = rate {
                voice.drift.land_rate(rate);
            }
            if amp.0 != amp.1 {
                voice.env.land_sustain(amp.1);
            }
            if filter.0 != filter.1 {
                voice.filter_env.land_sustain(filter.1);
            }
            for ((env, from), to) in voice.motion.envs.iter_mut().zip(was.motion.envs()).zip(now.motion.envs()) {
                if from.env.sustain != to.env.sustain {
                    env.land_sustain(to.env.sustain);
                }
            }
        }
        if let Some((block, _)) = &mut self.steered {
            block.adopt(&was.motion, &now.motion, self.sample_rate);
        }
        for (phased, (from, to)) in self.phased.iter_mut().zip(was.motion.lfos().iter().zip(now.motion.lfos())) {
            *phased |= from.phase != to.phase;
        }
        let (before, after) = (was.oscs(), now.oscs());
        let glide: [bool; OSCS] = std::array::from_fn(|k| self.heard && unison_of(&before[k]) == unison_of(&after[k]));
        self.respread_each(glide);
    }
}
