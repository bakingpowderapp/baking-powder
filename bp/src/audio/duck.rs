use super::*;
use super::vision::{feeders, remove_levels};
use crate::project::{Return, chained};

pub const BLOCK: usize = 64;
const PART: usize = BLOCK / fx::Heard::PARTS;
const HEADROOM: f32 = 1.0 / 16.0;
const RELEASES: f64 = 8.0;

pub struct Trace {
    heard: Vec<fx::Heard>,
}

pub type Tracing = Job<Trace>;

pub fn blocks_per_beat(bpm: f64) -> f64 {
    frames_per_beat(EXPORT_SAMPLE_RATE, bpm) / BLOCK as f64
}

impl Trace {
    pub fn start(signal: &Project, waves: &[Arc<Wave>], known: Analyses, end: i32) -> Option<Tracing> {
        let span = (0, end);
        let expected = Reach::of(signal.bpm, span, Tail::Cut, 1)?.expected();
        let (project, waves) = (signal.clone(), waves.to_vec());
        Job::spawn("bp-duck", expected, move |counted, watch| {
            let mut blocks = Vec::with_capacity(expected / BLOCK);
            let (mut block, mut filled) = (fx::Heard::default(), 0);
            let hear = |left: &[f32], right: &[f32]| {
                for (l, r) in left.iter().zip(right) {
                    let level = l.abs().max(r.abs()) / HEADROOM;
                    block.peak = block.peak.max(level);
                    block.power += level * level / BLOCK as f32;
                    block.levels_db[filled / PART] += (20.0 * level.log10()).max(fx::Heard::QUIET_DB) / PART as f32;
                    filled += 1;
                    if filled == BLOCK {
                        blocks.push(std::mem::take(&mut block));
                        filled = 0;
                    }
                }
            };
            render_span(&project, &waves, &known, span, (Tail::Cut, 1), (None, &[]), counted, watch, None, hear, |_, _| {}, |_| {})?;
            Some(Trace { heard: blocks })
        })
    }

    pub fn gains(&self, automated: &Automated) -> Vec<f32> {
        let rate = EXPORT_SAMPLE_RATE / BLOCK as f64;
        let sung = self.heard.len();
        let mut turned = automated.row.turned(&automated.notes, automated.bpm);
        let mut quiet = 0;
        let fed = (0..).map_while(|block| {
            let slot = turned(block);
            let fx::Params::Sidechain(params) = slot.params else {
                return None;
            };
            if block == sung {
                quiet = ((params.hold_ms + RELEASES * params.release_ms) * 0.001 * rate).ceil() as usize;
            }
            (block < sung + quiet).then(|| (self.heard.get(block).copied().unwrap_or(fx::Heard::QUIET), params, slot.wet))
        });
        let ducked = fx::duck(fed, rate);
        let ahead = automated.row.slot.params.latency(EXPORT_SAMPLE_RATE) as f64 / BLOCK as f64;
        let after = |block: usize| block.checked_sub(1).map_or(1.0, |ended| ducked.get(ended).or(ducked.last()).copied().unwrap_or(1.0));
        let passes = automated.row.slot.times as i32;
        let gains = (0..=ducked.len()).map(|block| {
            let at = block as f64 + ahead;
            let (whole, part) = (at.floor() as usize, at.fract() as f32);
            (after(whole) + (after(whole + 1) - after(whole)) * part).powi(passes)
        });
        match &automated.band {
            Some((band, parallel)) => {
                let mut mixed = parallel.turned(&automated.notes, automated.bpm);
                gains.enumerate().map(|(block, gain)| 1.0 + share(&mixed(block), *band) * (gain - 1.0)).collect()
            }
            None => gains.collect(),
        }
    }
}

fn share(slot: &fx::Slot, band: usize) -> f32 {
    match &slot.params {
        fx::Params::Parallel(parallel) => parallel.bands.get(band).map_or(1.0, |settings| (slot.wet * settings.wet).clamp(0.0, 1.0) as f32),
        _ => 1.0,
    }
}

#[derive(PartialEq)]
struct Turning {
    slot: fx::Slot,
    curves: Vec<Curve>,
    lfos: Vec<LaneLfo>,
}

#[derive(PartialEq)]
pub struct Automated {
    row: Turning,
    band: Option<(usize, Turning)>,
    notes: Vec<SongNote>,
    bpm: f64,
}

fn turn(slot: &mut fx::Slot, aim: &Aim, travel: f64) {
    match aim {
        Aim::Wet(_) => slot.wet = travel,
        Aim::Knob { band, name, .. } => {
            slot.params.set_travel(band, name, travel);
        }
        Aim::Gain | Aim::Send(_) | Aim::Level(_) => {}
    }
}

fn aimed_at(aim: &Aim, row: usize) -> bool {
    matches!(aim, Aim::Wet(at) | Aim::Knob { row: at, .. } if *at == row)
}

