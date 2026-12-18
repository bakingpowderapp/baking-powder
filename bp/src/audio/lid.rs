use super::*;
use crate::project::Ceiling;
use std::sync::mpsc::{RecvTimeoutError, Sender, TryRecvError, channel};

const KNOT: usize = 16;
const ATTACK_SECONDS: f64 = 0.003;
const RELEASE_SECONDS: f64 = 0.012;
const ROUNDING_ROOM: f64 = 1e-5;
const KNOTS_BETWEEN_LOOKS: usize = 1 << 12;
const REST: Duration = Duration::from_millis(40);
const SWAP_SECONDS: f64 = 0.005;

#[derive(PartialEq)]
pub(super) struct Lid {
    low: f64,
    grid: f64,
    high: f64,
    gains: Vec<f32>,
}

#[derive(Clone)]
pub(super) struct Swap {
    was: Arc<[Arc<Lid>]>,
    from: i64,
}

impl PartialEq for Swap {
    fn eq(&self, other: &Swap) -> bool {
        same_lids(&self.was, &other.was)
    }
}

#[derive(Clone)]
struct Ask {
    wave: Arc<Wave>,
    gain: f32,
    regions: Vec<Region>,
    fades: Fades,
    ceiling: Ceiling,
}

impl PartialEq for Ask {
    fn eq(&self, other: &Ask) -> bool {
        Arc::ptr_eq(&self.wave, &other.wave) && self.gain == other.gain && self.regions == other.regions && self.fades == other.fades && self.ceiling == other.ceiling
    }
}

#[derive(Clone)]
struct Job {
    ask: Ask,
    done: Arc<AtomicU32>,
}

impl PartialEq for Job {
    fn eq(&self, other: &Job) -> bool {
        self.ask == other.ask
    }
}

enum Found {
    Ready(Option<Arc<Lid>>),
    Working(Arc<AtomicU32>),
}

fn eased(travel: f64) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * travel).cos()
}

impl Lid {
    fn of(ask: &Ask, halted: &mut impl FnMut(f32) -> bool) -> Option<Option<Lid>> {
        let Ask { wave, gain, regions, fades, ceiling } = ask;
        let (rate, channels, gain) = (wave.rate, wave.channels, *gain);
        let end_of_wave = wave.frames().saturating_sub(1);
        let first = (ceiling.from * rate).ceil().max(0.0) as usize;
        let last = ((ceiling.to * rate).ceil().max(0.0) as usize).saturating_sub(1).min(end_of_wave);
        if last <= first {
            return Some(None);
        }
        let (smear, most) = (Span::RAMP * rate, ceiling.gain() * (1.0 - ROUNDING_ROOM));
        let allowed = |frame: usize| {
            let at = frame * channels;
            let loudest = wave.samples[at..at + channels].iter().fold(0.0f32, |loudest, sample| loudest.max(sample.abs()));
            let level = gain * shaped(regions, smear, frame as f64) * fades.gain(frame as f64 / rate) as f32;
            let heard = f64::from(loudest) * f64::from(level);
            if heard > most { most / heard } else { 1.0 }
        };
        let (attack, release) = (ATTACK_SECONDS * rate, RELEASE_SECONDS * rate);
        let (low, high) = (first.saturating_sub(attack.ceil() as usize), (last + release.ceil() as usize).min(end_of_wave));
        let lead = (first - low).div_ceil(KNOT);
        let knots = (high + lead * KNOT - first).div_ceil(KNOT);
        let knot_at = |knot: usize| (first + knot * KNOT).saturating_sub(lead * KNOT).clamp(low, high);
        let pieces = (last - first).div_ceil(KNOT);
        let looks = (2 * pieces) as f32;
        let piece = |piece: usize| (first + piece * KNOT, (first + (piece + 1) * KNOT).min(last));
        let mut floors = Vec::with_capacity(pieces);
        for at in 0..pieces {
            if at % KNOTS_BETWEEN_LOOKS == 0 && halted(at as f32 / looks) {
                return None;
            }
            let (start, end) = piece(at);
            floors.push((start..=end).map(allowed).fold(1.0, f64::min));
        }
        if floors.iter().all(|&floor| floor >= 1.0) {
            return Some(None);
        }
        let mut gains = vec![1.0f64; knots + 1];
        for (at, &floor) in floors.iter().enumerate() {
            if at % KNOTS_BETWEEN_LOOKS == 0 && halted((pieces + at) as f32 / looks) {
                return None;
            }
            if floor >= 1.0 {
                continue;
            }
            let ((start, end), knot) = (piece(at), lead + at);
            let ramped = |away: f64, over: f64| floor + (1.0 - floor) * eased(away / over);
            gains[knot] = gains[knot].min(floor);
            gains[knot + 1] = gains[knot + 1].min(floor);
            for (before, gain) in gains.iter_mut().enumerate().take(knot).rev() {
                let away = (start - knot_at(before)) as f64;
                if away >= attack {
                    break;
                }
                *gain = gain.min(ramped(away, attack));
            }
            for (after, gain) in gains.iter_mut().enumerate().skip(knot + 2) {
                let away = (knot_at(after) - end) as f64;
                if away >= release {
                    break;
                }
                *gain = gain.min(ramped(away, release));
            }
        }
        let grid = first as f64 - (lead * KNOT) as f64;
        Some(Some(Lid { low: low as f64, grid, high: high as f64, gains: gains.into_iter().map(|gain| gain as f32).collect() }))
    }

