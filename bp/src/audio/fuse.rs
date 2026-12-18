use super::*;
use sdk::dsp::sanitize;

pub const TRIP_DB: f32 = 12.0;
pub(super) const TRIP_LEVEL: f32 = 3.981_071_7;
const FADE_SECONDS: f64 = 1.0;
const MASTER_SEAT: u32 = (TRACKS + SEND_COUNT) as u32;
const SEAT_AT: u32 = 32;
const TRIPS_AT: u32 = 40;
const TRIPS: u64 = (1 << (u64::BITS - TRIPS_AT)) - 1;
const _: () = assert!(MASTER_SEAT < 1 << (TRIPS_AT - SEAT_AT));

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cause {
    Level(f32),
    Broken,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Trip {
    pub host: Host,
    pub cause: Cause,
    pub beat: Option<f64>,
}

#[derive(Clone, Copy)]
pub(super) struct Blown {
    word: u64,
    faded: usize,
}

impl Blown {
    pub(super) const BEGUN: Blown = Blown { word: 0, faded: 0 };

    pub(super) fn named(self, word: u64) -> Blown {
        Blown { word, ..self }
    }

    pub(super) fn hold(&mut self, over: usize) -> f32 {
        let left = 1.0 - self.faded as f32 / over.max(1) as f32;
        self.faded = (self.faded + 1).min(over);
        if left > 0.0 { left * left } else { 0.0 }
    }

    pub(super) fn spent(self, over: usize) -> Option<u64> {
        (self.faded >= over).then_some(self.word)
    }
}

pub(super) fn fade_frames(sample_rate: f64) -> usize {
    (FADE_SECONDS * sample_rate).round() as usize
}

pub(super) struct Fuse {
    caught: AtomicU32,
    blown: AtomicU64,
    beat: AtomicU64,
    spent: AtomicU64,
}

fn seat(host: Host) -> u32 {
    match host {
        Host::Track(track) => track.min(TRACKS - 1) as u32,
        Host::Send(send) => (TRACKS + send.min(SEND_COUNT - 1)) as u32,
        Host::Master => MASTER_SEAT,
    }
}

fn seated(seat: u32) -> Host {
    match seat as usize {
        track if track < TRACKS => Host::Track(track),
        send if send < TRACKS + SEND_COUNT => Host::Send(send - TRACKS),
        _ => Host::Master,
    }
}

fn whole(samples: &[f32]) -> bool {
    samples.iter().fold(true, |whole, sample| whole & sample.is_finite())
}

pub(super) fn scrub(l: &mut [f32], r: &mut [f32]) -> bool {
    if whole(l) & whole(r) {
        return false;
    }
    sanitize(l, r);
    true
}

impl Fuse {
    pub(super) fn new() -> Fuse {
        Fuse { caught: AtomicU32::new(0), blown: AtomicU64::new(0), beat: unpublished(), spent: AtomicU64::new(0) }
    }

    pub(super) fn catch(&self, host: Host) {
        let _ = self.caught.compare_exchange(0, seat(host) + 1, Ordering::Relaxed, Ordering::Relaxed);
    }

    pub(super) fn caught(&self) -> Option<Host> {
        self.caught.swap(0, Ordering::Relaxed).checked_sub(1).map(seated)
    }

    pub(super) fn blow(&self, trip: Trip) -> u64 {
        let trips = (((self.blown.load(Ordering::Relaxed) >> TRIPS_AT) + 1) & TRIPS).max(1);
        let level = match trip.cause {
            Cause::Level(level) if level.is_finite() => level,
            Cause::Level(_) | Cause::Broken => f32::INFINITY,
        };
        let word = trips << TRIPS_AT | u64::from(seat(trip.host)) << SEAT_AT | u64::from(level.to_bits());
        publish(&self.beat, trip.beat.unwrap_or(f64::NAN));
        self.blown.store(word, Ordering::Release);
        word
    }

    pub(super) fn spend(&self, word: u64) {
        self.spent.store(word, Ordering::Release);
    }

    pub(super) fn blown(&self) -> u64 {
        self.blown.load(Ordering::Acquire)
    }

    pub(super) fn spent(&self) -> u64 {
        self.spent.load(Ordering::Acquire)
    }

    pub(super) fn trip(&self, word: u64) -> Trip {
        let level = f32::from_bits(word as u32);
        Trip { host: seated((word >> SEAT_AT) as u32 & ((1 << (TRIPS_AT - SEAT_AT)) - 1)), cause: if level.is_finite() { Cause::Level(level) } else { Cause::Broken }, beat: published(&self.beat) }
    }
}
