use super::*;
use crate::audio::Position;
use crate::project::{LEAST_BPM, MOST_BPM};

pub(super) const TEMPO_FINE_STEPS_PER_BPM: f64 = 100.0;

#[derive(Clone, PartialEq)]
pub(super) struct Latch {
    pub(super) chord: Chord,
    pub(super) tracks: Vec<usize>,
}

pub(super) struct Takes(Vec<(String, Take)>);

fn hears(project: &Project, track: usize, source: usize) -> bool {
    track == source || project.fed_by(track) & (1 << source) != 0
}

impl Takes {
    fn opened(project: &Project, track: usize, at: Position, held: Vec<u8>) -> Takes {
        let owner = &project.tracks[track];
        Takes(if owner.generates() { vec![(owner.id.clone(), Take::new(at, held))] } else { Vec::new() })
    }

    fn of(&self, id: &str) -> Option<&Take> {
        self.0.iter().find(|(owner, _)| owner == id).map(|(_, take)| take)
    }

    pub(super) fn strike(&mut self, project: &Project, track: usize, source: usize, at: Position, range: Option<(f64, f64)>, pitch: u8) {
        let Some(owner) = project.tracks.get(track).filter(|owner| owner.generates() && hears(project, track, source)) else {
            return;
        };
        let index = self.0.iter().position(|(id, _)| *id == owner.id).unwrap_or_else(|| {
            self.0.push((owner.id.clone(), Take::new(at, std::iter::empty())));
            self.0.len() - 1
        });
        self.0[index].1.note_on(at, range, pitch);
    }

    pub(super) fn lift(&mut self, project: &Project, source: usize, at: Position, range: Option<(f64, f64)>, pitch: u8) {
        for (id, take) in &mut self.0 {
            if project.track_by_id(id).is_some_and(|track| hears(project, track, source)) {
                take.note_off(at, range, pitch);
            }
        }
    }

    fn settle(&mut self, project: &Project) {
        self.0.retain(|(id, _)| project.track_by_id(id).is_some_and(|track| project.tracks[track].generates()));
    }
}

#[derive(Clone, Copy)]
pub(super) struct TempoDrag {
    pub(super) origin_y: i32,
    pub(super) origin: f64,
    pub(super) y: i32,
}

impl App {
    pub(super) fn scale_tempo(&mut self, ratio: f64) -> bool {
        let bpm = ((self.project.bpm * ratio * TEMPO_FINE_STEPS_PER_BPM).round() / TEMPO_FINE_STEPS_PER_BPM).clamp(LEAST_BPM, MOST_BPM);
        let changed = bpm != self.project.bpm;
        self.project.bpm = bpm;
        changed
    }

    pub fn audio_started(&mut self, sample_rate: f64, max_frames: usize, frames: u32) -> Renderer {
        let (audio, renderer) = Audio::open(sample_rate, max_frames, Seer::spawn());
        self.settings.buffer = frames;
        self.audio = Some(audio);
        self.install_audio();
        renderer
    }

    pub fn audio_stopped(&mut self) {
        let taken = self.live.takes.is_some();
        self.print_take();
        self.audio = None;
        self.live.sounding.clear();
        self.roll_note = None;
        self.stop();
        if taken {
            self.finish_edit();
        }
    }

    pub fn tick(&mut self, seconds: f32) -> bool {
        self.gesture = self.gesture.map(|(step, rest)| (step, rest - seconds)).filter(|(_, rest)| *rest > 0.0);
        let served = self.serve_calls();
        self.tick_listen();
        let exporting = self.tick_export(seconds) | self.tick_ducks();
        let (insert, output) = (self.watched_insert(), self.heard());
        let meters = self.audio.as_mut().is_some_and(|audio| {
            audio.aim(Scope::Insert, insert);
            audio.aim(Scope::Output, output);
            audio.tick(seconds)
        }) | self.tick_deepest(seconds);
        let halted = self.tick_fuse() | self.tick_end();
        let playing = self.playing;
        let curving = self.audio.as_ref().is_some_and(Audio::curving);
        if self.audio.as_mut().is_some_and(|audio| audio.settled(playing)) {
            self.sync_audio();
        }
        if self.playing {
            self.playhead = self.audio.as_ref().map_or(self.playhead, |audio| audio.position().beat);
            if self.settings.follow {
                self.follow_playhead();
            }
        }
        let closed = self.close_refused_list();
        if closed {
            self.finish_edit();
        }
        let panned = self.throttle_pan(f64::from(seconds)) | self.throttle_wave_pan(f64::from(seconds)) | self.hold_cut(seconds) | self.disk.linger_saved(seconds) | self.linger_copied(seconds) | (self.roll_shown() && self.roll.tick(seconds)) | self.pool.tick_audition(seconds);
        let blinked = self.typed_mut().fold(false, |blinked, typed| typed.tick(seconds) | blinked);
        if self.small() {
            self.bounce(seconds);
            return true;
        }
        meters || halted || closed || self.playing || panned || blinked || self.pool.audition.is_some() || self.lfo_shown() || exporting || served || curving
    }

