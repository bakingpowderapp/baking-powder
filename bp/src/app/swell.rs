use super::*;
use super::files::{Bound, Exporting, Rendering, mix_lanes, spanned, trimmed, unprocessed};
use crate::arp::Transport;
use crate::project::{Return, TRACKS};

pub(super) const SWELL_DESC: &str = "Renders the selection or loop onto a new track through a full-wet reverb, without master, sends or its group; shape it, then PRINT";
pub(super) const PRINT_DESC: &str = "Turns the track's tail after its last clip back to front, ending right where its first clip starts";
pub(super) const PRINT: &str = "PRINT";
const SWELL: &str = "Swell";
const SWELLING: &str = "SWELLING";
const PRINTING: &str = "PRINTING";
const PRINTED: &str = "print";
const TICK_EPSILON: f64 = 1e-6;

fn turned(wave: Wave, cut: i64) -> Wave {
    let wave = trimmed(wave, 0);
    let channels = wave.channels.max(1);
    let from = usize::try_from(cut).unwrap_or(0).min(wave.frames());
    let Wave { name, rate, pcm, .. } = wave;
    let pcm = pcm[from * channels..].chunks_exact(channels).rev().flatten().copied().collect();
    Wave::sound(name, rate, channels, pcm)
}

impl App {
    pub(super) fn print_offered(&self, track: usize) -> bool {
        self.swell_span(track).is_some()
    }

    fn swell_span(&self, track: usize) -> Option<(i32, i32)> {
        let owner = self.project.tracks.get(track).filter(|owner| owner.swell)?;
        let start = owner.clips.iter().map(|clip| clip.start).min()?;
        let end = owner.clips.iter().map(Clip::end).max()?;
        Some((start, end))
    }

    pub(super) fn start_swell(&mut self) -> bool {
        self.bounce_span().is_some_and(|span| self.swell_between(span))
    }

    pub(super) fn swell_between(&mut self, (start, end): (i32, i32)) -> bool {
        if self.playing {
            self.stop();
        }
        let (at, joins) = self.bounce_slot();
        let Some(export) = audio::Export::start(&self.swelled_project(at, joins), &self.pool.waves, (start, end), audio::Tail::Cut) else {
            return false;
        };
        let name = self.swell_name();
        let title = format!("{SWELLING} · {}", spanned(end - start).to_uppercase());
        self.disk.exporting = Some(Exporting { rendering: Rendering::Sound(Bound::Swell { at, joins, start, length: end - start }, export), name, title, age: 0.0 });
        true
    }

    fn landing_group(&self, at: usize, joins: bool) -> Option<usize> {
        let above = at.checked_sub(1).filter(|_| joins)?;
        if self.project.tracks.get(above)?.group { Some(above) } else { self.project.group_of(above) }
    }

    fn swelled_project(&self, at: usize, joins: bool) -> Project {
        let mut project = self.project.clone();
        project.master = Return::DEFAULT;
        for track in &mut project.tracks {
            track.sends = [0.0; SEND_COUNT];
            track.automation.curves.retain(|curve| !matches!(curve.aim, Aim::Send(_)));
            track.automation.lfos.retain(|lfo| !matches!(lfo.aim, Aim::Send(_)));
        }
        if let Some(group) = self.landing_group(at, joins) {
            unprocessed(&mut project.tracks[group]);
        }
        project
    }

    fn swell_name(&self) -> String {
        let taken = |name: &str| self.pool.knows(name) || self.project.tracks.iter().any(|track| track.name == name);
        (1..).map(|number| format!("{SWELL} {number}")).find(|name| !taken(name)).unwrap_or_else(|| String::from(SWELL))
    }

    fn swell_reverb(&self) -> Row {
        let mut row = self.fresh_effect(Kind::Reverb);
        if let Row::Effect(slot) = &mut row {
            slot.wet = 1.0;
            slot.bypass = false;
            if let fx::Params::Reverb(reverb) = &mut slot.params {
                reverb.dry = 0.0;
            }
        }
        row
    }

    fn swell_failed(&mut self, name: String) {
        self.agent.rendered(Err(format!("{name} would not render")));
        self.render_failed(name);
    }

