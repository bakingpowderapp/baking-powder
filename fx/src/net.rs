use crate::Slot;
use crate::bound::{Pace, Peak, Rider};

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
    rider: Rider,
    caps: Vec<f32>,
}

impl Net {
    pub fn new(sample_rate: f64, max_frames: usize) -> Net {
        let margin = frames(MARGIN_SECONDS, sample_rate);
        Net { sample_rate, margin, pace: Pace::at(sample_rate), peak: Peak::new(frames(LONGEST_LATENCY_SECONDS, sample_rate) + margin), rider: Rider::OPEN, caps: Vec::with_capacity(max_frames) }
    }

    pub fn restart(&mut self) {
        self.peak.clear();
        self.rider = Rider::OPEN;
    }

    pub fn guard(&mut self, slot: &Slot, l: &mut [f32], r: &mut [f32], play: impl FnOnce(&mut [f32], &mut [f32])) {
        let reach = slot.latency(self.sample_rate) + 1 + self.margin;
        let Net { pace, peak, rider, caps, .. } = self;
        caps.clear();
        caps.extend(l.iter().zip(r.iter()).map(|(l, r)| pace.ceiling(peak.hear(l.abs().max(r.abs()), reach, pace))));
        play(l, r);
        for ((l, r), cap) in l.iter_mut().zip(r.iter_mut()).zip(caps.iter()) {
            [*l, *r] = rider.held_pair([*l, *r], *cap, pace);
        }
    }
}