    pub(super) fn typed_mut(&mut self) -> impl Iterator<Item = &mut Typed> {
        let typed = [self.face.typed_mut(), self.lfo_face.typed_mut(), self.wave_face.typed_mut(), self.rack.typed_mut(), self.rename.as_mut().map(|rename| &mut rename.text), self.settings.port_typing.as_mut()];
        typed.into_iter().flatten().chain(self.parallel.typed_mut()).chain(self.browser.typed_mut())
    }

    fn lfo_shown(&self) -> bool {
        if self.audio.is_none() {
            return false;
        }
        let owners = self.project.tracks.iter().map(|track| &track.automation).chain(self.project.returns().map(|ret| &ret.automation));
        let gain_waved = owners.into_iter().any(|lanes| lanes.lfos.iter().any(|lfo| lfo.aim.row().is_none() && lfo.amount > 0.0) || lanes.curves.iter().any(|curve| curve.aim.row().is_none() && curve.lfo.is_some()));
        let face_waved = self.open.is_some_and(|row| {
            let lanes = self.project.automation(self.host());
            lanes.lfos.iter().any(|lfo| lfo.aim.row_or_top() == row && lfo.amount > 0.0) || lanes.curves.iter().any(|curve| curve.aim.row_or_top() == row && curve.lfo.is_some())
        });
        gain_waved || face_waved
    }

    pub(super) fn clock(&self) -> String {
        let seconds = (self.playhead * 60.0 / self.project.bpm.max(1.0)) as i64;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }

    pub(super) fn follow_playhead(&mut self) {
        if self.width == 0 {
            return;
        }
        let lane = self.lane(self.track_tile(0));
        let x = lane.x_of_beat(self.playhead);
        if x < lane.rect.x || x >= self.width {
            self.timeline.grid_scroll = ((self.playhead * self.timeline.beat_w) as i32).clamp(0, self.max_grid_scroll());
        }
    }

    pub(super) fn rewind(&mut self) {
        self.mark_start(0);
        self.timeline.grid_scroll = 0;
    }

    pub(super) fn step_playhead(&mut self, key: Key, shift: bool) -> bool {
        if self.roll_shown() {
            return false;
        }
        let step = if shift { self.timeline.grid_step() } else { TICKS_PER_BAR };
        let from = if self.playing { ticks(self.playhead) } else { self.play_from };
        let tick = match key {
            Key::Right => grid::line_after(grid::line_below(from, step), step).min(grid::last_before(self.project.limit(), step)),
            Key::Left => grid::line_below(from - 1, step).max(0),
            _ => return false,
        };
        self.place_playhead(tick);
        self.follow_playhead();
        true
    }

    pub(super) fn play(&mut self) {
        let from = beats(self.play_from);
        let range = self.loop_beats();
        if let (Some(takes), Some(at)) = (self.live.takes.as_mut(), self.audio.as_ref().map(Audio::position)) {
            for (_, take) in &mut takes.0 {
                take.seek(at, range, from);
            }
        }
        self.playing = true;
        self.tripped = None;
        self.playhead = from;
        if !self.grips.is_empty() {
            self.grips.clear();
            self.sync_audio();
        }
        if let Some(audio) = &mut self.audio {
            audio.play(from);
        }
    }

