use crate::arp::Transport;
use crate::project::BEATS_PER_BAR;

const DOWNBEAT_HZ: f64 = 1000.0;
const BEAT_HZ: f64 = 800.0;
const AMPLITUDE: f32 = 0.35;
const DECAY_SECONDS: f64 = 0.030;
const DECAY_RATIO: f64 = 1000.0;
const FLOOR: f32 = 1e-4;

#[derive(Clone, Copy)]
struct Count {
    transport: Transport,
    beat: i64,
    until: i64,
}

impl Count {
    fn carries_on(&self, transport: Transport, now: i64) -> bool {
        self.until == now && self.transport.beat_at(transport.frame) == transport.beat
    }
}

pub struct Metronome {
    sample_rate: f64,
    decay: f32,
    envelope: f32,
    phase: f64,
    step: f64,
    count: Option<Count>,
}

impl Metronome {
    pub fn new(sample_rate: f64) -> Metronome {
        let decay = (-DECAY_RATIO.ln() / (DECAY_SECONDS * sample_rate)).exp() as f32;
        Metronome { sample_rate, decay, envelope: 0.0, phase: 0.0, step: 0.0, count: None }
    }

    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], now: i64, transport: Option<Transport>) {
        let n = l.len().min(r.len());
        let mut at = 0;
        let counted = self.count.zip(transport).filter(|(count, transport)| count.carries_on(*transport, now)).map(|(count, _)| count.beat);
        self.count = transport.map(|transport| {
            let mut beat = counted.unwrap_or_else(|| transport.first(now, transport.beat_at(now).ceil() as i64, |beat| beat as f64));
            loop {
                let frame = (transport.frame_of(beat as f64).max(now) - now) as usize;
                if frame >= n {
                    break;
                }
                self.ring(&mut l[at..frame], &mut r[at..frame]);
                self.strike(beat.rem_euclid(i64::from(BEATS_PER_BAR)) == 0);
                at = frame;
                beat += 1;
            }
            Count { transport, beat, until: now + n as i64 }
        });
        self.ring(&mut l[at..n], &mut r[at..n]);
    }

    pub fn hush(&mut self) {
        self.envelope = 0.0;
    }

    fn strike(&mut self, downbeat: bool) {
        self.envelope = 1.0;
        self.phase = 0.0;
        self.step = if downbeat { DOWNBEAT_HZ } else { BEAT_HZ } / self.sample_rate;
    }

    fn ring(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            if self.envelope < FLOOR {
                self.envelope = 0.0;
                return;
            }
            let click = (std::f64::consts::TAU * self.phase).sin() as f32 * AMPLITUDE * self.envelope;
            self.phase = (self.phase + self.step).fract();
            self.envelope *= self.decay;
            *a += click;
            *b += click;
        }
    }
}
