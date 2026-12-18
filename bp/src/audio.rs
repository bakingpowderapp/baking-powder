use crate::arp::{Articulation, Join, MidiRow, Runner, Sink, Transport};
use coresynth::Core;
use sdk::dsp::ears::{Ear, Heard, Interpolator};
use sdk::dsp::{Fade, finite};
use crate::project::warp::{self, Beats, Warped};
use fx::{Beat, Clock, Effect, params::FREAK_BANDS};
use crate::flatten::Sent;
use crate::metronome::Metronome;
use crate::project::{Aim, Automation, BUSES, Clip, Curve, DEFAULT_BPM, Fades, File, Grip, Host, LaneLfo, Layer, Node, Project, RACK_ROWS, RackTiming, Row, RowId, SEND_COUNT, SongNote, Span, TRACKS, Timing, Track, TrackTiming, beats, cap, copies, moved_index, lingering, places, places_with, placing, played, position_to_gain, key_of, source_of};
use sdk::spectrum::{Analyzer, SCOPES, Scope, Spectrum, Tap, Target};
use crate::wav::{self, Wav, Wave};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

mod control;
pub mod duck;
mod engine;
mod fuse;
mod lid;
pub mod vision;
mod render;

use engine::*;
use fuse::{Blown, Fuse, TRIP_LEVEL, fade_frames, scrub};
pub use fuse::{Cause, TRIP_DB, Trip};
use lid::{Lid, Lids, Swap, same_lids};
use render::*;
pub use control::{Audio, Light};
pub use engine::{Demote, Workers};
pub use render::Renderer;
use vision::{Capture, Progress, Recipe, Rendered, Vision};
pub use vision::Seer;

const RECLAIM: usize = 8192;
const STRIP_PARTS: usize = 13;
const CELL_PARTS: usize = RACK_ROWS + STRIP_PARTS + LEAVERS + CARRIED;
const RETIRED_BY_ONE: usize = TRACKS * CELL_PARTS + (SEND_COUNT + 1) * (RACK_ROWS + LEAVERS) + 1;
const STRAYS: usize = 3;
const BUDGET: usize = 2 * RECLAIM - STRAYS;
const PENDING: usize = 1024;
const BATCH: usize = PENDING - 2;
const _: () = assert!(RETIRED_BY_ONE <= BUDGET);
pub(crate) const EXPORT_SAMPLE_RATE: f64 = wav::SAMPLE_RATE as f64;
const EXPORT_BLOCK: usize = 4096;
const EXPORT_TAIL_SECONDS: f64 = 2.0;
const EXPORT_LONGEST_TAIL_SECONDS: f64 = 60.0;
pub(crate) const EXPORT_SWELL_TAIL_SECONDS: f64 = 30.0;
const EXPORT_SILENCE: f32 = 1e-3;
const EXPORT_SPARED_CORES: usize = 2;
const PRINT_TAIL_SECONDS: f64 = 600.0;
const BEAT_EPSILON: f64 = 1e-6;
const FADE: f32 = 64.0;
const SPLICE: usize = FADE as usize;
const LONG_AGO: i64 = i64::MIN;
const NEVER: i64 = i64::MAX;
const EVERY_CLASS: u16 = 0x0fff;
type Song = Vec<Vec<SongNote>>;

fn edge(k: usize) -> f32 {
    if k >= SPLICE { 0.0 } else { 0.5 + 0.5 * (std::f32::consts::PI * k as f32 / SPLICE as f32).cos() }
}

pub struct Rehearsal {
    pub tracks: Vec<usize>,
    pub notes: Vec<SongNote>,
    pub beats: f64,
}
type Curves = Vec<Vec<Curve>>;
type Lfos = Vec<Vec<LaneLfo>>;
type Lagged = Vec<Vec<Lag>>;
const RETURNS: usize = SEND_COUNT + 1;

fn return_host(index: usize) -> Host {
    if index < SEND_COUNT { Host::Send(index) } else { Host::Master }
}
struct Gauges {
    rows: [AtomicU64; RACK_ROWS],
    held: [AtomicU32; RACK_ROWS],
    strips: [AtomicU64; RACK_ROWS],
    leaving: AtomicU64,
}

const BATCHES: u64 = u64::MAX >> RACK_ROWS;
const QUIET: f32 = 1e-6;

const BAND_METER_DB: f32 = -fx::STRIP_FLOOR_DB;
const LEVEL_BITS: u32 = 8;
const REDUCTION_BITS: u32 = 7;
const STRIP_BITS: u32 = LEVEL_BITS + REDUCTION_BITS;
const COUNT_AT: u32 = STRIP_BITS * FREAK_BANDS as u32;

pub(crate) struct Meter {
    left: AtomicU32,
    right: AtomicU32,
}

impl Meter {
    fn new() -> Meter {
        Meter { left: AtomicU32::new(0), right: AtomicU32::new(0) }
    }

    fn raise(&self, left: f32, right: f32) {
        self.left.fetch_max(left.to_bits(), Ordering::Relaxed);
        self.right.fetch_max(right.to_bits(), Ordering::Relaxed);
    }

    fn take(&self) -> (f32, f32) {
        (f32::from_bits(self.left.swap(0, Ordering::Relaxed)), f32::from_bits(self.right.swap(0, Ordering::Relaxed)))
    }
}

fn gauges() -> Gauges {
    Gauges { rows: std::array::from_fn(|_| AtomicU64::new(0)), held: std::array::from_fn(|_| AtomicU32::new(0)), strips: std::array::from_fn(|_| AtomicU64::new(0)), leaving: AtomicU64::new(0) }
}

impl Gauges {
    fn restart(&self, slot: usize, master: usize) {
        self.rows[slot].store(self.rows[master].load(Ordering::Relaxed), Ordering::Relaxed);
    }

    fn hold(&self, slot: usize, level: f32) {
        if level > 0.0 {
            self.held[slot].fetch_max(level.to_bits(), Ordering::Relaxed);
        }
    }