    pub(super) fn record(&mut self) {
        if self.live.takes.is_some() {
            self.print_take();
            return;
        }
        if !self.playing {
            self.play();
        }
        let track = self.selection.track;
        let mut held: Vec<u8> = self.live.keys.iter().map(|note| (note.track, note.pitch)).chain(self.live.sounding.iter().copied()).filter(|&(source, _)| hears(&self.project, track, source)).map(|(_, pitch)| pitch).collect();
        held.sort_unstable();
        held.dedup();
        self.live.takes = self.audio.as_ref().map(|audio| Takes::opened(&self.project, track, audio.position(), held));
    }

    pub(super) fn take_track(&self) -> Option<usize> {
        self.live.takes.as_ref()?;
        Some(self.selection.track).filter(|&track| self.project.tracks[track].generates())
    }

    pub(super) fn take_preview(&self, track: usize) -> Option<Vec<Clip>> {
        let owner = self.project.tracks.get(track).filter(|owner| owner.generates())?;
        let take = self.live.takes.as_ref()?.of(&owner.id)?;
        let audio = self.audio.as_ref()?;
        Some(record::lay(&owner.clips, &take.preview(audio.position(), self.loop_beats()), self.timeline.snap.beats(), self.project.limit()))
    }

    pub(super) fn settle_take(&mut self) {
        if let Some(takes) = &mut self.live.takes {
            takes.settle(&self.project);
        }
    }

    pub(super) fn under_playhead(&self) -> Option<Sounding> {
        if !self.playing || self.monitored.is_some() {
            return None;
        }
        self.project.tracks[self.selection.track].sounding(self.playhead)
    }

    pub(super) fn print_take(&mut self) {
        let (Some(takes), Some(at)) = (self.live.takes.take(), self.audio.as_ref().map(Audio::position)) else {
            return;
        };
        let (range, grid, limit) = (self.loop_beats(), self.timeline.snap.beats(), self.project.limit());
        for (id, take) in takes.0 {
            let notes = take.close(at, range);
            let Some(track) = self.project.track_by_id(&id).filter(|&track| self.project.tracks[track].generates() && !notes.is_empty()) else {
                continue;
            };
            let track = &mut self.project.tracks[track];
            track.clips = record::lay(&track.clips, &notes, grid, limit);
        }
    }

    pub(super) fn loop_beats(&self) -> Option<(f64, f64)> {
        self.wave_loop_beats().or_else(|| self.ruler.range().map(Loop::beats))
    }

    pub(super) fn stop(&mut self) {
        self.playing = false;
        self.live.latched = None;
        self.stop_audition();
        self.release_keys(|_| true);
        self.print_take();
        self.roll.silence();
        self.playhead = beats(self.play_from);
        if let Some(audio) = &self.audio {
            audio.stop();
            audio.place(self.playhead);
        }
    }

    fn tick_end(&mut self) -> bool {
        if !self.playing || !self.audio.as_ref().is_some_and(Audio::ended) {
            return false;
        }
        let taken = self.live.takes.is_some();
        self.stop();
        if taken {
            self.finish_edit();
        }
        true
    }

    pub(super) fn halt(&mut self) {
        self.play_from = 0;
        self.ruler.remember(None);
        self.stop();
    }

    pub(super) fn mark_start(&mut self, tick: i32) {
        self.play_from = tick;
        if !self.playing {
            self.playhead = beats(tick);
            if let Some(audio) = &self.audio {
                audio.place(self.playhead);
            }
        }
    }

    pub(super) fn mark_loop(&mut self) {
        if let Some(range) = self.ruler.range() {
            self.mark_start(range.start);
        }
    }

    pub(super) fn place_playhead(&mut self, tick: i32) {
        self.mark_start(tick);
        if self.playing {
            self.play();
        }
    }

    pub(super) fn marks(&self) -> Marks {
        Marks { range: self.ruler.range(), from: self.play_from }
    }

    pub(super) fn set_marks(&mut self, marks: Marks) {
        self.ruler.remember(marks.range);
        self.mark_start(marks.from);
    }

    pub(super) fn transport_fields(&self, fields: &mut Fields) {
        self.marks().spell(fields);
    }

