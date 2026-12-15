use super::*;
use super::files::{Bound, Exporting, Rendering, mix_lanes, spanned, trimmed};
use crate::arp::Transport;

const SWELL: &str = "SWELL";
const SWELLING: &str = "SWELLING";
const SWELLED: &str = "swell";
const SILENT: &str = "SILENT";
const TICK_EPSILON: f64 = 1e-6;
const CAP_EPSILON: f64 = 1e-2;

fn turned(wave: Wave, cut: i64) -> Wave {
    let wave = trimmed(wave, 0);
    let channels = wave.channels.max(1);
    let from = usize::try_from(cut).unwrap_or(0).min(wave.frames());
    let Wave { name, rate, depth, samples, .. } = wave;
    let samples = samples[from * channels..].chunks_exact(channels).rev().flatten().copied().collect();
    Wave::sound(name, rate, channels, depth, samples)
}

impl App {
    pub(super) fn swell_offered(&self) -> bool {
        self.swell_target().is_some()
    }

    pub(super) fn swell_target(&self) -> Option<(usize, usize)> {
        let &[(track, start)] = self.selection.clips.as_slice() else {
            return None;
        };
        let index = self.project.tracks.get(track)?.clips.iter().position(|clip| clip.start == start)?;
        self.swell_refusal(track, index).is_none().then_some((track, index))
    }

    pub(super) fn swell_refusal(&self, track: usize, index: usize) -> Option<String> {
        let owner = &self.project.tracks[track];
        if !owner.audio && owner.clips.len() > 1 {
            return Some(format!("tracks/{track} {} is a MIDI track holding other clips; swell turns its track into audio, so the clip must be alone on it", owner.name));
        }
        let start = owner.clips[index].start;
        if self.swell_floor(track, index) < start {
            return None;
        }
        Some(if start == 0 { format!("tracks/{track}/clips/{index} starts at beat 0, leaving its swell no room before it") } else { format!("tracks/{track}/clips/{index} has a clip before it reaching its start, leaving its swell no room before it") })
    }

    fn swell_floor(&self, track: usize, index: usize) -> i32 {
        let clips = &self.project.tracks[track].clips;
        let start = clips[index].start;
        clips.iter().enumerate().filter(|&(other, clip)| other != index && clip.start < start).map(|(_, clip)| clip.end()).max().unwrap_or(0)
    }

    pub(super) fn start_swell(&mut self) -> bool {
        self.swell_target().is_some_and(|(track, index)| self.swell_at(track, index))
    }

    pub(super) fn swell_at(&mut self, track: usize, index: usize) -> bool {
        if self.playing {
            self.stop();
        }
        let clip = self.project.tracks[track].clips[index].clone();
        let (start, end) = (clip.start, clip.end());
        let Some(export) = audio::Export::start(&self.swelled_project(track, clip), &self.pool.waves, self.analyses(), (start, end), audio::Tail::Swell) else {
            return false;
        };
        let name = self.project.tracks[track].name.clone();
        let title = format!("{SWELLING} · {}", spanned(end - start).to_uppercase());
        self.disk.exporting = Some(Exporting { rendering: Rendering::Sound(Bound::Swell { track, start, end }, export), name, title, age: 0.0 });
        true
    }

    fn swelled_project(&self, track: usize, clip: Clip) -> Project {
        let mut alone = self.project.clone();
        let owner = &mut alone.tracks[track];
        owner.clips = vec![clip];
        owner.follows = None;
        Self::flattened_project(&alone, track)
    }

    fn swell_clip(&mut self, label: String, wave: Wave, floor: i32, at: i32) -> Option<(Clip, bool)> {
        if wave.frames() == 0 {
            return None;
        }
        let seconds = wave.frames() as f64 / wave.rate;
        let tick_seconds = 60.0 / (self.project.bpm * f64::from(TICKS_PER_BEAT));
        let reach = (seconds / tick_seconds - TICK_EPSILON).ceil().max(1.0) as i32;
        let start = (at - reach).max(floor);
        let mut clip = Clip::audio(start, at - start, label, wave.name.clone());
        if let Some(file) = &mut clip.file {
            file.head = seconds - f64::from(at - start) * tick_seconds;
            let rise = file.head.max(0.0);
            file.fades = Fades { rise: Some(Fade { from: rise, to: rise + Span::RAMP, bend: 0.0, floor: 0.0 }), fall: None };
        }
        self.pool.keep(wave, None);
        Some((clip, start > at - reach))
    }

