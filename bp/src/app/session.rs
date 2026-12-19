use super::*;
use super::edit::Clipboard;
use super::generator::Generator;
use super::region::Covered;
use super::settings::Settings;
use super::sorry::Sorry;
use crate::project::RowId;

pub(super) fn pick_key(json: &Json) -> Option<(usize, i32)> {
    let pair = json.as_array()?;
    Some((pair.first()?.as_i64()?.try_into().ok()?, ticks(pair.get(1)?.as_f64()?)))
}

fn origins(old: &Project, new: &Project) -> Vec<Option<usize>> {
    new.tracks.iter().map(|track| old.track_by_id(&track.id)).collect()
}

type ShownFace = ((Host, usize), Row, usize, Option<usize>, Option<face::Kept>);

fn landed(origins: &[Option<usize>], track: usize) -> Option<usize> {
    origins.iter().position(|&from| from == Some(track))
}

pub(super) fn host_landed(origins: &[Option<usize>], host: Host) -> Option<Host> {
    match host {
        Host::Track(track) => landed(origins, track).map(Host::Track),
        Host::Send(_) | Host::Master => Some(host),
    }
}

fn rebanded_aim(landed: &Project, rebanded: &[(Host, usize, Rebanded)], owner: Host, armed: automation::Armed) -> Option<automation::Armed> {
    let Some((row, moved)) = armed.aim.row().and_then(|row| rebanded.iter().find(|(host, at, _)| *host == owner && *at == row).map(|(.., moved)| (row, moved))) else {
        return Some(armed);
    };
    let entry = landed.rack(owner).get(row)?;
    armed.aim.rebanded(entry, moved).map(|aim| automation::Armed { aim, ..armed })
}

pub(super) fn armed_landed(landed: &Project, rebanded: &[(Host, usize, Rebanded)], rows: &[Option<usize>], owner: Host, mut armed: automation::Armed) -> Option<automation::Armed> {
    armed.aim.remap(&|row| rows.get(row).copied().flatten()).then(|| rebanded_aim(landed, rebanded, owner, armed))?
}

fn followed(generator: Generator, rows: &[Option<usize>], armed: impl FnOnce(automation::Armed) -> Option<automation::Armed>) -> Generator {
    let lands = |row: usize| rows.get(row).copied().flatten();
    Generator { core: generator.core.and_then(|solo| lands(solo.row).map(|row| CoreSolo { row, ..solo })), open: generator.open.and_then(lands), armed: generator.armed.and_then(armed) }
}

fn same_row(was: RowId, now: RowId) -> bool {
    !was.is_none() && was.same(now)
}

pub(super) fn landings(old: &[Row], new: &[Row]) -> Vec<Option<usize>> {
    old.iter().map(|was| new.iter().position(|now| same_row(was.id(), now.id()))).collect()
}

impl App {
    pub fn new() -> App {
        let project = Project::new();
        let history = History::new(&project, None, 0, Marks::default());
        App {
            width: 0,
            height: 0,
            fresh: project.without_ids(),
            project,
            history,
            gesture: None,
            defaults: Vec::new(),
            palettes: std::array::from_fn(Palette::new),
            face: Face::new().keyed(),
            lfo_face: Face::new(),

            rack: Rack::new(rack_w(), rack::SHOWN),
            parallel: parallel::Panel::new(),
            roll: Roll::new(),
            ruler: Ruler::new(),
            roll_note: None,
            open: None,
            save: None,
            stock: None,
            notice: None,
            ask: None,
            fused: None,
            tripped: None,
            picture: Picture::new(),
            tv: Tv::new(),
            lane_sketch: Sketch::new(),
            sketch_lane: None,
            sorry: Sorry::new(),
            command: false,
            requests: Vec::new(),
            disk: files::Disk::default(),
            screen: Screen::Main,
            hover: Hover::Nothing,
            bar_under: None,
            menu: None,
            fits: Vec::new(),
            settings: Settings::new(),
            wave_face: Face::new(),
            wave_view: None,
            rename: None,
            drag: None,
            reach: Default::default(),
            monitored: None,
            generators: Vec::new(),
            soloed: None,
            timeline: layout::Timeline::new(),
            selection: tracks::Selection::new(),
            live: keys::Live::new(),
            view: view::View::new(),
            audio: None,
            playing: false,
            play_from: 0,
            ruler_click: None,
            playhead: 0.0,
            shift: false,
            browser: Browser::new(),
            factory: None,
            prompted: Vec::new(),
            lanes: Lanes::new(),
            armed: None,
            armed_returns: Default::default(),
            lfo_strip: None,
            touch: None,
            grips: Vec::new(),
            ducks: ducks::Ducks::default(),
            cut_flash: None,
            clipboard: Clipboard::Empty,
            pool: pool::Pool::default(),
            agent: serve::Agent::new(),
            list: DrawList::new(),
        }
    }