    pub(super) fn transport_manual(fields: &mut Fields) {
        fields.push("playheadBeat", Json::from("number 0 or more, default 0: where play starts from; at or past firmEndBeat it goes to the last grid line before it"));
        fields.push("loopStartBeat", Json::from("number 0 or more: the loop's start; with loopEndBeat, play cycles between them, and the app's Export Loop and export with no span render the loop, while Export Audio and export from beat 0 to endBeat render the whole song; at or past firmEndBeat there is no loop"));
        fields.push("loopEndBeat", Json::from("number above loopStartBeat: the loop's end, pulled back to firmEndBeat past it; both left out for no loop, and with one alone or this not above loopStartBeat there is none"));
    }

    pub(super) fn transport_from_json(&mut self, json: &Json) {
        let marks = self.within_end(Marks::read(json));
        self.ruler.remember(marks.range);
        self.place_playhead(marks.from);
    }

    pub(super) fn settle_marks(&mut self) {
        let marks = self.within_end(self.marks());
        if marks != self.marks() {
            self.set_marks(marks);
        }
    }

    pub(super) fn within_end(&self, marks: Marks) -> Marks {
        self.project.firm_end.map_or(marks, |end| marks.trimmed(end, self.timeline.grid_step()))
    }

    pub(super) fn firm_down(&mut self, x: i32, y: i32) -> bool {
        self.ruler.firm_down(self.marks());
        self.firm_moved(x, y);
        true
    }

    pub(super) fn firm_moved(&mut self, x: i32, y: i32) -> bool {
        let lifted = self.ruler.firm_moved(self.ruler_zone(), y);
        self.firm_to(x) | lifted
    }

    fn firm_to(&mut self, x: i32) -> bool {
        let Some(held) = self.ruler.firm_held() else {
            return false;
        };
        let lane = self.ruler_lane();
        let x = x.clamp(lane.rect.x, lane.rect.x + lane.rect.w - 1);
        let end = lane.cell_end(lane.floored(x).max(0)).max(self.project.reach()).min(LONGEST_TICKS);
        if self.project.firm_end == Some(end) {
            return false;
        }
        self.project.firm_end = Some(end);
        let marks = held.trimmed(end, lane.snap);
        if marks != self.marks() {
            self.set_marks(marks);
        }
        true
    }

    pub(super) fn firm_up(&mut self) -> bool {
        let Some((held, lifted)) = self.ruler.firm_up() else {
            return false;
        };
        if lifted {
            self.project.firm_end = None;
            self.set_marks(held);
        }
        self.settle_grid_scroll();
        true
    }

    pub(super) fn install_audio(&mut self) {
        self.live.install();
        self.roll_note = None;
        let range = self.loop_beats();
        let solos = self.solos();
        let preview = self.preview_gain();
        let grips = self.gripped();
        if let Some(audio) = &mut self.audio {
            audio.grip(grips);
            audio.install(&self.project, self.soloed, &solos, &self.pool.waves);
            audio.set_loop(range);
            audio.set_end(self.project.firm_end.map(beats));
            audio.place(self.playhead);
            audio.preview_gain(preview);
        }
    }

    pub(super) fn chord_tracks(&self) -> Vec<usize> {
        let picked = self.selection.picked_tracks();
        if self.live.sounding.is_empty() || picked.iter().any(|&track| self.project.tracks[track].generates()) {
            return picked;
        }
        let mut sounding: Vec<usize> = self.live.sounding.iter().map(|(track, _)| *track).collect();
        sounding.sort_unstable();
        sounding.dedup();
        sounding
    }

    pub(super) fn sync_audio(&mut self) {
        self.project.identify();
        for (track, generator) in self.generators.iter_mut().enumerate() {
            if let Some(solo) = generator.core
                && !self.project.tracks.get(track).is_some_and(|owner| owner.rack.get(solo.row).is_some_and(Row::is_core))
            {
                generator.core = None;
            }
        }
        let solos = self.solos();
        let range = self.loop_beats();
        self.hold_touch();
        self.settle_grips();
        let grips = self.gripped();
        if let Some(audio) = &mut self.audio {
            audio.reclaim();
            audio.grip(grips);
            audio.sync(&self.project, self.soloed, &solos, &self.pool.waves);
            audio.set_loop(range);
            audio.set_end(self.project.firm_end.map(beats));
        }
        self.sync_notes();
    }