    fn at(&self, frame: f64) -> f32 {
        if frame < self.low || frame > self.high {
            return 1.0;
        }
        let knot = (((frame - self.grid) / KNOT as f64) as usize).min(self.gains.len() - 2);
        let corner = self.grid + (knot * KNOT) as f64;
        let (from, to) = (corner.max(self.low), (corner + KNOT as f64).min(self.high));
        let (a, b) = (self.gains[knot], self.gains[knot + 1]);
        a + (b - a) * ((frame - from) / (to - from)) as f32
    }
}

fn lidded(lids: &[Arc<Lid>], frame: f64) -> f32 {
    lids.iter().map(|lid| lid.at(frame)).fold(1.0, f32::min)
}

fn swapping(swap: &Swap, now: i64, sample_rate: f64) -> f64 {
    (now - swap.from) as f64 / (SWAP_SECONDS * sample_rate)
}

impl Play {
    pub(super) fn lid(&self, frame: f64, now: i64, sample_rate: f64) -> f32 {
        let lid = lidded(&self.lids, frame);
        let Some(swap) = &self.swap else {
            return lid;
        };
        let through = swapping(swap, now, sample_rate);
        if through >= 1.0 {
            return lid;
        }
        let was = lidded(&swap.was, frame);
        was + (lid - was) * through.max(0.0) as f32
    }
}

impl Play {
    pub(super) fn swapping(&self, now: i64, sample_rate: f64) -> bool {
        self.swap.as_ref().is_some_and(|swap| swapping(swap, now, sample_rate) < 1.0)
    }

    fn shares_lids(&self, other: &Play) -> bool {
        Arc::ptr_eq(&self.wave, &other.wave) && self.lids.len() == other.lids.len() && self.lids.iter().zip(&other.lids).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    pub(super) fn swap_in(&mut self, old: &[Play], now: i64, sample_rate: f64) {
        if let Some(swap) = &mut self.swap {
            swap.from = now;
            return;
        }
        self.swap = old.iter().find(|old| old.swapping(now, sample_rate) && old.shares_lids(self)).and_then(|old| old.swap.clone());
    }

    pub(super) fn carry(&mut self, old: &Play, now: i64) {
        self.came = old.came;
        match &mut self.swap {
            Some(swap) => swap.from = now,
            None => self.swap = old.swap.clone(),
        }
    }
}

pub(super) fn same_lids(mine: &[Arc<Lid>], theirs: &[Arc<Lid>]) -> bool {
    mine.len() == theirs.len() && mine.iter().zip(theirs).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
}

struct Known {
    ask: Ask,
    lid: Option<Arc<Lid>>,
    used: bool,
}

#[derive(Clone, Default)]
pub(super) struct Learned(Vec<(Ask, Option<Arc<Lid>>)>);

struct Held {
    place: (usize, usize),
    wave: Arc<Wave>,
    lids: Vec<Arc<Lid>>,
    working: Vec<(Ceiling, Arc<AtomicU32>)>,
    used: bool,
}

struct Worker {
    asks: Sender<Vec<Job>>,
    landed: Receiver<(Ask, Option<Lid>)>,
}

#[derive(Default)]
pub(super) struct Lids {
    known: Vec<Known>,
    held: Vec<Held>,
    wanted: Vec<Job>,
    asked: Vec<Job>,
    worker: Option<Worker>,
}

impl Lids {
    pub(super) fn spawn() -> Lids {
        let (asks, queue) = channel();
        let (sender, landed) = channel();
        let _ = std::thread::Builder::new().name(String::from("bp-lids")).spawn(move || serve(&queue, &sender));
        Lids { worker: Some(Worker { asks, landed }), ..Lids::default() }
    }

    pub(super) fn of(&mut self, place: (usize, usize), wave: &Arc<Wave>, gain: f32, regions: &[Region], fades: Fades, ceilings: &[Ceiling]) -> (Vec<Arc<Lid>>, Option<Swap>) {
        let held = self.held.iter().position(|held| held.place == place && Arc::ptr_eq(&held.wave, wave));
        let mut working = Vec::new();
        let mut lids = Vec::with_capacity(ceilings.len());
        for &ceiling in ceilings {
            match self.one(Ask { wave: Arc::clone(wave), gain, regions: regions.to_vec(), fades, ceiling }, held.is_some()) {
                Found::Ready(lid) => lids.extend(lid),
                Found::Working(done) => working.push((ceiling, done)),
            }
        }
        let Some(at) = held else {
            self.held.push(Held { place, wave: Arc::clone(wave), lids: lids.clone(), working, used: true });
            return (lids, None);
        };
        let live = self.worker.is_some();
        let held = &mut self.held[at];
        held.used = true;
        held.working = working;
        if !held.working.is_empty() {
            return (held.lids.clone(), None);
        }
        let was = std::mem::replace(&mut held.lids, lids.clone());
        let swap = (live && !same_lids(&was, &lids)).then(|| Swap { was: was.into(), from: 0 });
        (lids, swap)
    }