    fn take(&self, slot: usize) -> f32 {
        f32::from_bits(self.held[slot].swap(0, Ordering::Relaxed))
    }

    fn raise_strips(&self, slot: usize, bits: u64) {
        let _ = self.strips[slot].fetch_update(Ordering::Relaxed, Ordering::Relaxed, |held| Some(louder(held, bits)));
    }

    fn linger(&self, sounding: u64, batches: u64) {
        self.leaving.store(((batches & BATCHES) << RACK_ROWS) | sounding, Ordering::Relaxed);
    }

    fn lingering(&self, batches: u64) -> Option<u64> {
        let word = self.leaving.load(Ordering::Relaxed);
        (word >> RACK_ROWS == batches & BATCHES).then_some(word & !(BATCHES << RACK_ROWS))
    }
}

fn unpack_gauge(bits: u64) -> (f32, f32) {
    (f32::from_bits((bits >> 32) as u32), f32::from_bits(bits as u32))
}

type Strips = [[f32; 2]; FREAK_BANDS];

#[derive(Clone, Copy, PartialEq, Debug)]
struct Banding {
    count: usize,
    strips: Strips,
}

impl Banding {
    const QUIET: Banding = Banding { count: 0, strips: fx::QUIET_STRIPS };

    fn rebanded(self, moved: &fx::Rebanded, count: usize) -> Banding {
        let mut strips = fx::QUIET_STRIPS;
        for (from, to) in moved.bands.into_iter().enumerate() {
            if let Some(strip) = to.and_then(|to| strips.get_mut(to)) {
                *strip = self.strips[from];
            }
        }
        Banding { count, strips }
    }
}

const NO_STRIPS: [Banding; RACK_ROWS] = [Banding::QUIET; RACK_ROWS];

fn steps(bits: u32) -> u64 {
    (1 << bits) - 1
}

fn meter_steps(db: f32, bits: u32) -> u64 {
    (db.clamp(0.0, BAND_METER_DB) / BAND_METER_DB * steps(bits) as f32).round() as u64
}

fn meter_db(word: u64, bits: u32) -> f32 {
    (word & steps(bits)) as f32 / steps(bits) as f32 * BAND_METER_DB
}

fn pack_strips(strips: Strips, count: usize) -> u64 {
    strips.iter().enumerate().fold((count as u64) << COUNT_AT, |bits, (band, [reduction, level])| {
        let at = STRIP_BITS * band as u32;
        bits | meter_steps(level + BAND_METER_DB, LEVEL_BITS) << at | meter_steps(*reduction, REDUCTION_BITS) << (at + LEVEL_BITS)
    })
}

fn unpack_strips(bits: u64) -> (usize, Strips) {
    let strips = std::array::from_fn(|band| {
        let word = bits >> (STRIP_BITS * band as u32);
        [meter_db(word >> LEVEL_BITS, REDUCTION_BITS), meter_db(word, LEVEL_BITS) - BAND_METER_DB]
    });
    ((bits >> COUNT_AT) as usize, strips)
}

fn louder(held: u64, bits: u64) -> u64 {
    if held >> COUNT_AT != bits >> COUNT_AT {
        return bits;
    }
    let most = |at: u32, width: u32| (held >> at & steps(width)).max(bits >> at & steps(width)) << at;
    (0..FREAK_BANDS as u32).map(|band| STRIP_BITS * band).fold(bits >> COUNT_AT << COUNT_AT, |all, at| all | most(at, LEVEL_BITS) | most(at + LEVEL_BITS, REDUCTION_BITS))
}

fn split_gauges(read: [(f32, f32); RACK_ROWS]) -> ([f32; RACK_ROWS], [f32; RACK_ROWS]) {
    (read.map(|(level, _)| level), read.map(|(_, signal)| signal))
}

struct Meters {
    tracks: Vec<Meter>,
    track_ears: Vec<Mutex<Option<Ear>>>,
    sends: [Meter; SEND_COUNT],
    send_ears: [Mutex<Option<Ear>>; SEND_COUNT],
    master: Meter,
    between: Meter,
    track_gauges: Vec<Gauges>,
    send_gauges: [Gauges; SEND_COUNT],
    master_gauges: Gauges,
    taps: [Tap; SCOPES],
    dropouts: AtomicU32,
    load: AtomicU32,
    lane: [AtomicU64; 2],
    sequenced: Vec<[[AtomicU64; 2]; RACK_ROWS]>,
    preview_progress: AtomicU64,
    rehearsal_beat: AtomicU64,
    ended: AtomicU32,
    ends: AtomicU32,
    fuse: Fuse,
}

const UNENDED: u32 = u32::MAX;

fn unpublished() -> AtomicU64 {
    AtomicU64::new(f64::NAN.to_bits())
}

fn publish(cell: &AtomicU64, value: f64) {
    cell.store(value.to_bits(), Ordering::Relaxed);
}