    pub(super) fn land_swell(&mut self, track: usize, start: i32, end: i32, bytes: Option<Vec<u8>>) {
        let Some(index) = self.project.tracks.get(track).and_then(|owner| owner.clips.iter().position(|clip| clip.start == start && clip.end() == end)) else {
            return self.agent.rendered(Err(format!("tracks/{track} lost its clip at beat {} while it rendered", beats(start))));
        };
        let original = self.project.tracks[track].clone();
        let Some(rendered) = bytes.and_then(|bytes| Wave::parse(self.pool.fresh_name(&format!("{} {SWELLED}", original.name)), String::new(), &bytes).ok()) else {
            self.agent.rendered(Err(format!("{} would not render", original.name)));
            return self.render_failed(original.name);
        };
        let floor = self.swell_floor(track, index);
        let cut = Transport::through(beats(start), 0, audio::frames_per_beat(rendered.rate, self.project.bpm)).frame_of(beats(end));
        let tail = turned(rendered, cut);
        let seconds = tail.seconds();
        let capped = seconds >= audio::EXPORT_SWELL_TAIL_SECONDS - CAP_EPSILON;
        let swell = self.swell_clip(original.clips[index].label.clone(), tail, floor, start);
        let ringing = if capped { format!(", still ringing at the {} s limit", audio::EXPORT_SWELL_TAIL_SECONDS) } else { String::new() };
        let story = match &swell {
            Some((clip, true)) => format!("{seconds:.2} s of reversed tail{ringing}, cut to start at beat {} with a {} ms fade-in, ending at beat {}", beats(clip.start), Span::RAMP * 1000.0, beats(start)),
            Some((clip, false)) => format!("{seconds:.2} s of reversed tail{ringing}, from beat {} with a {} ms fade-in to beat {}", beats(clip.start), Span::RAMP * 1000.0, beats(start)),
            None => format!("no swell, since nothing rang above -60 dB after beat {}", beats(end)),
        };
        let placed = swell.as_ref().map(|(clip, _)| clip.start);
        let mixed = mix_lanes(&original.automation);
        let dropped = [(original.automation.curves.len() - mixed.curves.len(), "curve"), (original.automation.lfos.len() - mixed.lfos.len(), "LFO lane")].into_iter().filter(|(count, _)| *count > 0).map(|(count, noun)| mcp::counted(count, noun)).collect::<Vec<_>>();
        let mut kept = match original.clips.len() - 1 {
            0 => String::new(),
            others if original.rack.is_empty() => format!(", its other {} kept", mcp::counted(others, "clip")),
            others => format!(", its other {} kept, playing without that rack now", mcp::counted(others, "clip")),
        };
        if !dropped.is_empty() {
            kept.push_str(&format!("; {} on the track dropped, its gain and send lanes kept", dropped.join(" and ")));
        }
        if let Some(source) = original.follows {
            kept.push_str(&format!("; its follows {source} dropped"));
        }
        let followers: Vec<String> = self.project.tracks.iter().enumerate().filter(|(_, follower)| follower.follows == Some(track)).map(|(follower, owner)| format!("tracks/{follower} {}", owner.name)).collect();
        if !followers.is_empty() {
            kept.push_str(&format!("; {}, following it, {} no notes from it now", followers.join(", "), if followers.len() == 1 { "gets" } else { "get" }));
        }
        let mut clips = original.clips;
        clips.remove(index);
        clips.extend(swell.map(|(clip, _)| clip));
        clips.sort_by_key(|clip| clip.start);
        let name = original.name.clone();
        self.project.tracks[track] = Track { id: original.id, name: original.name, brief: original.brief, solo: original.solo, mute: original.mute, gain: original.gain, delay_ms: original.delay_ms, sends: original.sends, clips, automation: mix_lanes(&original.automation), inside: original.inside, ..Track::audio() };
        if let Some(generator) = self.generators.get_mut(track) {
            *generator = Default::default();
        }
        self.select(track);
        self.show(None);
        self.selection.clips = placed.map(|at| (track, at)).into_iter().collect();
        if placed.is_none() {
            self.notice = Some(Notice { band: SWELL, name: name.clone(), reason: SILENT });
        }
        self.finish_edit();
        self.agent.rendered(Ok(format!("Swelled tracks/{track} {name}: its clip from beat {} to {} rendered through the track and removed, leaving {story}; the track is audio now, its rack baked into the swell and cleared{kept}", beats(start), beats(end))));
    }
}