    fn one(&mut self, ask: Ask, may_wait: bool) -> Found {
        if let Some(known) = self.known.iter_mut().find(|known| known.ask == ask) {
            known.used = true;
            return Found::Ready(known.lid.clone());
        }
        if may_wait && self.worker.is_some() {
            if let Some(job) = self.wanted.iter().find(|job| job.ask == ask) {
                return Found::Working(Arc::clone(&job.done));
            }
            let done = self.asked.iter().find(|job| job.ask == ask).map_or_else(|| Arc::new(AtomicU32::new(0.0f32.to_bits())), |job| Arc::clone(&job.done));
            self.wanted.push(Job { ask, done: Arc::clone(&done) });
            return Found::Working(done);
        }
        let lid = Lid::of(&ask, &mut |_| false).flatten().map(Arc::new);
        self.known.push(Known { ask, lid: lid.clone(), used: true });
        Found::Ready(lid)
    }

    pub(super) fn learned(&self) -> Learned {
        Learned(self.known.iter().map(|known| (known.ask.clone(), known.lid.clone())).collect())
    }

    pub(super) fn learn(&mut self, learned: &Learned) {
        for (ask, lid) in &learned.0 {
            if !self.known.iter().any(|known| known.ask == *ask) {
                self.known.push(Known { ask: ask.clone(), lid: lid.clone(), used: false });
            }
        }
    }

    pub(super) fn done(&self, place: (usize, usize), ceiling: Ceiling) -> Option<f32> {
        let held = self.held.iter().find(|held| held.place == place)?;
        held.working.iter().find(|(laid, _)| *laid == ceiling).map(|(_, done)| f32::from_bits(done.load(Ordering::Relaxed)))
    }

    pub(super) fn working(&self) -> bool {
        self.held.iter().any(|held| !held.working.is_empty())
    }

    pub(super) fn forget_held(&mut self) {
        self.held.clear();
    }

    pub(super) fn sweep(&mut self) {
        self.known.retain(|known| known.used);
        self.held.retain(|held| held.used);
        for known in &mut self.known {
            known.used = false;
        }
        for held in &mut self.held {
            held.used = false;
        }
        let wanted = std::mem::take(&mut self.wanted);
        if let Some(worker) = &self.worker
            && wanted != self.asked
        {
            let _ = worker.asks.send(wanted.clone());
            self.asked = wanted;
        }
    }

    pub(super) fn landed(&mut self) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        let mut landed = false;
        while let Ok((ask, lid)) = worker.landed.try_recv() {
            if self.asked.iter().any(|job| job.ask == ask) && !self.known.iter().any(|known| known.ask == ask) {
                self.known.push(Known { ask, lid: lid.map(Arc::new), used: false });
                landed = true;
            }
        }
        landed
    }
}

fn rested(queue: &Receiver<Vec<Job>>, mut jobs: Vec<Job>) -> Option<Vec<Job>> {
    loop {
        match queue.recv_timeout(REST) {
            Ok(newer) => jobs = newer,
            Err(RecvTimeoutError::Timeout) => return Some(jobs),
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn serve(queue: &Receiver<Vec<Job>>, landed: &Sender<(Ask, Option<Lid>)>) {
    let mut sent: Vec<Ask> = Vec::new();
    let mut next = queue.recv().ok();
    while let Some(waiting) = next.take() {
        let Some(jobs) = rested(queue, waiting) else {
            return;
        };
        sent.retain(|ask| jobs.iter().any(|job| job.ask == *ask));
        let mut newer: Option<Vec<Job>> = None;
        for job in &jobs {
            if sent.contains(&job.ask) {
                continue;
            }
            let mut gone = false;
            let figured = Lid::of(&job.ask, &mut |done| {
                job.done.store(done.to_bits(), Ordering::Relaxed);
                loop {
                    match queue.try_recv() {
                        Ok(jobs) => newer = Some(jobs),
                        Err(TryRecvError::Empty) => return newer.as_ref().is_some_and(|newer| !newer.contains(job)),
                        Err(TryRecvError::Disconnected) => {
                            gone = true;
                            return true;
                        }
                    }
                }
            });
            if gone {
                return;
            }
            if let Some(lid) = figured {
                job.done.store(1.0f32.to_bits(), Ordering::Relaxed);
                if landed.send((job.ask.clone(), lid)).is_err() {
                    return;
                }
                sent.push(job.ask.clone());
            }
            if newer.is_some() {
                break;
            }
        }
        next = newer.or_else(|| queue.recv().ok());
    }
}