    pub fn theme(&self) -> Theme {
        self.settings.theme()
    }

    pub fn buffer(&self) -> u32 {
        self.settings.buffer
    }

    pub fn folders(&self) -> Vec<String> {
        self.browser.folders()
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub fn resume(&mut self, text: &str) -> bool {
        let Some(json) = json::parse(text) else {
            return false;
        };
        let Some(project) = json.get("project").and_then(Project::from_json) else {
            return false;
        };
        self.replace_project(project, json.get("path").and_then(Json::as_str).map(String::from));
        self.transport_from_json(&json);
        self.history = History::from_json(json.get("edits")).unwrap_or_else(|| History::new(&self.project, self.disk.path.as_deref(), 0, self.marks()));
        self.disk.resume(&json, &self.history);
        self.commit();
        self.change_song(self.disk.song);
        self.pool.waves.clear();
        self.pool.origins = files::pairs(&json, "origins", "from");
        for name in self.song_names() {
            if !self.pool.origins.iter().any(|(known, _)| *known == name)
                && let Some(path) = &self.disk.path
            {
                self.pool.origins.push((name, path.clone()));
            }
        }
        self.pool.sources = files::pairs(&json, "sources", "path");
        self.pool.prints = files::prints(&json);
        let preview = self.settings.preview;
        self.settings.resume(&json);
        if self.settings.preview != preview && let Some(audio) = &self.audio {
            audio.preview_gain(self.preview_gain());
        }
        self.settle_server();
        self.selection.resume(&json);
        self.selection.track_picks = items(Some(&json), "picked_tracks").iter().filter_map(Json::as_i64).map(|track| track.max(0) as usize).collect();
        self.selection.settle(self.project.tracks.len());
        self.generators = items(Some(&json), "generators").iter().map(Generator::from_json).collect();
        self.defaults = items(Some(&json), "defaults").iter().filter_map(Row::from_json).filter(Row::is_effect).map(Row::unnamed).collect();
        settle_chains(&mut self.defaults);
        self.soloed = index(Some(&json), "send_solo", SEND_COUNT);
        self.open = json.get("open").and_then(Json::as_i64).map(|index| index.max(0) as usize);
        self.view.resume(&json);
        self.timeline.resume(&json);
        self.live.resume(&json);
        let paths = |key: &str| items(Some(&json), key).iter().filter_map(Json::as_str).map(String::from).collect::<Vec<String>>();
        self.browser.resume(paths("folders"), paths("unfolded"), paths("arranged"));
        self.disk.recent = paths("recent");
        self.disk.recall();
        self.refresh();
        self.reread();
        self.recover_missing();
        self.roll.remember(number(Some(&json), "roll_zoom", f64::from(roll::ZOOM_DEFAULT)) as i32, flag(Some(&json), "roll_big", false), flag(Some(&json), "roll_guide", false), flag(Some(&json), "roll_in_key", false), flag(Some(&json), "roll_fold", false), flag(Some(&json), "roll_preview", true), number(Some(&json), "roll_time", f64::from(roll::TIME_MIN)) as f32);
        self.selection.clips = items(Some(&json), "picked").iter().filter_map(pick_key).collect();
        self.selection.paste_point = json.get("paste_point").and_then(pick_key).filter(|(track, _)| *track < self.project.tracks.len());
        self.drop_lost_picks();
        self.settle_roll();
        self.sync_audio();
        true
    }

    pub fn begin(&mut self, path: String, text: Option<&str>) {
        let json = text.and_then(json::parse);
        let mut project = Project::new();
        self.next_song();
        if let Some(json) = &json
            && let Some(Document::Project(kept)) = Document::from_json(json)
        {
            self.adopt_pool(json.get("waves"), &path);
            project = kept;
        }
        self.start(project);
        self.recover_missing();
    }

    pub(super) fn start(&mut self, project: Project) {
        let untouched = self.pristine() && self.history.every().nth(1).is_none();
        self.fresh = project.without_ids();
        self.replace_project(project, None);
        if untouched {
            self.history = History::new(&self.project, None, self.disk.song, self.marks());
        }
        self.commit();
        self.remember();
    }

    pub(super) fn pristine(&self) -> bool {
        self.disk.path.is_none() && self.project.without_ids() == self.fresh
    }

    pub(super) fn commit(&mut self) {
        self.project.identify();
        self.history.commit(&self.project, self.disk.path.as_deref(), self.disk.song, self.marks());
    }

    pub(super) fn commit_gesture(&mut self, rest: f32) {
        let ours = self.gesture.is_some_and(|(step, _)| step == self.history.changes());
        if ours && self.history.recent(1).last().is_some_and(|last| last.project != self.project || last.marks.range != self.ruler.range()) {
            self.history.retake();
        }
        let before = self.history.changes();
        self.commit();
        if self.history.changes() != before {
            self.gesture = Some((self.history.changes(), rest));
        }
    }

    pub(super) fn session(&mut self) -> Json {
        let mut fields = Fields::new();
        let document = self.project.to_json();
        let (edits, edit_names) = self.edits_spelled();
        let (versions, version_names) = self.disk.versions_spelled();
        let versions = (!self.disk.versions.is_empty()).then_some(versions);
        let mut names = Vec::new();
        wave_names(&document, &mut names);
        for name in edit_names.into_iter().chain(version_names) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        fields.push("project", document);
        if let Some(path) = &self.disk.path {
            fields.push("path", Json::String(path.clone()));
        }
        fields.list("recent", self.disk.recent.iter().cloned().map(Json::String).collect());
        if let Some(versions) = versions {
            fields.push("versions", Json::Raw(versions));
        }
        fields.push("edits", Json::Raw(edits));
        fields.list("origins", files::spell_pairs(names.iter().filter_map(|name| self.pool.origins.iter().find(|(known, _)| known == name)), "from"));
        fields.list("sources", files::spell_pairs(names.iter().filter_map(|name| self.pool.sources.iter().find(|(known, _)| known == name)), "path"));
        fields.list("prints", files::spell_prints(&self.pool.named_prints(&names)));
        fields.list("shelved", self.disk.shelved());
        self.settings.session(&mut fields);
        self.selection.session(&mut fields);
        fields.list("picked_tracks", self.selection.track_picks.iter().map(|track| Json::Number(*track as f64)).collect());
        if self.generators.iter().any(|generator| *generator != Generator::default()) {
            fields.push("generators", Json::Array(self.generators.iter().map(Generator::to_json).collect()));
        }
        fields.list("defaults", self.defaults.iter().map(|row| row.renumbered(|_| None).to_json()).collect());
        if let Some(send) = self.soloed {
            fields.push("send_solo", Json::Number(send as f64));
        }
        if let Some(open) = self.open.filter(|_| self.monitored.is_none()) {
            fields.push("open", Json::Number(open as f64));
        }
        self.view.session(&mut fields);
        self.timeline.session(&mut fields);
        self.transport_fields(&mut fields);
        self.live.session(&mut fields);
        if !self.browser.is_empty() {
            fields.push("folders", Json::Array(self.browser.folders().into_iter().map(Json::String).collect()));
        }
        fields.list("unfolded", self.browser.unfolded().into_iter().map(Json::String).collect());
        fields.list("arranged", self.browser.arranged().iter().cloned().map(Json::String).collect());
        fields.number("roll_zoom", f64::from(self.roll.zoom()), f64::from(roll::ZOOM_DEFAULT));
        fields.flag("roll_big", self.roll.big(), false);
        fields.flag("roll_guide", self.roll.guide(), false);
        fields.flag("roll_in_key", self.roll.in_key(), false);
        fields.flag("roll_fold", self.roll.fold(), false);
        fields.flag("roll_preview", self.roll.preview(), true);
        fields.number("roll_time", f64::from(self.roll.time()), f64::from(roll::TIME_MIN));
        fields.list("picked", self.selection.clips.iter().map(|&(track, start)| Json::Array(vec![Json::Number(track as f64), Json::Number(beats(start))])).collect());
        if let Some((track, tick)) = self.selection.paste_point {
            fields.push("paste_point", Json::Array(vec![Json::Number(track as f64), Json::Number(beats(tick))]));
        }
        fields.into_json()
    }

    pub(super) fn remember(&mut self) {
        self.stow_made();
        self.disk.prune(&self.history);
        let json = self.session().write();
        if json != self.disk.remembered {
            self.disk.remembered = json.clone();
            self.requests.push(Request::Remember { json });
        }
    }

    pub fn not_remembered(&mut self) {
        self.disk.remembered.clear();
        self.not_saved();
    }

    pub(super) fn restore(&mut self, step: Step) {
        self.release_grips();
        if step.song != self.disk.song {
            self.turn_to(step.song, step.project, step.path, step.marks);
            return;
        }
        if step.marks.range != self.ruler.range() {
            self.set_marks(step.marks);
        }
        self.follow_project(step.project, &[]);
    }

    pub(super) fn follow_project(&mut self, project: Project, rebanded: &[(Host, usize, Rebanded)]) -> Vec<usize> {
        let (held, shown) = (self.held_strip(), self.shown_face());
        let origins = self.carry_tracks(&project);
        let track = landed(&origins, self.selection.track);
        let lost = self.monitored.is_none() && track.is_none();
        let held = held.and_then(|(owner, armed)| {
            let at = host_landed(&origins, owner)?;
            armed_landed(&project, rebanded, &landings(self.project.rack(owner), project.rack(at)), at, armed).map(|armed| (at, armed))
        });
        let picked = self.follow_rows(&project, &origins, rebanded);
        self.follow_grips(&project, &origins, rebanded);
        self.settle_project(project, track, held, shown);
        if lost {
            self.armed = self.generator(self.selection.track).armed;
            self.arrive();
            self.settle_armed();
        }
        picked
    }

    fn follow_rows(&mut self, landed: &Project, origins: &[Option<usize>], rebanded: &[(Host, usize, Rebanded)]) -> Vec<usize> {
        let rows = |owner: Host, at: Host| landings(self.project.rack(owner), landed.rack(at));
        let generators = origins.iter().enumerate().map(|(at, from)| from.map_or_else(Generator::default, |from| {
            let at = Host::Track(at);
            let rows = rows(Host::Track(from), at);
            followed(self.generator(from), &rows, |armed| armed_landed(landed, rebanded, &rows, at, armed))
        })).collect();
        let returns = std::array::from_fn(|send| {
            let owner = if send < SEND_COUNT { Host::Send(send) } else { Host::Master };
            self.armed_returns[send].clone().and_then(|armed| armed_landed(landed, rebanded, &rows(owner, owner), owner, armed))
        });
        let shown = self.host();
        let (open, armed, picked) = match host_landed(origins, shown) {
            Some(at) => {
                let rows = rows(shown, at);
                let lands = |row: usize| rows.get(row).copied().flatten();
                let mut picked: Vec<usize> = self.picks().into_iter().filter_map(lands).collect();
                picked.sort_unstable();
                picked.dedup();
                (self.open.and_then(lands), self.armed.clone().and_then(|armed| armed_landed(landed, rebanded, &rows, at, armed)), picked)
            }
            None => (self.open, self.armed.clone(), Vec::new()),
        };
        (self.generators, self.armed_returns, self.open, self.armed) = (generators, returns, open, armed);
        picked
    }

    fn carry_tracks(&mut self, project: &Project) -> Vec<Option<usize>> {
        let (song, origins) = (self.disk.song, origins(&self.project, project));
        for (index, track) in self.project.tracks.iter().enumerate().filter(|(index, _)| !origins.contains(&Some(*index))) {
            self.clipboard.lose(song, index, &track.id);
        }
        self.renumber(|track| landed(&origins, track));
        self.clipboard.find(song, |gone| project.track_by_id(gone).filter(|&at| origins[at].is_none()));
        origins
    }

    pub(super) fn turn_to(&mut self, song: u64, project: Project, path: Option<String>, marks: Marks) {
        if song == self.disk.song {
            self.carry_tracks(&project);
        }
        self.change_song(song);
        self.replace_project(project, path);
        self.set_marks(marks);
        self.reread();
        self.recover_missing();
    }

    fn settle_project(&mut self, project: Project, track: Option<usize>, held: Option<(Host, automation::Armed)>, shown: Option<ShownFace>) {
        self.project = project;
        self.selection.track = track.unwrap_or(self.selection.track);
        self.selection.settle(self.project.tracks.len());
        self.drop_lost_picks();
        self.settle_armed();
        self.show(self.open);
        if let Some((at, was, page, band, kept)) = shown
            && let Some((here, now)) = self.shown().map(|here @ (host, row)| (here, self.project.rack(host)[row]))
            && same_row(was.id(), now.id())
            && was.label() == now.label()
        {
            self.face.turn(page);
            self.picture.band = band;
            if let Some(kept) = kept {
                let kept = if here == at && now == was { kept } else { kept.without_list() };
                self.displayed(here.0, here.1).faced().keep(&mut self.face, kept);
            }
        }
        self.regain_strip(held);
        self.settle_take();
    }

    fn close_track_menu(&mut self) {
        self.menu.take_if(|menu| matches!(menu, Menu::Add(_) | Menu::Follow(_)));
    }

    fn shown_face(&self) -> Option<ShownFace> {
        self.shown().map(|at @ (host, row)| (at, self.project.rack(host)[row], self.face.page(), self.picture.band, self.face.kept()))
    }

    pub(super) fn drop_lost_picks(&mut self) {
        self.selection.clips.retain(|(track, start)| self.project.tracks.get(*track).is_some_and(|owner| owner.clips.iter().any(|clip| clip.start == *start)));
        let count = self.project.tracks.len();
        if let Some(region) = &mut self.selection.region {
            region.covers.retain(|covered| match covered {
                Covered::Track(track) => *track < count,
                Covered::Curve(host, _) => host.track().is_none_or(|track| track < count),
            });
        }
        self.selection.region.take_if(|region| region.covers.is_empty());
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some() || self.wave_face.dragging() || self.face.dragging() || self.lfo_face.dragging() || self.picture.dragging() || self.tv.dragging() || self.lane_sketch.dragging() || self.rack.dragging() || self.parallel.dragging() || self.roll.dragging() || self.ruler.dragging() || self.active_palette().is_some() || self.browser.dragging() || self.lanes.dragging()
    }

    pub(super) fn by_travel(&self) -> bool {
        let held = match &self.drag {
            Some(Drag::Contrast(_) | Drag::ScreenZoom(_) | Drag::Preview(_) | Drag::ScrollStep(_) | Drag::Buffer(_) | Drag::Tempo(_) | Drag::Zoom(_) | Drag::ZoomAt(_) | Drag::Pan(_) | Drag::Volume(_) | Drag::Delay(_) | Drag::Master(_) | Drag::Trim(_) | Drag::Send(_) | Drag::WaveZoom(_) | Drag::WaveZoomAt(_)) => true,
            Some(Drag::Auto { drag, .. }) => matches!(drag, automation::AutoDrag::Bend { .. }),
            Some(Drag::Span(drag)) => drag.part == wave::SpanPart::Level,
            Some(Drag::Fade(drag)) => matches!(drag, wave::FadeDrag::Bend { .. }),
            Some(Drag::Track(_) | Drag::Clip(_) | Drag::Chord(_) | Drag::Ghost(_) | Drag::Marquee(_) | Drag::Region(_) | Drag::TrackMarquee(_) | Drag::Head | Drag::Select(_) | Drag::Ceiling(_)) | None => false,
        };
        held || self.face.dragging() || self.lfo_face.dragging() || self.wave_face.dragging() || self.lane_sketch.by_travel() || self.tv.by_travel() || self.picture.by_travel(self.command, self.shift) || self.parallel.by_travel(self.command, self.shift) || self.rack.by_travel() || self.roll.by_travel()
    }

    pub(super) fn replace_project(&mut self, project: Project, path: Option<String>) {
        self.project = project;
        self.disk.replace(path);
        self.agent.replace();
        self.timeline.replace();
        self.selection.replace();
        self.rename = None;
        self.close_track_menu();
        self.armed = None;
        self.armed_returns = Default::default();
        self.drag = None;
        self.wave_view = None;
        self.lfo_face.close();
        self.lfo_strip = None;
        self.release_grips();
        self.monitored = None;
        self.generators.clear();
        self.soloed = None;
        self.show(None);
        if let Some(audio) = &mut self.audio {
            audio.clear_clip();
        }
        self.install_audio();
        self.halt();
    }
}