impl Turning {
    fn of(project: &Project, host: Host, row: usize, slot: fx::Slot) -> Turning {
        let lanes = project.automation(host);
        let curves: Vec<Curve> = lanes.curves.iter().filter(|curve| aimed_at(&curve.aim, row)).cloned().collect();
        let lfos: Vec<LaneLfo> = lanes.waves().into_iter().filter(|lfo| aimed_at(&lfo.aim, row)).collect();
        Turning { slot, curves, lfos }
    }

    fn restarting(&self) -> bool {
        self.lfos.iter().any(LaneLfo::restarting)
    }

    fn turned<'a>(&'a self, notes: &'a [SongNote], bpm: f64) -> impl FnMut(usize) -> fx::Slot + 'a {
        let per_beat = blocks_per_beat(bpm);
        let seconds = BLOCK as f64 / EXPORT_SAMPLE_RATE;
        let mut lagged: Vec<Option<f64>> = vec![None; self.lfos.len()];
        move |block| {
            let beat = block as f64 / per_beat;
            let mut slot = self.slot;
            for curve in self.curves.iter().filter(|curve| curve.lfo.is_none()) {
                turn(&mut slot, &curve.aim, curve.at(beat));
            }
            for (own, lfo) in self.lfos.iter().enumerate() {
                let travel = lfo.travel(&self.curves, notes, beat, bpm);
                let eased = lagged[own].map_or(travel, |held| held + (travel - held) * lfo.lag_alpha(seconds));
                lagged[own] = Some(eased);
                turn(&mut slot, &lfo.aim, eased);
            }
            slot
        }
    }
}

impl Automated {
    pub fn restarts(project: &Project, host: Host, row: usize) -> bool {
        let head = chained(project.rack(host), row).map(|(head, _)| head);
        project.automation(host).lfos.iter().any(|lfo| (aimed_at(&lfo.aim, row) || head.is_some_and(|head| aimed_at(&lfo.aim, head))) && lfo.restarting())
    }

    pub fn of(project: &Project, host: Host, row: usize, notes: Vec<SongNote>) -> Option<Automated> {
        let rack = project.rack(host);
        let Row::Effect(slot @ fx::Slot { params: fx::Params::Sidechain(_), .. }) = *rack.get(row)? else {
            return None;
        };
        let band = chained(rack, row).and_then(|(head, band)| match rack[head] {
            Row::Effect(parallel) => Some((band, Turning::of(project, host, head, parallel))),
            _ => None,
        });
        let row = Turning::of(project, host, row, slot);
        let restarting = row.restarting() || band.as_ref().is_some_and(|(_, parallel)| parallel.restarting());
        let notes = if restarting { notes } else { Vec::new() };
        Some(Automated { row, band, notes, bpm: project.bpm })
    }
}

pub fn recipe(project: &Project, host: Host, source: usize, pre: bool) -> Project {
    let tracks = &project.tracks;
    let group = project.group_of(source);
    let sounds = source < tracks.len() && host != Host::Track(source);
    let mut needed = vec![false; tracks.len()];
    let mut queue = if sounds { vec![source] } else { Vec::new() };
    while let Some(track) = queue.pop() {
        if track < tracks.len() && !std::mem::replace(&mut needed[track], true) {
            queue.extend(feeders(project, track, tracks[track].rack.len()));
        }
    }
    let mut signal = Project::new();
    (signal.bpm, signal.root, signal.scale) = (project.bpm, project.root, project.scale);
    signal.master = Return { gain: HEADROOM, ..Return::DEFAULT };
    let kept = tracks.iter().enumerate().map(|(index, track)| {
        if !needed[index] {
            return Track { audio: track.audio, group: track.group, inside: track.inside, ..Track::audio() };
        }
        let mut kept = Track { name: String::new(), brief: String::new(), solo: index == source, mute: track.mute && index != source, sends: [0.0; SEND_COUNT], folded: false, ..track.clone() };
        remove_levels(&mut kept.automation, |aim| matches!(aim, Aim::Send(_)));
        kept
    });
    signal.tracks = kept.collect();
    if !sounds {
        return signal;
    }
    if let Some(group) = group {
        let shared = host.track().is_some_and(|track| track == group || project.group_of(track) == Some(group));
        signal.tracks[group] = Track { delay_ms: if shared { 0.0 } else { tracks[group].delay_ms }, ..Track::group() };
    }
    if pre {
        for row in (0..tracks[source].rack.len()).rev().filter(|&row| tracks[source].rack[row].is_effect() || tracks[source].rack[row].is_bus()) {
            signal.remove_row(Host::Track(source), row);
        }
        let tapped = &mut signal.tracks[source];
        tapped.gain = 1.0;
        remove_levels(&mut tapped.automation, |aim| *aim == Aim::Gain);
    }
    signal
}