fn published(cell: &AtomicU64) -> Option<f64> {
    let value = f64::from_bits(cell.load(Ordering::Relaxed));
    value.is_finite().then_some(value)
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Lane {
    pub beats: f64,
    pub seconds: f64,
}

impl Lane {
    const UNCLOCKED: Lane = Lane { beats: f64::NAN, seconds: f64::NAN };

    fn cells(self) -> [AtomicU64; 2] {
        [AtomicU64::new(self.beats.to_bits()), AtomicU64::new(self.seconds.to_bits())]
    }

    fn store(self, cells: &[AtomicU64; 2]) {
        cells[0].store(self.beats.to_bits(), Ordering::Relaxed);
        cells[1].store(self.seconds.to_bits(), Ordering::Relaxed);
    }

    fn load(cells: &[AtomicU64; 2]) -> Lane {
        Lane { beats: f64::from_bits(cells[0].load(Ordering::Relaxed)), seconds: f64::from_bits(cells[1].load(Ordering::Relaxed)) }
    }

    fn clocked(self) -> Option<Lane> {
        (self.beats.is_finite() && self.seconds.is_finite()).then_some(self)
    }
}

impl Meters {
    fn gauges(&self, host: Host) -> &Gauges {
        match host {
            Host::Track(track) => &self.track_gauges[track.min(TRACKS - 1)],
            Host::Send(send) => &self.send_gauges[send.min(SEND_COUNT - 1)],
            Host::Master => &self.master_gauges,
        }
    }

    fn read(&self, host: Host, rack: &[Row]) -> [(f32, f32); RACK_ROWS] {
        let gauges = self.gauges(host);
        std::array::from_fn(|slot| {
            let (level, signal) = unpack_gauge(gauges.rows[slot].load(Ordering::Relaxed));
            let held = matches!(rack.get(slot), Some(Row::Effect(effect)) if effect.kind().meters_reduction());
            (if held { gauges.take(slot) } else { level }, signal)
        })
    }

    fn take_strips(&self, host: Host) -> [(usize, Strips); RACK_ROWS] {
        let gauges = self.gauges(host);
        std::array::from_fn(|slot| unpack_strips(gauges.strips[slot].swap(0, Ordering::Relaxed)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CoreSolo {
    pub row: usize,
    pub effects: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Alone {
    rows: (usize, usize),
    effects: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Lag {
    held: Option<f64>,
    from: Option<(usize, usize)>,
}

#[derive(Clone, Copy)]
pub(crate) struct Origins([Option<u8>; TRACKS]);

impl Origins {
    fn of(kept: &[Option<usize>]) -> Origins {
        Origins(std::array::from_fn(|index| kept.get(index).copied().flatten().and_then(|from| u8::try_from(from).ok())))
    }

    fn get(&self, index: usize) -> Option<usize> {
        self.0.get(index).copied().flatten().map(usize::from)
    }
}

impl Alone {
    fn of(solo: CoreSolo, places: &[usize]) -> Alone {
        let rows = copies(places, solo.row);
        Alone { rows: (rows.start, rows.end), effects: solo.effects }
    }

    fn holds(self, row: usize) -> bool {
        (self.rows.0..self.rows.1).contains(&row)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Warm {
    Cold(usize),
    Waking,
}

impl Warm {
    const SETTLED: Warm = Warm::Cold(0);

    fn of(latency: usize) -> Warm {
        if latency > 0 { Warm::Cold(latency + SPLICE) } else { Warm::SETTLED }
    }

    fn woken(slot: &fx::Slot, sample_rate: f64) -> Warm {
        match slot.params {
            fx::Params::Parallel(_) if !slot.bypass => Warm::Waking,
            _ => Warm::of(slot.latency(sample_rate)),
        }
    }

    fn reached(&mut self, latency: usize) {
        if let Warm::Waking = self {
            *self = Warm::of(latency);
        }
    }

    fn apply(&mut self, l: &mut [f32], r: &mut [f32]) {
        let Warm::Cold(cold) = *self else {
            return;
        };
        if cold == 0 {
            return;
        }
        let n = l.len().min(r.len());
        for (i, (l, r)) in l.iter_mut().zip(r.iter_mut()).take(cold).enumerate() {
            let left = cold - i;
            let gain = if left > SPLICE { 0.0 } else { 1.0 - edge(SPLICE - left) };
            *l *= gain;
            *r *= gain;
        }
        *self = Warm::Cold(cold.saturating_sub(n));
    }
}

pub(crate) fn lane_of(layer: &Layer, place: usize) -> u64 {
    if layer.seed == 0 { place as u64 } else { layer.seed }
}

pub(crate) enum Insert {
    Midi { row: MidiRow, runner: Box<Runner>, stream: Box<Stream> },
    Core { layer: Box<Layer>, core: Box<Core>, stream: Box<Stream>, l: Vec<f32>, r: Vec<f32>, pass: u64, level: Glide, heard: Option<Fade>, held: bool, lane: Delay },
    Effect { slot: fx::Slot, unit: Effect, vision: Option<Box<Vision>>, capture: Option<Capture>, warm: Warm, engage: Engage, twin: Option<Box<Twin>> },
    Bus { levels: [f32; BUSES], glides: [Glide; BUSES], master: usize, l: Vec<f32>, r: Vec<f32>, sums: [Delay; 2] },
}

pub(crate) struct Twin {
    unit: Effect,
    warm: Warm,
    engage: Engage,
    level: f32,
    vision: Option<Box<Vision>>,
}

impl Twin {
    fn new(slot: &fx::Slot, sample_rate: f64, max_frames: usize) -> Twin {
        Twin { unit: Effect::new(slot.kind(), sample_rate, max_frames), warm: Warm::SETTLED, engage: Engage::new(slot.kind(), !slot.bypass, sample_rate, max_frames), level: 0.0, vision: None }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Region {
    from: f64,
    to: f64,
    gain: f32,
}

pub struct Cue {
    pub wave: Arc<Wave>,
    pub warp: Option<Warped>,
    pub once: bool,
}

#[derive(Clone)]
pub(crate) struct Play {
    start: f64,
    end: f64,
    anchor: f64,
    ratio: f64,
    stop: f64,
    gain: f32,
    wave: Arc<Wave>,
    regions: Vec<Region>,
    fades: Fades,
    lids: Vec<Arc<Lid>>,
    swap: Option<Swap>,
    warp: Option<Warped>,
    came: i64,
    went: i64,
}

impl PartialEq for Play {
    fn eq(&self, other: &Play) -> bool {
        self.start == other.start && self.end == other.end && self.alike(other)
    }
}

impl Play {
    fn alike(&self, other: &Play) -> bool {
        self.anchor == other.anchor && self.ratio == other.ratio && self.stop == other.stop && self.gain == other.gain && Arc::ptr_eq(&self.wave, &other.wave) && self.regions == other.regions && self.fades == other.fades && same_lids(&self.lids, &other.lids) && self.warp == other.warp
    }
}

impl Insert {
    fn new(row: Row, sample_rate: f64, max_frames: usize, twinned: bool) -> Insert {
        match row {
            Row::Midi(midi) => Insert::Midi { row: midi, runner: Box::new(Runner::new(midi.heard())), stream: Box::new(Stream::new(max_frames)) },
            Row::Core(layer) => Insert::Core { layer: Box::new(layer), core: Box::new(Core::new(sample_rate, layer.patch)), stream: Box::new(Stream::new(max_frames)), l: vec![0.0; max_frames], r: vec![0.0; max_frames], pass: 0, level: Glide::at(layer.level as f32), heard: None, held: false, lane: Delay::NONE },
            Row::Effect(slot) => Insert::Effect { slot, unit: Effect::new(slot.kind(), sample_rate, max_frames), vision: None, capture: None, warm: Warm::SETTLED, engage: Engage::new(slot.kind(), !slot.bypass, sample_rate, max_frames), twin: twinned.then(|| Box::new(Twin::new(&slot, sample_rate, max_frames))) },
            Row::Bus(bus) => {
                let levels = bus.levels.map(|level| level as f32);
                Insert::Bus { levels, glides: levels.map(Glide::at), master: bus.master, l: vec![0.0; max_frames], r: vec![0.0; max_frames], sums: [Delay::NONE, Delay::NONE] }
            }
        }
    }

    fn wake(&mut self, sample_rate: f64) {
        if let Insert::Effect { slot, warm, engage, twin, .. } = self {
            if !engage.fading() {
                *warm = Warm::woken(slot, sample_rate);
            }
            if let Some(twin) = twin.as_deref_mut().filter(|twin| !twin.engage.fading()) {
                twin.warm = Warm::woken(slot, sample_rate);
            }
        }
    }

    fn enter(&mut self) {
        match self {
            Insert::Effect { engage, twin, .. } => {
                engage.enter();
                if let Some(twin) = twin {
                    twin.engage.enter();
                }
            }
            Insert::Bus { glides, .. } => *glides = [Glide::at(1.0); BUSES],
            Insert::Midi { .. } | Insert::Core { .. } => {}
        }
    }

    fn set(&mut self, row: Row, sample_rate: f64) -> [Option<Box<Vision>>; 2] {
        match (self, row) {
            (Insert::Midi { row, runner, .. }, Row::Midi(next)) => {
                *row = next;
                runner.stage(next.heard());
                [None, None]
            }
            (Insert::Core { layer, core, .. }, Row::Core(next)) => {
                **layer = next;
                core.set_params(next.patch);
                [None, None]
            }
            (Insert::Effect { slot, vision, warm, engage, twin, .. }, Row::Effect(next)) => {
                let back = slot.bypass && !next.bypass;
                let woken = back && !engage.fading();
                let twin_woken = back && twin.as_deref().is_some_and(|twin| !twin.engage.fading());
                if woken {
                    *warm = Warm::woken(&next, sample_rate);
                }
                if let Some(twin) = twin.as_deref_mut().filter(|_| twin_woken) {
                    twin.warm = Warm::woken(&next, sample_rate);
                }
                *slot = next;
                let kept = slot.reverse_band().is_some();
                [vision.take_if(|_| !kept || woken), twin.as_deref_mut().and_then(|twin| twin.vision.take_if(|_| !kept || twin_woken))]
            }
            (Insert::Bus { levels, master, .. }, Row::Bus(next)) => {
                *levels = next.levels.map(|level| level as f32);
                *master = next.master;
                [None, None]
            }
            _ => [None, None],
        }
    }

    fn leaves(&self, sample_rate: f64) -> bool {
        let Insert::Effect { slot, engage, twin, .. } = self else {
            return false;
        };
        !matches!(slot.params, fx::Params::Parallel(_)) && slot.latency(sample_rate) == 0 && engage.sounding() && !engage.delays() && twin.as_deref().is_none_or(|twin| !twin.engage.delays())
    }

    fn holding(&self) -> bool {
        matches!(self, Insert::Effect { unit, .. } if unit.holding())
    }

    fn asleep(&self) -> bool {
        matches!(self, Insert::Effect { slot, engage, twin, .. } if slot.bypass && !engage.sounding() && twin.as_deref().is_none_or(|twin| !twin.engage.sounding()))
    }

    fn hold(&mut self, held: bool) {
        if let Insert::Effect { engage, twin, .. } = self {
            engage.hold(held);
            if let Some(twin) = twin {
                twin.engage.hold(held);
            }
        }
    }

    fn same_kind(&self, other: &Insert) -> bool {
        matches!((self, other), (Insert::Effect { slot: mine, .. }, Insert::Effect { slot: theirs, .. }) if mine.kind() == theirs.kind())
    }

    fn same_as(&self, other: &Insert) -> bool {
        match (self, other) {
            (Insert::Midi { row: mine, .. }, Insert::Midi { row: theirs, .. }) => mine.id.same(theirs.id) && mine == theirs,
            (Insert::Core { layer: mine, .. }, Insert::Core { layer: theirs, .. }) => mine.id.same(theirs.id) && mine == theirs,
            (Insert::Effect { slot: mine, .. }, Insert::Effect { slot: theirs, .. }) => mine.id.same(theirs.id) && mine == theirs,
            (Insert::Bus { levels: mine, master: out, .. }, Insert::Bus { levels: theirs, master: into, .. }) => mine == theirs && out == into,
            _ => false,
        }
    }

    fn row_id(&self) -> RowId {
        match self {
            Insert::Effect { slot, .. } => slot.id,
            _ => RowId::NONE,
        }
    }

    fn same_row(&self, other: &Insert) -> bool {
        match (self, other) {
            (Insert::Effect { slot: mine, .. }, Insert::Effect { slot: theirs, .. }) => self.same_kind(other) && !mine.id.is_none() && mine.id.same(theirs.id),
            _ => false,
        }
    }

    fn take_units(&mut self, from: &mut Insert) {
        if let (Insert::Effect { slot, unit, twin, .. }, Insert::Effect { slot: was, unit: running, twin: double, .. }) = (&mut *self, from)
            && slot.kind() == was.kind()
        {
            std::mem::swap(unit, running);
            if let (Some(twin), Some(double)) = (twin.as_deref_mut(), double.as_deref_mut()) {
                std::mem::swap(&mut twin.unit, &mut double.unit);
            }
        }
        self.hold(false);
    }

    fn adopt(&mut self, landed: &mut Insert, sample_rate: f64) -> [Option<Box<Vision>>; 2] {
        let (Insert::Effect { twin, .. }, Insert::Effect { slot, twin: spare, .. }) = (&mut *self, landed) else {
            return [None, None];
        };
        if twin.is_some() != spare.is_some() {
            std::mem::swap(twin, spare);
        }
        let slot = *slot;
        self.set(Row::Effect(slot), sample_rate)
    }

    fn renew(&mut self, fresh: &mut Insert, sample_rate: f64) -> [Option<Box<Vision>>; 2] {
        let (Insert::Effect { unit, vision, engage, twin, .. }, Insert::Effect { slot, unit: clean, twin: spare, .. }) = (&mut *self, fresh) else {
            return [None, None];
        };
        let silent = |engage: &Engage| !engage.fading() && !engage.sounding();
        let gone = [vision.take_if(|_| silent(engage)), twin.as_deref_mut().and_then(|twin| twin.vision.take_if(|_| silent(&twin.engage)))];
        if !unit.holding() && !engage.fading() {
            std::mem::swap(unit, clean);
        }
        if let (Some(twin), Some(spare)) = (twin.as_deref_mut(), spare.as_deref_mut())
            && !twin.unit.holding()
            && !twin.engage.fading()
        {
            std::mem::swap(&mut twin.unit, &mut spare.unit);
        }
        let [stale, double] = self.set(Row::Effect(*slot), sample_rate);
        self.wake(sample_rate);
        let [gone, twin_gone] = gone;
        [stale.or(gone), double.or(twin_gone)]
    }

    fn mend(&mut self, fresh: &mut Insert, sample_rate: f64) {
        let (Insert::Effect { slot, unit, engage, twin, .. }, Insert::Effect { slot: made, unit: clean, twin: spare, .. }) = (&mut *self, fresh) else {
            return;
        };
        if slot.kind() != made.kind() {
            return;
        }
        std::mem::swap(unit, clean);
        engage.reset(!slot.bypass);
        if let Some(twin) = twin.as_deref_mut() {
            twin.engage.reset(!slot.bypass);
        }
        if let (Some(twin), Some(spare)) = (twin.as_deref_mut(), spare.as_deref_mut()) {
            std::mem::swap(&mut twin.unit, &mut spare.unit);
            twin.level = 0.0;
        }
        self.wake(sample_rate);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Banded {
    pub(crate) head: RowId,
    pub(crate) band: usize,
}

impl Banded {
    pub(crate) fn is(self, head: RowId, band: usize) -> bool {
        self.head.same(head) && self.band == band
    }

    fn matches(this: Option<Banded>, that: Option<Banded>) -> bool {
        match (this, that) {
            (Some(this), Some(that)) => this.is(that.head, that.band),
            (None, None) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Seat {
    Rack,
    Band(Banded),
    Held,
    Out,
}

impl Seat {
    fn band(self) -> Option<Banded> {
        match self {
            Seat::Band(band) => Some(band),
            Seat::Rack | Seat::Held | Seat::Out => None,
        }
    }

    fn fades(self) -> bool {
        matches!(self, Seat::Rack | Seat::Band(_))
    }

    fn out(self) -> bool {
        matches!(self, Seat::Out)
    }
}

pub(crate) enum Message {
    Insert { at: usize, rack: Vec<Insert>, strip: Strip },
    Remove { at: usize },
    Move { from: usize, to: usize },
    Clear,
    Row { host: Host, index: usize, row: Row },
    RenewRow { host: Host, index: usize, insert: Insert },
    Mend(Vec<(Host, usize, Insert)>),
    Sweep(Vec<(Host, usize, Insert)>),
    InsertRow { host: Host, index: usize, insert: Insert, joins: bool },
    RemoveRow { host: Host, index: usize, seat: Seat },
    MoveRow { host: Host, from: usize, to: usize, insert: Option<Insert>, seat: Seat },
    Dip { host: Host, id: RowId },
    Turn { host: Host, index: usize, insert: Option<Insert>, seat: Seat },
    Vision { host: Host, index: usize, vision: Box<Vision>, twin: bool },
    Forget { host: Host, index: usize },
    Strip { track: usize, gain: f32, heard: bool, pours: bool, unmuted: bool, group: Option<usize> },
    Twins { track: usize, lines: Option<Box<TwinLines>>, units: Vec<Option<Box<Twin>>> },
    Sends { track: usize, amounts: [f32; SEND_COUNT] },
    Master { gain: f32 },
    Return { send: usize, gain: f32 },
    SendSolo { send: Option<usize> },
    CoreSolo { track: usize, solo: Option<Alone> },
    Plays { track: usize, plays: Vec<Play> },
    Preview(Option<Box<Cue>>),
    PreviewGain { gain: f32 },
    PreviewFrom { to: f64 },
    Rehearse(Option<Box<Rehearsal>>),
    NoteOn { track: usize, midi: u8, velocity: u8 },
    NoteOff { track: usize, midi: u8 },
    Song(Box<Song>),
    Leaders { leaders: [u8; TRACKS], order: [u8; TRACKS] },
    Curves(Box<Curves>, Origins),
    Lfos(Box<Lfos>, Lagged),
    ReturnCurves(Box<Curves>),
    ReturnLfos(Box<Lfos>, Lagged),
    Tempo { bpm: f64 },
    Key { bits: u16 },
    Metronome { on: bool },
    Play { from: f64 },
    Export { from: f64, lead: usize, song: usize },
    Measure { song: usize },
    Place { beat: f64 },
    Stop,
    Loop { range: Option<(f64, f64)> },
    End { beat: Option<f64> },
    Timing(Box<Plan>),
    Begin,
    Split,
    Commit,
}

impl Message {
    fn retires(&self) -> usize {
        match self {
            Message::Clear => RETIRED_BY_ONE,
            Message::Insert { .. } => CELL_PARTS + 2,
            Message::Remove { .. } => CELL_PARTS,
            Message::Timing(_) => TRACKS * (CARRIED + 1) + 1,
            Message::Twins { .. } => RACK_ROWS + 2,
            Message::Mend(_) | Message::Sweep(_) | Message::RemoveRow { .. } | Message::Vision { .. } | Message::Preview(_) | Message::Rehearse(_) | Message::Song(_) | Message::Curves(..) | Message::ReturnCurves(_) => 1,
            Message::Row { .. } | Message::Forget { .. } | Message::Lfos(..) | Message::ReturnLfos(..) => 2,
            Message::RenewRow { .. } | Message::InsertRow { .. } | Message::Plays { .. } => 3,
            Message::MoveRow { .. } | Message::Turn { .. } => 4,
            Message::Dip { .. } | Message::Move { .. } | Message::Strip { .. } | Message::Sends { .. } | Message::Master { .. } | Message::Return { .. } | Message::SendSolo { .. } | Message::CoreSolo { .. } | Message::PreviewGain { .. } | Message::PreviewFrom { .. } | Message::NoteOn { .. } | Message::NoteOff { .. } | Message::Leaders { .. } | Message::Tempo { .. } | Message::Key { .. } | Message::Metronome { .. } | Message::Play { .. } | Message::Export { .. } | Message::Measure { .. } | Message::Place { .. } | Message::Stop | Message::Loop { .. } | Message::End { .. } | Message::Begin | Message::Split | Message::Commit => 0,
        }
    }
}

enum Displaced {
    Song(Box<Song>),
    Curves(Box<Curves>),
    Lfos(Box<Lfos>),
    Lagged(Lagged),
    Rack(Vec<Insert>),
    Buffer(Vec<f32>),
    Insert(Insert),
    Mended(Vec<(Host, usize, Insert)>),
    Plays(Vec<Play>),
    Preview(Box<Cue>),
    Rehearsal(Box<Rehearsal>),
    Vision(Box<Vision>),
    Plan(Box<Plan>),
    Track(Box<TrackPlan>),
    Line(Line),
    TwinLines(Box<TwinLines>),
    TwinUnit(Box<Twin>),
    TwinUnits(Vec<Option<Box<Twin>>>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Position {
    pub beat: f64,
    pub wraps: u16,
}

fn pack(beat: f64, wraps: u16, plays: u16) -> u64 {
    (u64::from((beat as f32).to_bits()) << 32) | (u64::from(wraps) << 16) | u64::from(plays)
}

pub(crate) fn frames_per_beat(sample_rate: f64, bpm: f64) -> f64 {
    sample_rate * 60.0 / bpm.max(1.0)
}

pub(crate) fn heard(project: &Project) -> Vec<bool> {
    let tracks = &project.tracks;
    let soloed = |index: usize| tracks[index].solo;
    let any_solo = (0..tracks.len()).any(soloed);
    let member_soloed = |group: usize| (0..tracks.len()).any(|index| soloed(index) && project.group_of(index) == Some(group));
    tracks
        .iter()
        .enumerate()
        .map(|(index, track)| {
            let group = project.group_of(index);
            let muted = track.mute || group.is_some_and(|group| tracks[group].mute);
            !muted && (!any_solo || soloed(index) || group.is_some_and(soloed) || (track.group && member_soloed(index)))
        })
        .collect()
}

pub(crate) fn signalled(project: &Project) -> u64 {
    let count = project.tracks.len().min(TRACKS);
    let racks = project.tracks.iter().enumerate().take(count).map(|(index, track)| (index, &track.rack)).chain(project.sends.iter().map(|send| (TRACKS, &send.rack))).chain(std::iter::once((TRACKS, &project.master.rack)));
    racks.fold(0, |named, (index, rack)| {
        rack.iter().fold(named, |named, row| match row {
            Row::Effect(slot) => named | key_of(slot, index, count),
            _ => named,
        })
    })
}

pub(crate) fn pours(project: &Project, heard: &[bool], track: usize) -> bool {
    match project.group_of(track) {
        Some(group) if !heard[group] => !project.tracks[track].mute,
        _ => heard[track],
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tail {
    Cut,
    Rings,
    Swell,
}

#[derive(Clone, Copy)]
pub(crate) struct Reach {
    pass: usize,
    passes: usize,
    song: usize,
    hold: usize,
    most: usize,
}

impl Reach {
    pub(crate) fn of(bpm: f64, span: (i32, i32), tail: Tail, passes: usize) -> Option<Reach> {
        let (start, end) = span;
        if start < 0 || end <= start || passes == 0 {
            return None;
        }
        let seconds = |seconds: f64| (EXPORT_SAMPLE_RATE * seconds).round() as usize;
        let pass = Transport::through(beats(start), 0, frames_per_beat(EXPORT_SAMPLE_RATE, bpm)).frame_of(beats(end)) as usize;
        let song = pass.saturating_mul(passes);
        let (hold, longest) = match tail {
            Tail::Cut => (0, 0),
            Tail::Rings => (seconds(EXPORT_TAIL_SECONDS), seconds(EXPORT_LONGEST_TAIL_SECONDS)),
            Tail::Swell => (seconds(EXPORT_SWELL_TAIL_SECONDS), seconds(EXPORT_SWELL_TAIL_SECONDS)),
        };
        let most = song.saturating_add(longest).min(wav::MAX_FRAMES);
        Some(Reach { pass, passes, song: song.min(most), hold, most })
    }

    fn within(project: &Project, span: (i32, i32), tail: Tail, passes: usize) -> Option<Reach> {
        let reach = Reach::of(project.bpm, span, tail, passes)?;
        let Some(end) = project.firm_end.filter(|_| tail == Tail::Rings) else {
            return Some(reach);
        };
        let ends = Transport::through(beats(span.0), 0, frames_per_beat(EXPORT_SAMPLE_RATE, project.bpm)).frame_of(beats(end)).max(0) as usize;
        Some(Reach { most: reach.most.min(reach.last_pass().saturating_add(ends).max(reach.song)), ..reach })
    }

    pub(crate) fn expected(self) -> usize {
        self.song.saturating_add(self.hold).min(self.most)
    }

    pub(crate) fn whole(self) -> bool {
        self.pass.checked_mul(self.passes) == Some(self.song)
    }

    fn last_pass(self) -> usize {
        self.pass.saturating_mul(self.passes - 1)
    }
}

#[derive(Clone, Default)]
pub struct Watch {
    pub(crate) stopped: Arc<AtomicBool>,
    warmed: Arc<Progress>,
    tripped: Arc<OnceLock<Trip>>,
}

impl Watch {
    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub(crate) fn tripped(&self) -> Option<Trip> {
        self.tripped.get().copied()
    }

    pub(crate) fn apart(&self) -> Watch {
        Watch { tripped: Arc::default(), ..self.clone() }
    }
}

#[derive(Clone, Default)]
pub struct Analyses {
    beats: Vec<(Arc<Wave>, Arc<Beats>)>,
    lids: lid::Learned,
}

pub struct Job<T> {
    counted: Arc<AtomicUsize>,
    expected: usize,
    watch: Watch,
    thread: Option<JoinHandle<Option<T>>>,
}

pub type Export = Job<Vec<u8>>;

impl Export {
    pub fn start(project: &Project, waves: &[Arc<Wave>], known: Analyses, span: (i32, i32), tail: Tail) -> Option<Export> {
        Export::looped(project, waves, known, span, tail, 1, false)
    }

    pub fn looped(project: &Project, waves: &[Arc<Wave>], known: Analyses, span: (i32, i32), tail: Tail, passes: usize, plain: bool) -> Option<Export> {
        let expected = Reach::within(project, span, tail, passes)?.expected();
        let (project, waves) = (project.clone(), waves.to_vec());
        Job::spawn("bp-export", expected, move |counted, watch| {
            let mut file = Wav::headed(wav::SAMPLE_RATE, expected, plain);
            render_span(&project, &waves, &known, span, (tail, passes), (None, &[]), counted, watch, None, |left, right| file.append(left, right), |_, _| {}, |_| {})?;
            Some(file.finish())
        })
    }
}

impl<T: Send + 'static> Job<T> {
    pub(crate) fn spawn(name: &str, expected: usize, work: impl FnOnce(&AtomicUsize, &Watch) -> Option<T> + Send + 'static) -> Option<Job<T>> {
        let counted = Arc::new(AtomicUsize::new(0));
        let watch = Watch::default();
        let (counting, watching) = (Arc::clone(&counted), watch.clone());
        let thread = std::thread::Builder::new().name(String::from(name)).spawn(move || work(&counting, &watching)).ok()?;
        Some(Job { counted, expected, watch, thread: Some(thread) })
    }

    pub fn progress(&self) -> f32 {
        let (warmed, warming) = self.watch.warmed.frames();
        ((warmed + self.counted.load(Ordering::Relaxed)) as f32 / (warming + self.expected).max(1) as f32).min(1.0)
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn frames(&self) -> usize {
        self.counted.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.watch.stopped.store(true, Ordering::Relaxed);
    }

    pub fn take(&mut self) -> Option<T> {
        self.thread.take()?.join().ok().flatten()
    }

    pub fn tripped(&self) -> Option<Trip> {
        self.watch.tripped()
    }
}

pub(crate) fn render_span(project: &Project, waves: &[Arc<Wave>], known: &Analyses, span: (i32, i32), (tail, passes): (Tail, usize), (solo, solos): (Option<usize>, &[Option<CoreSolo>]), counted: &AtomicUsize, watch: &Watch, measuring: Option<usize>, mut heard: impl FnMut(&[f32], &[f32]), mut gauged: impl FnMut(&Audio, usize), finished: impl FnOnce(&Audio)) -> Option<()> {
    let reach = Reach::within(project, span, tail, passes)?;
    let Reach { song, hold, most, .. } = reach;
    let (looped, last) = (passes > 1, reach.last_pass());
    let until = match tail {
        Tail::Swell => beats(span.1) + EXPORT_SWELL_TAIL_SECONDS * project.bpm / 60.0,
        Tail::Cut | Tail::Rings => 0.0,
    };
    let seer = Seer::Inline { seen: (beats(span.0), until), watch: watch.clone(), known: known.clone() };
    let (mut audio, mut renderer) = Audio::open(EXPORT_SAMPLE_RATE, EXPORT_BLOCK, seer);
    renderer.patient();
    renderer.interpolate();
    renderer.start_workers(std::thread::available_parallelism().map_or(0, |cores| cores.get().saturating_sub(EXPORT_SPARED_CORES)), || None);
    audio.adopt(known);
    audio.sync(project, solo, solos, waves);
    let timing = audio.timing();
    let shifts: Vec<(isize, isize)> = (0..timing.tracks.len()).map(|track| shift(timing, project, track)).collect();
    let shifted = shifts.iter().any(|&shift| shift != (0, 0));
    let early = if looped { 0 } else { shifts.iter().map(|&(_, latest)| latest).fold(0, isize::max).unsigned_abs() };
    let output = timing.output;
    let lead = early + output;
    let plays_on = looped && shifted && tail == Tail::Cut;
    audio.link.send(Message::Metronome { on: false });
    if let Some(bar) = measuring {
        audio.link.send(Message::Measure { song });
        audio.hear(EXPORT_SAMPLE_RATE, bar, project.tracks.len());
    }
    if looped {
        audio.set_loop(Some((beats(span.0), beats(span.1))));
        audio.play(beats(span.0));
    } else if shifted {
        audio.link.send(Message::Export { from: beats(span.0), lead: early, song });
    } else {
        audio.play(beats(span.0));
    }
    let (mut left, mut right) = (vec![0.0; EXPORT_BLOCK], vec![0.0; EXPORT_BLOCK]);
    let (mut rendered, mut done, mut quiet) = (0, 0, 0);
    let (mut wrapped, mut wraps) = (0, audio.position().wraps);
    while done < most && (done < song || quiet < hold) {
        if watch.stopped() {
            return None;
        }
        if rendered == early + song && !plays_on {
            audio.stop();
        }
        let n = EXPORT_BLOCK.min(match rendered.checked_sub(early) {
            None => early - rendered,
            Some(played) if played < last => last - played,
            Some(played) if played < song => song - played,
            Some(played) if played < most => most - played,
            Some(played) => most + output - played,
        });
        renderer.render(&mut left[..n], &mut right[..n]);
        rendered += n;
        if let Some(trip) = audio.tripped() {
            let rung = rendered.saturating_sub(early + song) as f64 / frames_per_beat(EXPORT_SAMPLE_RATE, project.bpm);
            let _ = watch.tripped.set(Trip { beat: trip.beat.or(Some(beats(span.1) + rung)), ..trip });
            return None;
        }
        if looped {
            let now = audio.position().wraps;
            wrapped += usize::from(now.wrapping_sub(wraps));
            wraps = now;
            if wrapped + 1 >= passes {
                audio.set_loop(None);
            }
        }
        let mut at = n.min(lead.saturating_sub(rendered - n));
        while at < n && done < most && (done < song || quiet < hold) {
            let take = (n - at).min(if done < song { song - done } else { most - done });
            let (l, r) = (&left[at..at + take], &right[at..at + take]);
            heard(l, r);
            done += take;
            counted.store(done, Ordering::Relaxed);
            quiet = if l.iter().chain(r.iter()).any(|sample| sample.abs() > EXPORT_SILENCE) { 0 } else { quiet + take };
            at += take;
        }
        gauged(&audio, done);
    }
    finished(&audio);
    Some(())
}

pub fn sent(project: &Project) -> Sent {
    let (mut audio, mut renderer) = Audio::open(EXPORT_SAMPLE_RATE, EXPORT_BLOCK, Seer::Blind);
    renderer.patient();
    renderer.print();
    audio.sync(project, None, &[], &[]);
    let timing = audio.timing();
    let shifts: Vec<(isize, isize)> = (0..timing.tracks.len()).map(|track| shift(timing, project, track)).collect();
    let early = shifts.iter().map(|&(_, latest)| latest).fold(0, isize::max).unsigned_abs();
    let song = (frames_per_beat(EXPORT_SAMPLE_RATE, project.bpm) * beats(project.clips_end())).round() as usize;
    let most = song + (EXPORT_SAMPLE_RATE * PRINT_TAIL_SECONDS) as usize;
    audio.link.send(Message::Metronome { on: false });
    if shifts.iter().any(|&shift| shift != (0, 0)) {
        audio.link.send(Message::Export { from: 0.0, lead: early, song: most });
    } else {
        audio.play(0.0);
    }
    let (mut left, mut right) = (vec![0.0; EXPORT_BLOCK], vec![0.0; EXPORT_BLOCK]);
    let mut rendered = 0;
    while rendered < early + most && (rendered < early + song || !renderer.resting()) {
        renderer.render(&mut left, &mut right);
        rendered += EXPORT_BLOCK;
    }
    Sent::of(project, renderer.printed())
}

pub fn bounce(name: String, clips: &[Clip], waves: &[Arc<Wave>], bpm: f64, start: i32, end: i32) -> Option<(Wave, f64)> {
    let track = Track { clips: clips.to_vec(), ..Track::audio() };
    let plays = control::plays(0, &track, waves, bpm, &mut Vec::new(), &mut Lids::default());
    let rate = plays.first()?.wave.rate;
    let channels = if plays.iter().any(|play| play.wave.channels == 2) { 2 } else { 1 };
    let depth = plays.iter().map(|play| play.wave.depth).fold(wav::Depth::Pcm24, Ord::max);
    let frames_per_beat = frames_per_beat(rate, bpm);
    let frames = (beats(end - start) * frames_per_beat).round() as usize;
    if frames == 0 || frames > rate as usize * wav::LONGEST_SECONDS {
        return None;
    }
    let opening = plays.iter().any(|play| play.start == beats(start));
    let closing = plays.iter().any(|play| play.end == beats(end));
    let faded = |i: usize| {
        let mut fade = 1.0;
        if opening && i < SPLICE {
            fade *= (i + 1) as f32 / FADE;
        }
        if closing && frames - i <= SPLICE {
            fade *= (frames - i) as f32 / FADE;
        }
        fade
    };
    let (mut left, mut right) = (vec![0.0; EXPORT_BLOCK], vec![0.0; EXPORT_BLOCK]);
    let mut scale = 1.0f32;
    loop {
        let mut samples = Vec::with_capacity(frames * channels);
        let mut peak = 0.0f32;
        let mut done = 0;
        while done < frames {
            let n = EXPORT_BLOCK.min(frames - done);
            left[..n].fill(0.0);
            right[..n].fill(0.0);
            pour(&plays, Among::ALL, Transport { beat: beats(start), frame: 0, frames_per_beat }, done as i64, Ramp::Up(f64::from(FADE)), rate, &mut left[..n], &mut right[..n]);
            for (at, (l, r)) in left[..n].iter().zip(&right[..n]).enumerate() {
                let fade = faded(done + at);
                let (l, r) = (l / fade * scale, r / fade * scale);
                peak = peak.max(l.abs()).max(r.abs());
                samples.push(depth.quantized(l));
                if channels == 2 {
                    samples.push(depth.quantized(r));
                }
            }
            done += n;
        }
        if peak <= 1.0 || scale < 1.0 {
            let level = if scale < 1.0 { (-20.0 * f64::from(scale).log10()).min(File::DECIBELS) } else { 0.0 };
            return Some((Wave::sound(name, rate, channels, depth, samples), level));
        }
        scale = 1.0 / peak;
    }
}
