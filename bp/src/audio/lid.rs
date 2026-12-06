use super::*;
use crate::project::Ceiling;
use std::sync::mpsc::{RecvTimeoutError, Sender, TryRecvError, channel};

const KNOT: usize = 16;
const ATTACK_SECONDS: f64 = 0.003;
const RELEASE_SECONDS: f64 = 0.012;
const ROUNDING_ROOM: f64 = 1e-5;
const FULL_SCALE: f64 = 32_768.0;
const KNOTS_BETWEEN_LOOKS: usize = 1 << 12;
const REST: Duration = Duration::from_millis(40);

#[derive(PartialEq)]
pub(super) struct Lid {
    low: f64,
    grid: f64,
    high: f64,
    gains: Vec<f32>,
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

fn eased(travel: f64) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * travel).cos()
}

impl Lid {
    fn of(ask: &Ask, halted: &mut impl FnMut() -> bool) -> Option<Option<Lid>> {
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
            let loudest = wave.pcm[at..at + channels].iter().map(|sample| sample.unsigned_abs()).max().unwrap_or(0);
            let level = gain * shaped(regions, smear, frame as f64) * fades.gain(frame as f64 / rate) as f32;
            let heard = f64::from(loudest) / FULL_SCALE * f64::from(level);
            if heard > most { most / heard } else { 1.0 }
        };
        let (attack, release) = (ATTACK_SECONDS * rate, RELEASE_SECONDS * rate);
        let (low, high) = (first.saturating_sub(attack.ceil() as usize), (last + release.ceil() as usize).min(end_of_wave));
        let lead = (first - low).div_ceil(KNOT);
        let knots = (high + lead * KNOT - first).div_ceil(KNOT);
        let knot_at = |knot: usize| (first + knot * KNOT).saturating_sub(lead * KNOT).clamp(low, high);
        let pieces = (last - first).div_ceil(KNOT);
        let piece = |piece: usize| (first + piece * KNOT, (first + (piece + 1) * KNOT).min(last));
        let mut floors = Vec::with_capacity(pieces);
        for at in 0..pieces {
            if at % KNOTS_BETWEEN_LOOKS == 0 && halted() {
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
            if at % KNOTS_BETWEEN_LOOKS == 0 && halted() {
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

pub(super) fn lidded(lids: &[Arc<Lid>], frame: f64) -> f32 {
    lids.iter().map(|lid| lid.at(frame)).fold(1.0, f32::min)
}

pub(super) fn same_lids(mine: &[Arc<Lid>], theirs: &[Arc<Lid>]) -> bool {
    mine.len() == theirs.len() && mine.iter().zip(theirs).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
}

struct Known {
    ask: Ask,
    lid: Option<Arc<Lid>>,
    used: bool,
}

struct Held {
    place: (usize, usize),
    wave: Arc<Wave>,
    lids: Vec<Arc<Lid>>,
    used: bool,
}

struct Worker {
    asks: Sender<Vec<Ask>>,
    landed: Receiver<(Ask, Option<Lid>)>,
}

#[derive(Default)]
pub(super) struct Lids {
    known: Vec<Known>,
    held: Vec<Held>,
    wanted: Vec<Ask>,
    asked: Vec<Ask>,
    worker: Option<Worker>,
}

impl Lids {
    pub(super) fn spawn() -> Lids {
        let (asks, queue) = channel();
        let (sender, landed) = channel();
        let _ = std::thread::Builder::new().name(String::from("bp-lids")).spawn(move || serve(&queue, &sender));
        Lids { worker: Some(Worker { asks, landed }), ..Lids::default() }
    }

    pub(super) fn of(&mut self, place: (usize, usize), wave: &Arc<Wave>, gain: f32, regions: &[Region], fades: Fades, ceilings: &[Ceiling]) -> Vec<Arc<Lid>> {
        let mut ready = true;
        let mut lids = Vec::with_capacity(ceilings.len());
        for &ceiling in ceilings {
            match self.one(Ask { wave: Arc::clone(wave), gain, regions: regions.to_vec(), fades, ceiling }) {
                Some(lid) => lids.extend(lid),
                None => ready = false,
            }
        }
        let held = self.held.iter_mut().find(|held| held.place == place && Arc::ptr_eq(&held.wave, wave));
        match (ready, held) {
            (true, Some(held)) => {
                held.used = true;
                held.lids.clone_from(&lids);
                lids
            }
            (true, None) => {
                self.held.push(Held { place, wave: Arc::clone(wave), lids: lids.clone(), used: true });
                lids
            }
            (false, Some(held)) => {
                held.used = true;
                held.lids.clone()
            }
            (false, None) => lids,
        }
    }

    fn one(&mut self, ask: Ask) -> Option<Option<Arc<Lid>>> {
        if let Some(known) = self.known.iter_mut().find(|known| known.ask == ask) {
            known.used = true;
            return Some(known.lid.clone());
        }
        if self.worker.is_some() {
            if !self.wanted.contains(&ask) {
                self.wanted.push(ask);
            }
            return None;
        }
        let lid = Lid::of(&ask, &mut || false).flatten().map(Arc::new);
        self.known.push(Known { ask, lid: lid.clone(), used: true });
        Some(lid)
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
            if self.asked.contains(&ask) && !self.known.iter().any(|known| known.ask == ask) {
                self.known.push(Known { ask, lid: lid.map(Arc::new), used: false });
                landed = true;
            }
        }
        landed
    }
}

fn rested(queue: &Receiver<Vec<Ask>>, mut asks: Vec<Ask>) -> Option<Vec<Ask>> {
    loop {
        match queue.recv_timeout(REST) {
            Ok(newer) => asks = newer,
            Err(RecvTimeoutError::Timeout) => return Some(asks),
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn serve(queue: &Receiver<Vec<Ask>>, landed: &Sender<(Ask, Option<Lid>)>) {
    let mut sent: Vec<Ask> = Vec::new();
    let mut next = queue.recv().ok();
    while let Some(waiting) = next.take() {
        let Some(asks) = rested(queue, waiting) else {
            return;
        };
        sent.retain(|ask| asks.contains(ask));
        let mut newer: Option<Vec<Ask>> = None;
        for ask in &asks {
            if sent.contains(ask) {
                continue;
            }
            let mut gone = false;
            let figured = Lid::of(ask, &mut || {
                loop {
                    match queue.try_recv() {
                        Ok(asks) => newer = Some(asks),
                        Err(TryRecvError::Empty) => return newer.as_ref().is_some_and(|newer| !newer.contains(ask)),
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
                if landed.send((ask.clone(), lid)).is_err() {
                    return;
                }
                sent.push(ask.clone());
            }
            if newer.is_some() {
                break;
            }
        }
        next = newer.or_else(|| queue.recv().ok());
    }
}
