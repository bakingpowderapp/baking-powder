use sdk::dsp::finite;
use crate::bound::{Pace, Peak, Rider};
use crate::{Effect, Slot};

const MARGIN_SECONDS: f64 = 0.020;
const LONGEST_LATENCY_SECONDS: f64 = 0.25;

fn frames(seconds: f64, sample_rate: f64) -> usize {
    (seconds * sample_rate).ceil() as usize
}

pub struct Net {
    sample_rate: f64,
    margin: usize,
    pace: Pace,
    peak: Peak,
    level: f32,
    rider: Rider,
    caps: Vec<f32>,
}

impl Net {
    pub fn new(sample_rate: f64, max_frames: usize, unit: &Effect) -> Net {
        let margin = frames(MARGIN_SECONDS, sample_rate);
        let longest = frames(LONGEST_LATENCY_SECONDS, sample_rate) + unit.farthest() + margin;
        Net { sample_rate, margin, pace: Pace::at(sample_rate), peak: Peak::new(longest), level: 0.0, rider: Rider::OPEN, caps: Vec::with_capacity(max_frames) }
    }

    pub fn restart(&mut self) {
        self.peak.clear();
        self.level = 0.0;
        self.rider = Rider::OPEN;
    }

    pub fn guard(&mut self, slot: &Slot, unit: &mut Effect, l: &mut [f32], r: &mut [f32], play: impl FnOnce(&mut Effect, &mut [f32], &mut [f32])) {
        let reach = unit.reach();
        let window = slot.latency(self.sample_rate) + 1 + self.margin + reach.unwrap_or(0);
        let Net { pace, peak, level, rider, caps, .. } = self;
        caps.clear();
        caps.extend(l.iter().zip(r.iter()).map(|(l, r)| {
            let heard = peak.hear(finite(*l).abs().max(finite(*r).abs()), window, pace);
            *level = heard.max(if reach.is_some() { pace.fallen(*level) } else { *level });
            pace.ceiling(*level)
        }));
        play(unit, l, r);
        for ((l, r), cap) in l.iter_mut().zip(r.iter_mut()).zip(caps.iter()) {
            [*l, *r] = rider.held_pair([finite(*l), finite(*r)], *cap, pace);
        }
    }
}