    pub(super) fn land_swell(&mut self, name: String, at: usize, joins: bool, start: i32, length: i32, bytes: Option<Vec<u8>>) {
        let Some(mut wave) = bytes.and_then(|bytes| Wave::parse(name.clone(), String::new(), &bytes).ok()) else {
            return self.swell_failed(name);
        };
        wave.path = None;
        self.pool.keep(wave, None);
        let at = at.min(self.project.tracks.len());
        let soloed = self.project.tracks.iter().any(|track| track.solo);
        let track = Track { name: name.clone(), rack: vec![self.swell_reverb()], solo: soloed, swell: true, ..Track::audio() };
        if !self.insert_track(at, track, joins) {
            return self.agent.rendered(Err(format!("{name} found no room: the song holds {TRACKS} tracks, the most it can")));
        }
        let group = self.project.group_of(at);
        if let Some(group) = group {
            self.project.tracks[group].folded = false;
        }
        self.select(at);
        let bpm = self.project.bpm;
        self.project.tracks[at].place(Clip::audio(start, length, name.clone(), name.clone()), bpm);
        self.selection.clips = vec![(at, start)];
        self.scroll_to_selected();
        self.finish_edit();
        let grouped = group.map_or_else(String::new, |group| format!(", or the rack and fader of tracks/{group}, the group it joins"));
        let heard = if soloed { ", soloed so it is heard" } else { "" };
        self.agent.rendered(Ok(format!("Swelled beats {} to {} onto tracks/{at} {name}{heard}: rendered without the master, sends{grouped}, through a Reverb row at 100% wet and dry 0. Trim its clip, shape its rack, then print it", beats(start), beats(start + length))));
    }

    pub(super) fn start_print(&mut self, track: usize) -> bool {
        let Some((start, end)) = self.swell_span(track) else {
            return false;
        };
        if self.playing {
            self.stop();
        }
        let Some(export) = audio::Export::start(&Self::flattened_project(&self.project, track), &self.pool.waves, (start, end), audio::Tail::Rings) else {
            return false;
        };
        let name = self.project.tracks[track].name.clone();
        let title = format!("{PRINTING} · {}", spanned(end - start).to_uppercase());
        self.disk.exporting = Some(Exporting { rendering: Rendering::Sound(Bound::Print { track, start, end }, export), name, title, age: 0.0 });
        true
    }

    fn swell_clip(&mut self, label: String, wave: Wave, at: i32) -> Option<Clip> {
        if wave.frames() == 0 || at <= 0 {
            return None;
        }
        let seconds = wave.frames() as f64 / wave.rate;
        let tick_seconds = 60.0 / (self.project.bpm * f64::from(TICKS_PER_BEAT));
        let reach = (seconds / tick_seconds - TICK_EPSILON).ceil().max(1.0) as i32;
        let start = (at - reach).max(0);
        let mut clip = Clip::audio(start, at - start, label, wave.name.clone());
        if let Some(file) = &mut clip.file {
            file.head = seconds - f64::from(at - start) * tick_seconds;
            if at < reach {
                file.fades = Fades { rise: Some(Fade { from: file.head, to: file.head + Span::RAMP, bend: 0.0 }), fall: None };
            }
        }
        self.pool.keep(wave, None);
        Some(clip)
    }

    pub(super) fn land_print(&mut self, track: usize, start: i32, end: i32, bytes: Option<Vec<u8>>) {
        let Some(original) = self.project.tracks.get(track).filter(|owner| owner.swell).cloned() else {
            return self.agent.rendered(Err(format!("tracks/{track} stopped being a swell track while it rendered")));
        };
        let Some(rendered) = bytes.and_then(|bytes| Wave::parse(self.pool.fresh_name(&format!("{} {PRINTED}", original.name)), String::new(), &bytes).ok()) else {
            return self.swell_failed(original.name);
        };
        let bpm = self.project.bpm;
        let cut = Transport { beat: beats(start), frame: 0, frames_per_beat: audio::frames_per_beat(rendered.rate, bpm) }.frame_of(beats(end));
        let swell = turned(rendered, cut);
        let seconds = swell.seconds();
        let clip = self.swell_clip(original.name.clone(), swell, start);
        let story = match &clip {
            Some(clip) if clip.file.as_ref().is_some_and(|file| file.fades.rise.is_some()) => format!("{seconds:.2} s of reversed tail, cut to start at beat 0 with a fade-in of {} ms, ending at beat {}", Span::RAMP * 1000.0, beats(start)),
            Some(_) => format!("{seconds:.2} s of reversed tail ending at beat {}", beats(start)),
            None if start == 0 => String::from("no clip, since its first clip starts at beat 0 and the swell has no room before it"),
            None => format!("no clip, since its tail after beat {} stays below -60 dB", beats(end)),
        };
        let name = original.name.clone();
        self.project.tracks[track] = Track { name: original.name, brief: original.brief, solo: original.solo, mute: original.mute, gain: original.gain, delay_ms: original.delay_ms, sends: original.sends, clips: clip.into_iter().collect(), automation: mix_lanes(&original.automation), inside: original.inside, ..Track::audio() };
        if let Some(generator) = self.generators.get_mut(track) {
            *generator = Default::default();
        }
        self.select(track);
        self.show(None);
        self.selection.clips = self.project.tracks[track].clips.iter().map(|clip| (track, clip.start)).collect();
        self.finish_edit();
        self.agent.rendered(Ok(format!("Printed tracks/{track} {name}: {story}; its rack and swell mark are gone")));
    }
}