    pub(super) fn sync_notes(&mut self) {
        let roll_note = self.edited_clip().map(|(track, _)| track).zip(self.roll.sounding());
        let range = self.loop_beats();
        let held = self.view.palette_shown.then(|| self.palettes.iter().find_map(|palette| palette.playing(&self.project))).flatten().map(|chord| Latch { chord, tracks: self.chord_tracks() }).or_else(|| self.live.latched.clone());
        let Some(audio) = &mut self.audio else {
            return;
        };
        let at = audio.position();
        let notes: Vec<u8> = held.as_ref().map(|latch| self.project.chord_notes(latch.chord)).unwrap_or_default();
        let tracks = self.project.leading(held.map(|latch| latch.tracks).unwrap_or_default());
        let wanted: Vec<(usize, u8)> = tracks.iter().flat_map(|track| notes.iter().map(|note| (*track, *note))).collect();
        for (track, note) in self.live.sounding.iter().filter(|sounding| !wanted.contains(sounding)) {
            audio.note_off(*track, *note);
            if let Some(takes) = &mut self.live.takes {
                takes.lift(&self.project, *track, at, range, *note);
            }
        }
        for (track, note) in wanted.iter().filter(|wanted| !self.live.sounding.contains(wanted)) {
            audio.note_on(*track, *note, VELOCITY);
            if let Some(takes) = &mut self.live.takes {
                takes.strike(&self.project, self.selection.track, *track, at, range, *note);
            }
        }
        self.live.sounding = wanted;
        if roll_note != self.roll_note {
            if let Some((track, pitch)) = self.roll_note {
                for track in self.project.leading(vec![track]) {
                    audio.note_off(track, pitch);
                }
            }
            if let Some((track, pitch)) = roll_note {
                for track in self.project.leading(vec![track]) {
                    audio.note_on(track, pitch, VELOCITY);
                }
            }
            self.roll_note = roll_note;
        }
        if std::mem::take(&mut self.live.restrike) {
            for (track, note) in self.live.sounding.iter().copied().chain(self.live.keys.iter().map(|key| (key.track, key.pitch))) {
                audio.note_off(track, note);
                audio.note_on(track, note, VELOCITY);
            }
        }
    }

    pub(super) fn ruler_down(&mut self, x: i32, y: i32, clicks: i32) -> bool {
        if !self.before_end(x) {
            return false;
        }
        let lane = self.ruler_lane();
        let held = self.marks();
        let first = std::mem::replace(&mut self.ruler_click, (clicks < 2).then_some(held));
        let down = self.ruler.down(lane, x, y, clicks, self.project.firm_end);
        match down {
            Some(ruler::Down::Bar) => {
                if let Some(held) = first {
                    self.unclick(held);
                }
                self.mark_loop();
            }
            Some(ruler::Down::Seek(beat)) => self.place_playhead(beat),
            None => {}
        }
        down.is_some()
    }

    fn unclick(&mut self, held: Marks) {
        if let [before, last] = self.history.recent(2)
            && held.range.is_some()
            && before.marks.range == held.range
            && last.marks.range.is_none()
            && (&last.project, &last.path, last.song) == (&before.project, &before.path, before.song)
        {
            self.history.retake();
        }
        if self.history.recent(1).last().is_some_and(|last| last.marks.range == held.range) {
            self.history.mark(held.from);
        }
    }

    pub(super) fn tempo_down(&mut self, y: i32, reset: bool) -> bool {
        if reset {
            self.project.bpm = DEFAULT_BPM;
        } else {
            self.drag = Some(Drag::Tempo(TempoDrag { origin_y: y, origin: self.project.bpm, y }));
        }
        true
    }

    pub(super) fn ruler_hover(&mut self, x: i32) -> bool {
        let hit = (self.hover == Hover::Ruler && self.before_end(x)).then(|| self.ruler.hit(self.ruler_lane(), x));
        self.ruler.hover(hit)
    }

    pub(super) fn bar_hover(&mut self, x: i32) -> bool {
        let timeline = matches!(self.hover, Hover::Ruler | Hover::Tile(_) | Hover::Clip(..) | Hover::Lane(_) | Hover::Append(_)) && self.before_end(x);
        let bar = timeline.then(|| self.ruler_lane().bar_at(x) / TICKS_PER_BAR + 1);
        let changed = bar != self.bar_under;
        self.bar_under = bar;
        changed
    }
}
