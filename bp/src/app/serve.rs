use super::*;
use super::generator::Generator;
use sdk::dsp::ears::{BANDS, Ear, FLOOR_DB, HOP_SECONDS, Heard, amplitude_db, hop_of};
use crate::audio::{EXPORT_SAMPLE_RATE, Tail, frames_per_beat, render_span};
use crate::wav::Wav;
use std::sync::atomic::AtomicUsize;
use fx::Params;
use crate::mcp::{self, Host, Shelf};
use crate::project::{BEATS_PER_BAR, LEAST_BPM, MOST_BPM, Row, RowId, SEND_COUNT, chained};
use std::hash::{DefaultHasher, Hash, Hasher};

const REMEMBERED: usize = 4;
const PREVIEW_RATE: u32 = 22_050;
const PREVIEW_SECONDS: f64 = 30.0;
const CLIPPED_DB: f64 = 0.05;
const PINNED_DB: f64 = 6.0;
const SILENT_DB: f64 = -60.0;
const FLAT_LU: f64 = 2.0;
const HEARD_LUFS: f64 = -70.0;
const MOST_HITS: usize = 32;
const MOST_RANGES: usize = 16;
const REPLACED: &str = "The project was replaced in the app while this call waited; read it again before editing";
const MOST_PROMPTS: usize = 8;
const PROMPTS_READ: &str = "read at folderPrompt lists each ask with its state: waiting, open, picked or cancelled";
const DRY: &str = "its wet stays at 0 through the render, so it plays dry";
const UNHELD: &str = "is stopped, as only this reply could give its URL; render less, fromBeat and untilBeat nearer together or a lower repeat, or export into a browser folder, where the file lands however long it renders";

pub(super) struct Hearing {
    call: mcp::Call,
    listen: Listen,
    asked: Asked,
    spans: Vec<(f64, f64)>,
    details: bool,
    kept: Option<Kept>,
    preview: bool,
}

type Kept = (mcp::Sink, bool);

struct Wrote<'a> {
    at: &'a str,
    difference: bool,
    held: Option<&'a mcp::Fetch>,
}

impl Wrote<'_> {
    fn fields(&self) -> Vec<(&'static str, Json)> {
        let mut fields = vec![("wav", mcp::text(self.at))];
        if let Some(fetch) = self.held {
            fields.push(("wavBytes", Json::Number(fetch.bytes as f64)));
            fields.push(("wavHeld", Json::String(format!("in the app's memory: a plain GET of wav saves it {}", mcp::Fetch::lasting()))));
            let displaced: Vec<Json> = fetch.displaced().map(mcp::text).collect();
            if !displaced.is_empty() {
                fields.push(("displaced", Json::Array(displaced)));
            }
        }
        fields
    }
}
type Asking = (Asked, Project, Option<Project>, Vec<(f64, f64)>, Option<Kept>);

pub(super) struct Remembered {
    asked: Asked,
    listened: Listened,
}

impl Remembered {
    fn reply(&self, spans: &[(f64, f64)], details: bool, preview: bool) -> mcp::Reply {
        mcp::Reply { audio: self.previewed(preview), ..mcp::Reply::ok(report(self, spans, details, None, preview)) }
    }

    fn previewed(&self, preview: bool) -> Option<String> {
        self.listened.preview.as_ref().filter(|_| preview).map(|kept| kept.wav.clone())
    }
}

struct Asked {
    key: u64,
    revision: u64,
    ticks: (i32, i32),
    span: (f64, f64),
    bpm: f64,
    lineup: mcp::Lineup,
    unmuted: Vec<usize>,
    alone: Option<usize>,
    core: Option<CoreSolo>,
    against: Option<u64>,
    names: Vec<String>,
    scheduled: Vec<bool>,
    hosts: Vec<crate::project::Host>,
    dynamics: Vec<Dynamic>,
    thinned: Vec<String>,
    muted: Vec<String>,
    keyed: Vec<String>,
    held: Option<String>,
}

struct Dynamic {
    host: usize,
    row: usize,
    path: String,
    kind: &'static str,
    band: Option<String>,
    unheard: Option<String>,
    dry: bool,
}

struct Flat {
    track: usize,
    was: Track,
    failed: Option<files::Unflat>,
}

pub(super) struct Landing {
    call: mcp::Call,
    path: String,
    reply: mcp::Reply,
    unlanded: String,
}

struct Browsing {
    call: mcp::Call,
    walk: audio::Job<mcp::Reply>,
}

struct Prompted {
    asked: Option<String>,
    outcome: Outcome,
}

enum Outcome {
    Waiting,
    Open,
    Picked(String),
    Cancelled,
}

impl Prompted {
    fn unanswered(&self) -> bool {
        matches!(self.outcome, Outcome::Waiting | Outcome::Open)
    }

    fn asks(&self) -> String {
        asking(&self.asked)
    }

    fn to_json(&self) -> Json {
        let mut fields = Fields::new();
        if let Some(asked) = &self.asked {
            fields.push("asked", Json::String(asked.clone()));
        }
        let state = match self.outcome {
            Outcome::Waiting => "waiting",
            Outcome::Open => "open",
            Outcome::Picked(_) => "picked",
            Outcome::Cancelled => "cancelled",
        };
        fields.push("state", Json::from(state));
        if let Outcome::Picked(folder) = &self.outcome {
            fields.push("folder", Json::String(folder.clone()));
        }
        fields.into_json()
    }
}

struct Staging {
    call: mcp::Call,
    levels: audio::Job<Vec<mcp::Level>>,
    measured: Project,
    asked: (Option<(f64, f64)>, f64),
    span: (f64, f64),
    held: Option<String>,
}

pub(super) struct Agent {
    calls: Option<std::sync::mpsc::Receiver<mcp::Call>>,
    arrived: std::collections::VecDeque<mcp::Call>,
    browsing: Vec<Browsing>,
    hearing: Option<Hearing>,
    heard_before: Vec<Remembered>,
    landing: Vec<Landing>,
    lands_at: Option<(String, String, String)>,
    rendering: Option<mcp::Call>,
    flat: Vec<Flat>,
    unducked: Option<Project>,
    bounce_soloed: Option<String>,
    staging: Option<Staging>,
    server: Option<mcp::Server>,
    revisions: mcp::Revisions,
    rebanded: Vec<(crate::project::Host, usize, Rebanded)>,
    prompted: Vec<Prompted>,
    waits_on: Option<Prompt>,
    pulse: Arc<mcp::Pulse>,
    held: Arc<mcp::Held>,
    pub(super) status: mcp::Status,
}

impl Agent {
    pub(super) fn new() -> Agent {
        Agent { calls: None, arrived: std::collections::VecDeque::new(), browsing: Vec::new(), hearing: None, heard_before: Vec::new(), landing: Vec::new(), lands_at: None, rendering: None, flat: Vec::new(), unducked: None, bounce_soloed: None, staging: None, server: None, revisions: mcp::Revisions::default(), rebanded: Vec::new(), prompted: Vec::new(), waits_on: None, pulse: Arc::default(), held: Arc::default(), status: mcp::Status::default() }
    }

    fn base(&self) -> String {
        mcp::base(self.server.as_ref().map_or(mcp::DEFAULT_PORT, mcp::Server::port))
    }

    fn hold(&self, name: &str, bytes: Vec<u8>) -> mcp::Fetch {
        self.held.export(&self.base(), name, bytes)
    }

    pub(super) fn replace(&mut self) {
        self.revisions.clear();
        self.heard_before.clear();
        if let Some(hearing) = self.hearing.take() {
            hearing.listen.cancel();
            hearing.call.answer(mcp::Reply::refused(REPLACED));
        }
        if let Some(staging) = self.staging.take() {
            staging.levels.cancel();
            staging.call.answer(mcp::Reply::refused(REPLACED));
        }
        let (edits, rest) = std::mem::take(&mut self.arrived).into_iter().partition(|call| mcp::edits(&call.tool));
        self.arrived = rest;
        for call in edits {
            call.answer(mcp::Reply::refused(REPLACED));
        }
    }

    fn stop(&mut self) {
        self.calls = None;
        self.arrived.clear();
        self.landing.clear();
        self.lands_at = None;
        self.rendering = None;
        self.unducked = None;
        self.bounce_soloed = None;
        for browsing in self.browsing.drain(..) {
            browsing.walk.cancel();
        }
        if let Some(hearing) = self.hearing.take() {
            hearing.listen.cancel();
        }
        if let Some(staging) = self.staging.take() {
            staging.levels.cancel();
        }
        self.server = None;
        self.held.clear();
        self.status = mcp::Status::default();
    }

    pub(super) fn landed(&mut self, path: &str, written: bool) {
        let Some(at) = self.landing.iter().position(|landing| landing.path == path) else {
            return;
        };
        let landing = self.landing.remove(at);
        landing.call.answer(if written { landing.reply } else { mcp::Reply::refused(landing.unlanded) });
    }

    pub(super) fn unlanded(&mut self, path: &str, why: String) {
        if let Some(at) = self.landing.iter().position(|landing| landing.path == path) {
            self.landing.remove(at).call.answer(mcp::Reply::refused(why));
        }
    }

    pub(super) fn timed(&mut self, path: &str, frames: usize) {
        self.told(path, &format!("{:.3} s long", frames as f64 / EXPORT_SAMPLE_RATE));
    }

    fn told(&mut self, path: &str, more: &str) {
        if let Some(landing) = self.landing.iter_mut().find(|landing| landing.call.tool == mcp::EXPORT && landing.path == path) {
            landing.reply.text.push_str(&format!(", {more}"));
        }
    }

    pub(super) fn writes(&self, path: &str) {
        if let Some(landing) = self.landing.iter().find(|landing| landing.call.tool == mcp::EXPORT && landing.path == path) {
            landing.call.lands(writing(path));
        }
    }

    pub(super) fn shelve(&mut self, name: &str, bytes: Vec<u8>) {
        if self.landing.iter().any(|landing| landing.call.tool == mcp::EXPORT && landing.path == name && landing.call.awaited()) {
            let fetch = self.hold(name, bytes);
            self.told(name, &fetch.told());
        }
    }

    pub(super) fn rendered(&mut self, result: Result<String, String>) {
        if let Some(call) = self.rendering.take() {
            call.answer(result.map_or_else(mcp::Reply::refused, mcp::Reply::ok));
        }
    }

    pub(super) fn unland(&mut self, to: &mcp::Sink) {
        if let Some(at) = self.landing.iter().position(|landing| landing.path == to.key()) {
            let how = if to.written() { "into" } else { "held as" };
            self.landing.remove(at).call.answer(mcp::Reply::refused(format!("The export {how} {} was cancelled in the app", to.key())));
        }
    }

    pub(super) fn serving(&self) -> bool {
        self.server.is_some()
    }

    fn prompting(&self) -> bool {
        self.prompted.iter().any(Prompted::unanswered)
    }

    fn tell(&self) {
        let prompt = self.waits_on.or(self.prompting().then_some(Prompt::Folder));
        self.pulse.show(prompt.map(Prompt::name));
    }

    pub(super) fn label(&self, glyphs: usize) -> String {
        let Some(client) = self.status.client() else {
            return String::from(settings::NONE);
        };
        let calls = self.status.calls().to_string();
        format!("{} {calls}", font::shortened(&client.to_uppercase(), glyphs.saturating_sub(calls.len() + 1)))
    }

    pub(super) fn story(&self) -> String {
        let Some(client) = self.status.client() else {
            return String::from("The program last connected to the server, with the calls it has made since and the last of them; none has connected since the server started");
        };
        let last = self.status.last().map_or_else(String::new, |(tool, since)| format!("; the last, {}, {} ago", tool.to_uppercase(), ago(since.as_secs())));
        format!("{}: {} since it connected{last}", client.to_uppercase(), counted(self.status.calls() as i32, "CALL"))
    }
}

fn unwritten(path: &str) -> String {
    format!("{path} could not be written")
}

fn writing(path: &str) -> String {
    format!("the write to {path}")
}

fn asking(asked: &Option<String>) -> String {
    asked.as_ref().map_or_else(|| String::from("pick a folder"), |folder| format!("allow {folder}"))
}

fn granted(folders: &[String], folder: &str) -> bool {
    folders.iter().any(|known| known == folder) && std::path::Path::new(folder).is_dir()
}

fn ago(seconds: u64) -> String {
    if seconds < 60 { format!("{seconds} S") } else { settings::age(seconds) }
}

impl App {
    pub fn waits_on(&mut self, prompt: Option<Prompt>) {
        self.agent.waits_on = prompt;
        self.agent.tell();
    }

    pub(super) fn prompt_folder(&mut self, at: Option<String>) -> String {
        if let Some(folder) = at.as_ref().filter(|folder| granted(&self.browser.folders(), folder)) {
            return format!("{folder} is already a browser folder, so no prompt was opened; library lists it");
        }
        let asks = asking(&at);
        let open = self.agent.prompted.iter().find(|prompted| matches!(prompted.outcome, Outcome::Open)).map(Prompted::asks);
        let known = self.agent.prompted.iter().find(|prompted| prompted.unanswered() && prompted.asked == at).map(|prompted| matches!(prompted.outcome, Outcome::Waiting));
        match (known, &open) {
            (Some(true), Some(open)) => return format!("A folder prompt asking the user to {asks} already waits behind the one open in the app, which asks them to {open}, so no second one was queued; {PROMPTS_READ}"),
            (Some(_), _) => return format!("A folder prompt asking the user to {asks} is already open in the app and waits for the user, so no second one was opened; {PROMPTS_READ}"),
            (None, _) => {}
        }
        self.agent.prompted.push(Prompted { asked: at.clone(), outcome: if open.is_some() { Outcome::Waiting } else { Outcome::Open } });
        while self.agent.prompted.len() > MOST_PROMPTS
            && let Some(answered) = self.agent.prompted.iter().position(|prompted| !prompted.unanswered())
        {
            self.agent.prompted.remove(answered);
        }
        self.agent.tell();
        match open {
            Some(open) => format!("A folder prompt asking the user to {open} is open in the app, and one asking them to {asks} follows it once that is answered; nothing is added until the user answers each there, and other calls are answered meanwhile. {PROMPTS_READ}"),
            None => {
                self.requests.push(Request::Folder { at });
                format!("A folder prompt is now open in the app, asking the user to {asks}; nothing is added until the user answers it there, and other calls are answered meanwhile. {PROMPTS_READ}, and library lists a picked folder")
            }
        }
    }

    pub fn folder_picked(&mut self, picked: Option<String>) {
        if let Some(open) = self.agent.prompted.iter_mut().find(|prompted| matches!(prompted.outcome, Outcome::Open)) {
            open.outcome = picked.clone().map_or(Outcome::Cancelled, Outcome::Picked);
        }
        if let Some(path) = picked {
            self.add_folder(path);
        }
        let folders = self.browser.folders();
        for next in self.agent.prompted.iter_mut().filter(|prompted| matches!(prompted.outcome, Outcome::Waiting)) {
            match &next.asked {
                Some(asked) if granted(&folders, asked) => next.outcome = Outcome::Picked(asked.clone()),
                _ => {
                    next.outcome = Outcome::Open;
                    self.requests.push(Request::Folder { at: next.asked.clone() });
                    break;
                }
            }
        }
        self.agent.tell();
    }

    pub(super) fn serve_calls(&mut self) -> bool {
        self.agent.pulse.tick();
        let before = self.agent.status.calls();
        self.tick_browse();
        self.tick_held();
        let staged = self.tick_staging();
        self.serve_arrived();
        while let Some(call) = self.agent.calls.as_ref().and_then(|calls| calls.try_recv().ok()) {
            self.deliver(call);
        }
        staged || self.agent.status.calls() != before
    }

    pub fn deliver(&mut self, call: mcp::Call) -> bool {
        self.agent.arrived.push_back(call);
        self.serve_arrived();
        self.agent.arrived.is_empty()
    }

    fn serve_arrived(&mut self) {
        while let Some(call) = self.agent.arrived.pop_front() {
            if !call.claim() {
                continue;
            }
            if call.tool == mcp::LISTEN {
                self.listen(call);
                continue;
            }
            if call.tool == mcp::LIBRARY {
                self.browse(call);
                continue;
            }
            if call.tool == mcp::HEADROOM {
                if self.edit_waits() {
                    call.release();
                    self.agent.arrived.push_front(call);
                    return;
                }
                self.stage(call);
                continue;
            }
            let Some(reply) = self.serve_call(&call.tool, &call.args) else {
                call.release();
                self.agent.arrived.push_front(call);
                return;
            };
            if let Some((path, doing, unlanded)) = self.agent.lands_at.take().filter(|_| !reply.failed) {
                call.lands(doing);
                self.agent.landing.push(Landing { call, path, reply, unlanded });
                continue;
            }
            if call.tool == mcp::EXPORT && !reply.failed {
                match mcp::Sink::of(&self.shelves(), &call.args, "path") {
                    Ok(Some(to)) if to.written() || self.disk.exporting.is_some() => {
                        match (&to, self.disk.exporting.is_some()) {
                            (_, false) => call.lands(writing(to.key())),
                            (mcp::Sink::File(path), true) => call.renders(&format!("the render into {path}"), "may yet land; library shows whether it has"),
                            (mcp::Sink::Held { name }, true) => call.renders(&format!("the render of {name}"), UNHELD),
                        }
                        self.agent.landing.push(Landing { call, path: String::from(to.key()), reply: mcp::Reply::ok(reply.text), unlanded: unwritten(to.key()) });
                    }
                    _ => call.answer(reply),
                }
                continue;
            }
            if !reply.failed && ([mcp::SWELL, mcp::BOUNCE, mcp::FLATTEN_TOOL].contains(&call.tool.as_str()) || (call.tool == mcp::DUCK && self.agent.unducked.is_some())) {
                call.renders(&format!("the render for {}", call.tool), "may yet land, changing the song; read with since, the revision of a read before this call, shows whether it has");
                self.agent.rendering = Some(call);
                continue;
            }
            call.answer(reply);
        }
    }

    pub fn serve_call(&mut self, tool: &str, args: &Json) -> Option<mcp::Reply> {
        let edits = mcp::edits(tool);
        if edits && self.edit_waits() {
            return None;
        }
        self.agent.status.called(tool);
        let reply = mcp::serve(self, tool, args);
        if edits {
            self.finish_edit();
        }
        Some(reply)
    }

    fn edit_waits(&self) -> bool {
        self.dragging() || self.disk.exporting.is_some()
    }

    pub(super) fn flatten_told(&mut self, unlanded: &str) {
        if matches!(&self.disk.exporting, Some(files::Exporting { rendering: files::Rendering::Sound(files::Bound::Flatten { .. }, _), .. })) {
            return;
        }
        let flat = std::mem::take(&mut self.agent.flat);
        if flat.is_empty() {
            return;
        }
        let told = self.flat_report(flat, unlanded);
        self.agent.rendered(told);
    }

    pub(super) fn flat_failed(&mut self, track: usize, unflat: files::Unflat) {
        if let Some(flat) = self.agent.flat.iter_mut().find(|flat| flat.track == track) {
            flat.failed = Some(unflat);
        }
    }

    fn flat_report(&self, flat: Vec<Flat>, unlanded: &str) -> Result<String, String> {
        let (landed, left): (Vec<Flat>, Vec<Flat>) = flat.into_iter().partition(|flat| flat.failed.is_none() && self.project.tracks.get(flat.track).is_some_and(|now| *now != flat.was));
        let failed: Vec<String> = left.iter().rev().map(|flat| format!("{}: {}", tracked(flat.track, &flat.was.name), flat.failed.map_or_else(|| String::from(unlanded), |unflat| self.unflat_told(unflat)))).collect();
        let mut unflattened = String::new();
        mcp::listed(&mut unflattened, if failed.len() == 1 { "Not flattened, left as it was:" } else { "Not flattened, left as they were:" }, &failed);
        if landed.is_empty() {
            return Err(format!("Nothing was flattened.{unflattened}"));
        }
        let held: Vec<String> = landed.iter().rev().map(|flat| self.flat_held(flat.track)).collect();
        let each = if landed.len() == 1 { "" } else { " each" };
        let mut said = format!("Flattened {} to audio, one undo step{each}. The clip, rendered through its tail with the notes of the tracks it follows, takes the place of the track's clips; its rack, sound, follows and other lanes are cleared, its name, brief, mix, gain and send lanes and group kept.", mcp::counted(landed.len(), "track"));
        mcp::listed(&mut said, "Turned audio:", &held);
        Ok(said + &unflattened)
    }

    fn unflat_told(&self, unflat: files::Unflat) -> String {
        match unflat {
            files::Unflat::Unstarted => String::from("its render would not start"),
            files::Unflat::Failed => String::from("its render failed"),
            files::Unflat::Tripped(trip) => format!("its render stopped, as {}", trip_told(&self.project, trip)),
            files::Unflat::Unreadable => String::from("its render could not be read back"),
            files::Unflat::Gone => String::from("the track was gone when its render ended"),
        }
    }

    fn flat_held(&self, track: usize) -> String {
        let owner = &self.project.tracks[track];
        let named = tracked(track, &owner.name);
        let Some(clip) = owner.clips.first() else {
            return format!("{named} holds no clip");
        };
        let wave = clip.file.as_ref().map_or("", |file| file.name.as_str());
        let seconds = self.pool.wave(wave).map_or(0.0, |wave| wave.seconds());
        let followers: Vec<String> = self.project.tracks.iter().enumerate().filter(|(_, follower)| follower.follows == Some(track)).map(|(follower, owner)| tracked(follower, &owner.name)).collect();
        let followed = match followers.len() {
            0 => String::new(),
            1 => format!(", and {}, following it, gets no notes from it now", followers[0]),
            _ => format!(", and {}, following it, get no notes from it now", followers.join(", ")),
        };
        format!("{named} holds tracks/{track}/clips/0, from beat {} to {}, wave {wave}, {seconds:.2} s{followed}", beats(clip.start), beats(clip.end()))
    }

    fn stage(&mut self, call: mcp::Call) {
        self.agent.status.called(mcp::HEADROOM);
        if let Some(staging) = &self.agent.staging {
            return call.answer(mcp::Reply::refused(format!("Already making headroom over beats {} to {}; ask again once it answers", staging.span.0, staging.span.1)));
        }
        match mcp::staging(&call.args) {
            Ok(asked) => self.measure(call, asked),
            Err(text) => call.answer(mcp::Reply::refused(text)),
        }
    }

    fn measure(&mut self, call: mcp::Call, asked: (Option<(f64, f64)>, f64)) {
        let ((start, end), held) = match asked.0.map(|span| self.within_song(span)) {
            Some(Ok(within)) => within,
            Some(Err(text)) => return call.answer(mcp::Reply::refused(text)),
            None => ((0, self.song_span_end()), None),
        };
        if end <= start {
            return call.answer(mcp::Reply::refused("The song is empty; pass fromBeat and untilBeat"));
        }
        match start_staging(&self.project, self.document(), &self.pool.waves, self.analyses(), (start, end), asked.1) {
            Some(levels) => {
                call.renders("the render for headroom", "is stopped, the song left as it was; render less, fromBeat and untilBeat nearer together");
                self.agent.staging = Some(Staging { call, levels, measured: self.project.clone(), asked, span: (beats(start), beats(end)), held });
            }
            None => call.answer(mcp::Reply::refused("The render would not start")),
        }
    }

    fn tick_held(&mut self) {
        let forsaken = match &self.disk.exporting {
            Some(files::Exporting { rendering: files::Rendering::Sound(files::Bound::File(to @ mcp::Sink::Held { .. }), _), .. }) => self.agent.landing.iter().any(|landing| landing.path == to.key() && !landing.call.awaited()),
            _ => false,
        };
        if forsaken {
            self.cancel_export();
        }
    }

    fn tick_staging(&mut self) -> bool {
        if !self.agent.staging.as_ref().is_some_and(|staging| staging.levels.finished()) {
            if let Some(gone) = self.agent.staging.take_if(|staging| !staging.call.awaited()) {
                gone.levels.cancel();
            }
            return false;
        }
        if self.edit_waits() {
            if let Some(staging) = &self.agent.staging {
                staging.call.release();
            }
            return false;
        }
        let Some(mut staging) = self.agent.staging.take().filter(|staging| staging.call.claim()) else {
            return false;
        };
        let Some(levels) = staging.levels.take() else {
            let stopped = staging.levels.tripped().map_or_else(|| String::from("The render stopped before it ended"), |trip| format!("Nothing was measured or changed: {}", trip_told(&self.project, trip)));
            staging.call.answer(mcp::Reply::refused(stopped));
            return true;
        };
        if self.project != staging.measured {
            self.measure(staging.call, staging.asked);
            return false;
        }
        let soloed = Soloed::of(&staging.measured, |_, _| true).map(|solo| format!("{}, so the master was measured without {}, as the app plays the song: {} and run headroom again to measure the whole mix", solo.is(), solo.silencing(), solo.lift()));
        let told: Vec<String> = staging.held.take().into_iter().chain(soloed).collect();
        let staged = mcp::staged(self, &levels, staging.span, staging.asked.1, (!told.is_empty()).then(|| told.join("\n")));
        self.finish_edit();
        staging.call.answer(staged.map_or_else(mcp::Reply::refused, mcp::Reply::ok));
        true
    }

    fn browse(&mut self, call: mcp::Call) {
        self.agent.status.called(mcp::LIBRARY);
        let walk = match mcp::browsing(self, &call.args) {
            Ok(walk) => walk,
            Err(reply) => return call.answer(reply),
        };
        let walking = call.walking();
        let started = audio::Job::spawn("bp-library", 0, move |_, watch| {
            let reply = walk(&watch.stopped);
            walking.ended();
            Some(reply)
        });
        match started {
            Some(walk) => self.agent.browsing.push(Browsing { call, walk }),
            None => call.answer(mcp::Reply::refused("The library would not start reading")),
        }
    }

    fn tick_browse(&mut self) {
        if self.agent.browsing.is_empty() {
            return;
        }
        let (ended, walking): (Vec<Browsing>, Vec<Browsing>) = std::mem::take(&mut self.agent.browsing).into_iter().partition(|browsing| browsing.walk.finished() || !browsing.call.awaited());
        self.agent.browsing = walking;
        for mut browsing in ended {
            if browsing.walk.finished() {
                let reply = browsing.walk.take().unwrap_or_else(|| mcp::Reply::refused("The library stopped before it had read the folders or the file"));
                browsing.call.answer(reply);
            } else {
                browsing.walk.cancel();
            }
        }
    }

    fn listen(&mut self, call: mcp::Call) {
        self.agent.status.called(mcp::LISTEN);
        self.tick_listen();
        let details = call.args.get("details").and_then(Json::as_bool).unwrap_or(false);
        let preview = call.args.get("preview").and_then(Json::as_bool).unwrap_or(false);
        let (asked, project, against, spans, kept) = match mcp::listening(self, &call.args).and_then(|asked| self.asked(&asked, &call.args)) {
            Ok(found) => found,
            Err(text) => return call.answer(mcp::Reply::refused(text)),
        };
        if kept.is_none()
            && let Some(remembered) = self.agent.heard_before.iter_mut().find(|remembered| remembered.asked.key == asked.key && (!preview || remembered.listened.preview.is_some()))
        {
            remembered.asked.revision = asked.revision;
            remembered.asked.held = asked.held;
            return call.answer(remembered.reply(&spans, details, preview));
        }
        if let Some(hearing) = &self.agent.hearing {
            return call.answer(mcp::Reply::refused(format!("Already listening to beats {} to {}; ask again once it answers", hearing.asked.span.0, hearing.asked.span.1)));
        }
        let solos: Vec<Option<CoreSolo>> = (0..project.tracks.len()).map(|track| asked.core.filter(|_| asked.lineup.alone() == Some(track))).collect();
        match start_listen(&project, against, &self.pool.waves, self.analyses(), asked.ticks, asked.hosts.clone(), (asked.alone, solos), (kept.as_ref().map(|(_, difference)| *difference), preview)) {
            Some(listen) => {
                if let Some((mcp::Sink::File(path), _)) = &kept
                    && let Err(text) = mcp::housed(self, path)
                {
                    listen.cancel();
                    return call.answer(mcp::Reply::refused(text));
                }
                call.renders("the render for listen", "is stopped; render less, fromBeat and untilBeat nearer together");
                self.agent.hearing = Some(Hearing { call, listen, asked, spans, details, kept, preview });
            }
            None => call.answer(mcp::Reply::refused("The render would not start")),
        }
    }

    fn asked(&self, asked: &mcp::Listening, args: &Json) -> Result<Asking, String> {
        let ((start, end), held) = match asked.span {
            Some(span) => self.within_song(span)?,
            None => ((0, self.song_span_end()), None),
        };
        if end <= start {
            return Err(String::from("The song is empty; pass fromBeat and untilBeat"));
        }
        let span = (beats(start), beats(end));
        let spans: Vec<(f64, f64)> = asked.spans.iter().map(|&(from, until)| (from.max(span.0), until.min(span.1))).collect();
        if let Some(index) = spans.iter().position(|(from, until)| until <= from) {
            return Err(format!("spans {index}, beats {} to {}, lies outside beats {} to {}; pass fromBeat and untilBeat around it", asked.spans[index].0, asked.spans[index].1, span.0, span.1));
        }
        let project = lined(self.project.clone(), &asked.lineup, &asked.unmuted).map_err(absent)?;
        if let Some(refusal) = unmute_refused(&self.project, &asked.lineup, &asked.unmuted) {
            return Err(refusal);
        }
        let against = match &asked.against {
            Some((revision, document)) => {
                let reference = Project::from_json(document).ok_or_else(|| format!("Revision {revision} would not read as a project"))?;
                Some(lined(reference, &asked.lineup, &asked.unmuted).map_err(|(track, count)| format!("Revision {revision} has no tracks/{track}: it had {}", mcp::counted(count, "track")))?)
            }
            None => None,
        };
        let revision = asked.against.as_ref().map(|(revision, _)| *revision);
        let core = match args.get("row").filter(|row| !matches!(row, Json::Null)) {
            None if args.get("effects").and_then(Json::as_bool).unwrap_or(false) => return Err(String::from("effects goes with row, the Core row to hear alone; pass row and track")),
            None => None,
            Some(row) => {
                let row = row.as_index(RACK_ROWS).ok_or("row is a rack row's number, a whole number from 0")?;
                let track = asked.lineup.alone().ok_or("row names a Core row of the one track given by track; pass track, one track, with it")?;
                let at = format!("tracks/{track}/rack/{row}");
                let cored = |project: &Project| project.tracks[track].rack.get(row).is_some_and(Row::is_core);
                if !cored(&project) {
                    return Err(format!("{at} is not a Core row; row takes a Core to hear alone"));
                }
                if against.as_ref().is_some_and(|reference| !cored(reference)) {
                    return Err(format!("Revision {} has no Core at {at} to hear alone", revision.unwrap_or_default()));
                }
                Some(CoreSolo { row, effects: args.get("effects").and_then(Json::as_bool).unwrap_or(false) })
            }
        };
        let mut hasher = DefaultHasher::new();
        (self.project.to_json().write(), start, end, &asked.lineup, &asked.unmuted, asked.alone, core.map(|core| (core.row, core.effects)), revision, self.pool.kept).hash(&mut hasher);
        let heard = audio::heard(&project);
        let scheduled = project.tracks.iter().zip(&heard).map(|(track, heard)| *heard && track.clips.iter().any(|clip| clip.start < end && clip.start + clip.length > start)).collect();
        let (hosts, dynamics) = dynamics_of(&project, span);
        let names = project.tracks.iter().map(|track| track.name.clone()).collect();
        let kept = asked.path.clone().map(|path| (path, false)).or_else(|| asked.difference.clone().map(|path| (path, true)));
        let thinned = solos_told(&project, against.as_ref().zip(revision), &asked.lineup, asked.alone);
        let muted = muted_told(&self.project, &project, &asked.lineup, asked.alone, &asked.unmuted);
        let keyed = still_keyed(&project, &asked.lineup, asked.alone);
        Ok((Asked { key: hasher.finish(), revision: asked.revision, ticks: (start, end), span, bpm: project.bpm, lineup: asked.lineup.clone(), unmuted: asked.unmuted.clone(), alone: asked.alone, core, against: revision, names, scheduled, hosts, dynamics, thinned, muted, keyed, held }, project, against, spans, kept))
    }

    pub(super) fn tick_listen(&mut self) {
        if !self.agent.hearing.as_ref().is_some_and(|hearing| hearing.listen.finished()) {
            if let Some(gone) = self.agent.hearing.take_if(|hearing| !hearing.call.awaited()) {
                gone.listen.cancel();
            }
            return;
        }
        let Some(mut hearing) = self.agent.hearing.take() else {
            return;
        };
        let (listened, bytes) = match hearing.listen.take() {
            Some(Ok(heard)) => heard,
            Some(Err(told)) => return hearing.call.answer(mcp::Reply::refused(format!("Nothing was heard: in revision {}, rendered against, {told}", hearing.asked.against.unwrap_or_default()))),
            None => {
                let stopped = hearing.listen.tripped().map_or_else(|| String::from("The render stopped before it ended"), |trip| format!("Nothing was heard: {}", trip_told(&self.project, trip)));
                return hearing.call.answer(mcp::Reply::refused(stopped));
            }
        };
        let remembered = Remembered { asked: hearing.asked, listened };
        if let Some(((to, difference), bytes)) = hearing.kept.zip(bytes) {
            let told = |wrote: Wrote| mcp::Reply { audio: remembered.previewed(hearing.preview), ..mcp::Reply::ok(report(&remembered, &hearing.spans, hearing.details, Some(wrote), hearing.preview)) };
            match to {
                mcp::Sink::File(path) => {
                    let reply = told(Wrote { at: &path, difference, held: None });
                    self.requests.push(Request::Exported { path: path.clone(), bytes });
                    hearing.call.lands(writing(&path));
                    self.agent.landing.push(Landing { call: hearing.call, unlanded: unwritten(&path), path, reply });
                }
                mcp::Sink::Held { name } => {
                    let fetch = self.agent.hold(&name, bytes);
                    self.note_export(&name, true);
                    hearing.call.answer(told(Wrote { at: &fetch.url, difference, held: Some(&fetch) }));
                }
            }
        } else if hearing.call.awaited() {
            hearing.call.answer(remembered.reply(&hearing.spans, hearing.details, hearing.preview));
        }
        self.agent.heard_before.retain(|before| before.asked.key != remembered.asked.key);
        self.agent.heard_before.truncate(REMEMBERED - 1);
        self.agent.heard_before.insert(0, remembered);
    }

    pub(super) fn settle_server(&mut self) {
        let wanted = self.settings.mcp.then_some(self.settings.port);
        if let Some(server) = &self.agent.server {
            server.ask(self.settings.feedback);
        }
        if self.agent.server.as_ref().map(mcp::Server::port) == wanted {
            return;
        }
        self.agent.stop();
        if let Some(port) = wanted
            && let Some((server, calls)) = mcp::listen(port, self.settings.feedback, self.agent.pulse.clone(), self.agent.held.clone())
        {
            self.agent.server = Some(server);
            self.agent.calls = Some(calls);
        }
    }

    fn session_fields(&self, fields: &mut Fields) {
        fields.name("build", if cfg!(debug_assertions) { "debug" } else { "release" }, "release");
        fields.flag("playing", self.playing, false);
        if let Some(trip) = self.tripped {
            let mut fuse = Fields::new();
            fuse.push("by", Json::String(owner_path(trip.host)));
            match trip.cause {
                audio::Cause::Level(level) => fuse.push("peakDb", Json::Number((amplitude_db(level) * 10.0).round() / 10.0)),
                audio::Cause::Broken => fuse.push("broken", Json::Bool(true)),
            }
            if let Some(beat) = trip.beat {
                fuse.push("beat", Json::Number(hundredths(beat)));
                fuse.push("bar", Json::Number(fuse::bar_of(beat) as f64));
            }
            fields.push("fuse", fuse.into_json());
        }
        fields.number("endBeat", beats(self.project.end()), 0.0);
        if let Some(audio) = &self.audio {
            let timing = audio.timing();
            let mut latency = Fields::new();
            latency.push("outputSamples", Json::Number(timing.output as f64));
            latency.push("outputMs", Json::Number(timing.ms(timing.output)));
            latency.push("sampleRate", Json::Number(timing.rate));
            latency.list("tracks", timing.tracks.iter().map(|track| Json::Number(track.latency as f64)).collect());
            fields.push("latency", latency.into_json());
        }
        fields.push("selectedTrack", Json::Number(self.selection.track as f64));
        let clip_path = |&(track, start): &(usize, i32)| self.project.tracks.get(track).and_then(|owner| owner.clips.iter().position(|clip| clip.start == start)).map(|index| Json::String(format!("tracks/{track}/clips/{index}")));
        fields.list("selectedClips", self.selection.clips.iter().filter_map(clip_path).collect());
        if let Some(region) = &self.selection.region {
            fields.push("selectionStartBeat", Json::Number(beats(region.start)));
            fields.push("selectionEndBeat", Json::Number(beats(region.end)));
            fields.list("selectedTracks", self.region_tracks(region).into_iter().map(|track| Json::Number(track as f64)).collect());
        }
        if let Some((host, row)) = self.shown().filter(|_| self.core_shown()) {
            fields.push("openRow", Json::String(format!("{}/rack/{row}", owner_path(host))));
        }
        let Some((track, index)) = self.edited_clip().filter(|_| self.roll_shown()) else {
            return;
        };
        fields.push("openClip", Json::String(format!("tracks/{track}/clips/{index}")));
        let clip = &self.project.tracks[track].clips[index];
        let picked = self.roll.copy_picked(clip);
        fields.list("pickedNotes", clip.notes.iter().enumerate().filter(|(_, note)| picked.contains(note)).map(|(at, _)| Json::Number(at as f64)).collect());
        let (lowest, highest) = self.roll.shown_pitches();
        fields.list("shownPitches", vec![Json::Number(f64::from(lowest)), Json::Number(f64::from(highest))]);
        let (from, until) = self.roll.shown_beats(clip);
        let start = beats(clip.start);
        fields.list("shownBeats", vec![Json::Number(json::tidy(start + f64::from(from))), Json::Number(json::tidy(start + f64::from(until)))]);
    }

    pub(super) fn session_manual(fields: &mut Fields) {
        fields.push("revision", Json::from("whole number: the revision a whole read names, as a path read gives it after the value, to pass as unchangedSince, since, against or revision; read only"));
        fields.push("outlined", Json::from("the size of a large read that outlined itself to fit a reply, its clips, racks, curves, LFOs and palette folded; read only"));
        fields.push("projectPath", Json::from("absolute path of the open project's file, or null while it has never been saved; read only, and save with path sets it, but a save with copy or fetch leaves it"));
        fields.push("projectName", Json::from("that file's name without its folder or .json, or null while it has never been saved; read only"));
        fields.push("build",Json::from("debug when the app is a debug build; read only, left out for release"));
        fields.push("playing", Json::from("true or false, default false: the transport is running; read only"));
        fields.push("fuse", Json::from(format!("read only, left out until the fuse stops playback and again once play starts: by, the path of the track, return or master that tripped it; peakDb, the level the master reached past +{} dB, or broken true when it put out a sample that is not finite; beat and bar where it tripped, left out when the transport was stopped. The output fades over a second, the transport stops and every tail is cleared, settings kept; turn its feedback or gain down before playing again", audio::TRIP_DB)));
        fields.push("endBeat", Json::from("number: the song end, firmEndBeat when set, else the beat where the last clip ends; read only, left out when empty"));
        fields.push("latency", Json::from("read only: outputSamples and outputMs, how long after the playhead the sound leaves at sampleRate, delayMs included; tracks, each track's latency in samples, delayMs left out. Latency comes from lookahead, lookaheadMs under limiterOn without hardClip, Space, Time, a Suppressor row, a linear crossoverSlope with bandCount above 1, a flanger-n's thruZero at notch or peak, 15 ms whatever its centerMs, and Freak's oversample, multiplied by the highest times among its bands; a parallel row's group takes its crossover's plus its slowest band's rows', on or off, held to half a second; a bypassed row keeps its own latency, passing its sound through that much later, and one with a sourceTrack stays lined up with that track; lookahead, limiterOn, hardClip, lookaheadMs, crossoverSlope, bandCount, thruZero, oversample and times take no lanes"));
        fields.push("selectedTrack", Json::from(format!("whole number 0 to {}: the selected track's index; read only", crate::project::TRACKS - 1)));
        fields.push("selectedClips", Json::from("paths of the clips selected in the arrangement; read only, left out for none"));
        fields.push("selectionStartBeat", Json::from("number: start of the time selection drawn on the arrangement; read only, left out for none"));
        fields.push("selectionEndBeat", Json::from("number: end of that time selection; read only"));
        fields.push("selectedTracks", Json::from("whole numbers: the tracks the time selection covers; read only, left out when it covers automation lanes alone"));
        fields.push("openRow", Json::from("path of the rack row whose face the app shows, on a track, a return or the master; read only, left out when none shows, as under the piano roll, the chord palette or a big view"));
        fields.push("openClip", Json::from("path of the MIDI clip open in the piano roll; read only, left out for none"));
        fields.push("pickedNotes", Json::from("whole numbers: indices of the notes picked in openClip; read only, left out for none"));
        fields.push("shownPitches", Json::from("two whole numbers: the lowest and highest pitches the piano roll shows; read only"));
        fields.push("shownBeats", Json::from("two numbers: the song beats of openClip the piano roll shows; read only"));
    }

    pub(super) fn follow_rows(&mut self, landed: &Project, origins: &[Option<usize>], rebanded: &[(crate::project::Host, usize, Rebanded)]) -> Vec<usize> {
        let rows = |owner: crate::project::Host, at: crate::project::Host| landings(self.project.rack(owner), landed.rack(at));
        let generators = origins.iter().enumerate().map(|(at, from)| from.map_or_else(Generator::default, |from| {
            let at = crate::project::Host::Track(at);
            let rows = rows(crate::project::Host::Track(from), at);
            followed(self.generator(from), &rows, |armed| armed_landed(landed, rebanded, &rows, at, armed))
        })).collect();
        let returns = std::array::from_fn(|send| {
            let owner = if send < SEND_COUNT { crate::project::Host::Send(send) } else { crate::project::Host::Master };
            self.armed_returns[send].clone().and_then(|armed| armed_landed(landed, rebanded, &rows(owner, owner), owner, armed))
        });
        let shown = self.host();
        let (open, armed, picked) = match session::host_landed(origins, shown) {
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

    fn within_song(&self, (from, until): (f64, f64)) -> Result<((i32, i32), Option<String>), String> {
        let (start, end) = (ticks(from.max(0.0)), ticks(until));
        if let Some(firm) = self.project.firm_end.filter(|firm| start >= *firm) {
            return Err(format!("fromBeat {} is {} {}", json::tidy(from), if start > firm { "past" } else { "at" }, mcp::song_end(firm)));
        }
        let held = end.min(self.project.limit());
        let told = self.project.firm_end.filter(|_| held < end).map(|firm| format!("untilBeat {} pulled back to {}", json::tidy(until), mcp::song_end(firm)));
        Ok(((start, held), told))
    }

    fn song_span_end(&self) -> i32 {
        if self.project.clips_end() > 0 { self.project.end() } else { 0 }
    }

    fn transport_moved(&self, document: &Json) -> bool {
        let mut state = Fields::new();
        self.transport_fields(&mut state);
        let state = state.into_json();
        [("playheadBeat", 0.0), ("loopStartBeat", -1.0), ("loopEndBeat", -1.0)].iter().any(|(key, default)| number(Some(document), key, *default) != number(Some(&state), key, *default))
    }
}

fn rebanded_aim(landed: &Project, rebanded: &[(crate::project::Host, usize, Rebanded)], owner: crate::project::Host, armed: automation::Armed) -> Option<automation::Armed> {
    let Some((row, moved)) = armed.aim.row().and_then(|row| rebanded.iter().find(|(host, at, _)| *host == owner && *at == row).map(|(.., moved)| (row, moved))) else {
        return Some(armed);
    };
    let entry = landed.rack(owner).get(row)?;
    armed.aim.rebanded(entry, moved).map(|aim| automation::Armed { aim, ..armed })
}

pub(super) fn armed_landed(landed: &Project, rebanded: &[(crate::project::Host, usize, Rebanded)], rows: &[Option<usize>], owner: crate::project::Host, mut armed: automation::Armed) -> Option<automation::Armed> {
    armed.aim.remap(&|row| rows.get(row).copied().flatten()).then(|| rebanded_aim(landed, rebanded, owner, armed))?
}

fn followed(generator: Generator, rows: &[Option<usize>], armed: impl FnOnce(automation::Armed) -> Option<automation::Armed>) -> Generator {
    let lands = |row: usize| rows.get(row).copied().flatten();
    Generator { core: generator.core.and_then(|solo| lands(solo.row).map(|row| CoreSolo { row, ..solo })), open: generator.open.and_then(lands), armed: generator.armed.and_then(armed) }
}

pub(super) fn same_row(was: RowId, now: RowId) -> bool {
    !was.is_none() && was.same(now)
}

pub(super) fn landings(old: &[Row], new: &[Row]) -> Vec<Option<usize>> {
    old.iter().map(|was| new.iter().position(|now| same_row(was.id(), now.id()))).collect()
}

fn named(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => String::from(*one),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn folder_name(path: &str) -> String {
    std::path::Path::new(path).file_name().and_then(|name| name.to_str()).map_or_else(|| String::from(path), String::from)
}

fn lined(mut project: Project, lineup: &mcp::Lineup, unmuted: &[usize]) -> Result<Project, (usize, usize)> {
    let count = project.tracks.len();
    if let Some(&track) = lineup.tracks().iter().chain(unmuted).find(|track| **track >= count) {
        return Err((track, count));
    }
    match lineup {
        mcp::Lineup::Every => {}
        mcp::Lineup::Only(kept) => {
            for (index, each) in project.tracks.iter_mut().enumerate() {
                each.solo = kept.contains(&index);
            }
        }
        mcp::Lineup::Without(left) => {
            for &track in left {
                project.tracks[track].mute = true;
            }
        }
    }
    for &track in unmuted {
        project.tracks[track].mute = false;
    }
    Ok(project)
}

fn unmute_refused(project: &Project, lineup: &mcp::Lineup, unmuted: &[usize]) -> Option<String> {
    let mcp::Lineup::Without(left) = lineup else {
        return None;
    };
    let spoken = |track: usize| tracked(track, &project.tracks[track].name);
    if let Some(&track) = unmuted.iter().find(|track| left.contains(track)) {
        return Some(format!("{} is in both exclude and unmute: exclude leaves it out and unmute lets it sound, so name it in one of them", spoken(track)));
    }
    let (track, group) = unmuted.iter().find_map(|&track| project.group_of(track).filter(|group| left.contains(group)).map(|group| (track, group)))?;
    Some(format!("{} is in unmute, but exclude leaves out its group {} and every member with it, so it could not sound: take it out of unmute, or name the group's other members in exclude in place of the group", spoken(track), spoken(group)))
}

fn owner_path(host: crate::project::Host) -> String {
    match host {
        crate::project::Host::Track(track) => format!("tracks/{track}"),
        crate::project::Host::Send(send) => format!("returns/{send}"),
        crate::project::Host::Master => String::from("master"),
    }
}

fn hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub(super) fn trip_told(project: &Project, trip: audio::Trip) -> String {
    let who = match trip.host {
        crate::project::Host::Track(track) => tracked(track, project.tracks.get(track).map_or("", |found| found.name.as_str())),
        host => owner_path(host),
    };
    let at = trip.beat.map_or_else(|| String::from("while the transport was stopped"), |beat| format!("at bar {}, beat {}", fuse::bar_of(beat), hundredths(beat)));
    let how = match trip.cause {
        audio::Cause::Level(level) => format!("reaching {:+.1} dB at the master, past the +{} dB limit", amplitude_db(level), audio::TRIP_DB),
        audio::Cause::Broken => String::from("putting out a broken number, a sample that is not finite"),
    };
    format!("{who} tripped the fuse {at}, {how}; turn its feedback or gain down")
}

fn tracked(track: usize, name: &str) -> String {
    String::from(format!("tracks/{track} {name}").trim_end())
}

fn absent((track, count): (usize, usize)) -> String {
    format!("There is no tracks/{track}: the song has {}", mcp::counted(count, "track"))
}

fn lineup_told(project: &Project, lineup: &mcp::Lineup) -> String {
    let spoken = |chosen: &dyn Fn(usize) -> bool| -> Vec<String> { project.tracks.iter().enumerate().filter(|(track, _)| chosen(*track)).map(|(track, owner)| tracked(track, &owner.name)).collect() };
    let listed = |tracks: &[String]| named(&tracks.iter().map(String::as_str).collect::<Vec<&str>>());
    let told = match lineup {
        mcp::Lineup::Every => String::new(),
        mcp::Lineup::Only(_) => {
            let heard = audio::heard(project);
            let kept = spoken(&|track| heard[track]);
            if kept.is_empty() { String::from(", keeping no track, those named being muted in the song") } else { format!(", keeping only {}", listed(&kept)) }
        }
        mcp::Lineup::Without(left) => format!(", leaving out {}", listed(&spoken(&|track| left.contains(&track) || project.group_of(track).is_some_and(|group| left.contains(&group))))),
    };
    let keyed = still_keyed(project, lineup, None);
    if keyed.is_empty() { told } else { format!("{told} ({})", keyed.join("; ")) }
}

fn still_keyed(project: &Project, lineup: &mcp::Lineup, alone: Option<usize>) -> Vec<String> {
    let heard = audio::heard(project);
    let count = project.tracks.len().min(crate::project::TRACKS);
    let spoken = |track: usize| tracked(track, &project.tracks[track].name);
    let out = |track: usize| match lineup {
        mcp::Lineup::Every => false,
        mcp::Lineup::Only(_) => !heard[track],
        mcp::Lineup::Without(left) => left.contains(&track) || project.group_of(track).is_some_and(|group| left.contains(&group)),
    };
    let tracks = (0..count).filter(|&track| heard[track]).map(|track| (crate::project::Host::Track(track), spoken(track)));
    let sends = (0..SEND_COUNT).filter(|&send| alone.is_none_or(|solo| solo == send)).map(|send| (crate::project::Host::Send(send), format!("returns/{send}")));
    let mut keyed: Vec<(usize, Vec<String>)> = Vec::new();
    for (host, on) in tracks.chain(sends).chain(std::iter::once((crate::project::Host::Master, String::from("master")))) {
        for row in project.rack(host) {
            let Row::Effect(slot) = row else {
                continue;
            };
            let Some(source) = slot.source().map(|(source, _)| source).filter(|&source| !slot.bypass && source < count && Some(source) != host.track()) else {
                continue;
            };
            let kind = slot.kind().name();
            let (keys, told) = if out(source) {
                (vec![source], format!("the {kind} on {on}"))
            } else {
                (project.members_of(source).into_iter().filter(|&member| out(member) && !project.tracks[member].mute).collect(), format!("the {kind} on {on} through {}", spoken(source)))
            };
            for key in keys {
                let at = keyed.iter().position(|(track, _)| *track == key).unwrap_or(keyed.len());
                if at == keyed.len() {
                    keyed.push((key, Vec::new()));
                }
                if !keyed[at].1.contains(&told) {
                    keyed[at].1.push(told.clone());
                }
            }
        }
    }
    keyed.sort_by_key(|(track, _)| *track);
    keyed.iter().map(|(track, rows)| format!("{} is left out but still keys {}", spoken(*track), named(&rows.iter().map(String::as_str).collect::<Vec<&str>>()))).collect()
}

struct Soloed {
    tracks: Vec<usize>,
    named: String,
    silenced: usize,
}

impl Soloed {
    fn of(project: &Project, counts: impl Fn(usize, &[bool]) -> bool) -> Option<Soloed> {
        let tracks: Vec<usize> = (0..project.tracks.len()).filter(|&track| project.tracks[track].solo).collect();
        if tracks.is_empty() {
            return None;
        }
        let mut open = project.clone();
        for each in &mut open.tracks {
            each.solo = false;
        }
        let (heard, wanted) = (audio::heard(project), audio::heard(&open));
        let silenced = (0..project.tracks.len()).filter(|&track| wanted[track] && !heard[track] && counts(track, &wanted)).count();
        let names: Vec<String> = tracks.iter().map(|&track| tracked(track, &project.tracks[track].name)).collect();
        (silenced > 0).then(|| Soloed { named: named(&names.iter().map(String::as_str).collect::<Vec<&str>>()), tracks, silenced })
    }

    fn is(&self) -> String {
        format!("{} {} soloed in the song", self.named, if self.tracks.len() == 1 { "is" } else { "are" })
    }

    fn silencing(&self) -> String {
        let they = if self.tracks.len() == 1 { "it silences" } else { "they silence" };
        if self.silenced == 1 { format!("the one track {they}") } else { format!("the {} tracks {they}", self.silenced) }
    }

    fn lift(&self) -> String {
        let paths: Vec<String> = self.tracks.iter().map(|track| format!("tracks/{track}")).collect();
        format!("write solo false at {}", named(&paths.iter().map(String::as_str).collect::<Vec<&str>>()))
    }

    fn them(&self) -> &'static str {
        if self.silenced == 1 { "it" } else { "them" }
    }
}

fn solos_told(project: &Project, against: Option<(&Project, u64)>, lineup: &mcp::Lineup, alone: Option<usize>) -> Vec<String> {
    if lineup.kept().is_some() {
        return Vec::new();
    }
    let solo = match alone {
        None => Soloed::of(project, |_, _| true).map(|solo| format!("{}, so this render leaves out {}, as the app plays the song: {} to hear {}", solo.is(), solo.silencing(), solo.lift(), solo.them())),
        Some(send) => Soloed::of(project, |track, wanted| feeds(project, send, wanted, track)).map(|solo| format!("{}, so returns/{send} is fed nothing by {} that would feed it, as the app plays the song: {} to let {} feed it", solo.is(), solo.silencing(), solo.lift(), solo.them())),
    };
    let mut told: Vec<String> = solo.into_iter().collect();
    if let Some((reference, revision)) = against {
        let soloed = |project: &Project| (0..project.tracks.len()).filter(|&track| project.tracks[track].solo).collect::<Vec<usize>>();
        let said = |project: &Project, tracks: &[usize]| {
            let names: Vec<String> = tracks.iter().map(|&track| tracked(track, &project.tracks[track].name)).collect();
            if names.is_empty() { String::from("no track") } else { named(&names.iter().map(String::as_str).collect::<Vec<&str>>()) }
        };
        let (now, then) = (soloed(project), soloed(reference));
        if now != then {
            told.push(format!("revision {revision}, rendered against, solos {} where the song now solos {}, so null also holds what that change of solo does", said(reference, &then), said(project, &now)));
        }
    }
    told
}

fn feeds(project: &Project, send: usize, wanted: &[bool], track: usize) -> bool {
    let aim = Aim::Send(send);
    let sends = |track: usize| {
        let owner = &project.tracks[track];
        owner.sends[send] > 0.0 || owner.automation.curve(&aim).is_some() || owner.automation.wave(&aim).is_some()
    };
    sends(track) || project.group_of(track).is_some_and(sends) || project.members_of(track).into_iter().any(|member| wanted[member] && sends(member))
}

fn muted_told(song: &Project, project: &Project, lineup: &mcp::Lineup, alone: Option<usize>, unmuted: &[usize]) -> Vec<String> {
    let kept = lineup.kept();
    if kept.is_none() && alone.is_none() && unmuted.is_empty() {
        return Vec::new();
    }
    let left = |track: usize| matches!(lineup, mcp::Lineup::Without(left) if left.contains(&track));
    let mut open = project.clone();
    for (track, each) in open.tracks.iter_mut().enumerate() {
        each.mute = left(track);
    }
    let wanted = audio::heard(&open);
    let muted = |track: usize| project.tracks[track].mute && !left(track) && wanted[track];
    let chosen = |track: usize| kept.is_some_and(|kept| kept.contains(&track));
    let spoken = |track: usize| tracked(track, &project.tracks[track].name);
    let listed = |tracks: &[usize]| {
        let names: Vec<String> = tracks.iter().map(|&track| spoken(track)).collect();
        named(&names.iter().map(String::as_str).collect::<Vec<&str>>())
    };
    let one = |tracks: &[usize], single: &'static str, many: &'static str| if tracks.len() == 1 { single } else { many };
    let cure = |tracks: &[usize], hear: &str, hear_all: &str| match tracks {
        [track] => format!("name tracks/{track} in unmute to {hear} in this listen, or write mute false at tracks/{track} to unmute it in the song"),
        _ => format!("name them in unmute to {hear_all} in this listen, or write mute false at each to unmute them in the song"),
    };
    let count = project.tracks.len();
    let mut told = Vec::new();
    let own: Vec<usize> = (0..count).filter(|&track| chosen(track) && muted(track)).collect();
    if !own.is_empty() {
        told.push(format!("{} {} muted in the song and {} silent: {}", listed(&own), one(&own, "is", "are"), one(&own, "stays", "stay"), cure(&own, "hear it", "hear them")));
    }
    for group in (0..count).filter(|&group| project.tracks[group].group) {
        let members = project.members_of(group);
        if muted(group) && !chosen(group) {
            let silenced: Vec<usize> = members.iter().copied().filter(|&member| chosen(member) || unmuted.contains(&member)).collect();
            if !silenced.is_empty() {
                let (stays, its, it) = if silenced.len() == 1 { ("stays", "its", "it") } else { ("stay", "their", "them") };
                told.push(format!("{} {stays} silent, {its} group {} being muted in the song: name tracks/{group} in unmute to hear {it} in this listen, or write mute false at tracks/{group} to unmute the group in the song", listed(&silenced), spoken(group)));
            }
        }
        if !project.tracks[group].mute && (chosen(group) || unmuted.contains(&group)) {
            let thinned: Vec<usize> = members.into_iter().filter(|&member| !chosen(member) && muted(member)).collect();
            if !thinned.is_empty() {
                told.push(format!("{} plays without its {} {}, muted in the song: {}", spoken(group), one(&thinned, "member", "members"), listed(&thinned), cure(&thinned, "hear it", "hear them")));
            }
        }
    }
    if let Some(send) = alone {
        let unfed: Vec<usize> = (0..count).filter(|&track| muted(track) && feeds(project, send, &wanted, track)).collect();
        if !unfed.is_empty() {
            told.push(format!("returns/{send} is fed nothing by {}, muted in the song: {}", listed(&unfed), cure(&unfed, &format!("let it feed returns/{send}"), &format!("let them feed returns/{send}"))));
        }
    }
    let idle: Vec<usize> = unmuted.iter().copied().filter(|&track| !song.tracks[track].mute).collect();
    if !idle.is_empty() {
        told.push(format!("{} {} not muted in the song, so unmute leaves {}", listed(&idle), one(&idle, "is", "are"), one(&idle, "it as it was", "them as they were")));
    }
    let unsought: Vec<usize> = unmuted.iter().copied().filter(|&track| song.tracks[track].mute && !wanted[track]).collect();
    if !unsought.is_empty() {
        let them = one(&unsought, "it", "them");
        told.push(match kept {
            Some(_) => format!("{} {} in unmute, yet track leaves {them} out, so {} silent: name {them} in track too to hear {them}", listed(&unsought), one(&unsought, "is", "are"), one(&unsought, "it stays", "they stay")),
            None => format!("{} {} unheard, as the song's solos leave {them} out", listed(&unsought), one(&unsought, "stays", "stay")),
        });
    }
    if let Some(send) = alone {
        let unfeeding: Vec<usize> = unmuted.iter().copied().filter(|&track| song.tracks[track].mute && wanted[track] && !feeds(project, send, &wanted, track)).collect();
        if !unfeeding.is_empty() {
            told.push(format!("{} {} returns/{send} nothing, so unmute adds nothing to this render", listed(&unfeeding), one(&unfeeding, "feeds", "feed")));
        }
    }
    told
}

fn chosen(tracks: &[usize]) -> Json {
    match tracks {
        [track] => Json::Number(*track as f64),
        tracks => Json::Array(tracks.iter().map(|track| Json::Number(*track as f64)).collect()),
    }
}

fn dynamics_of(project: &Project, (from, until): (f64, f64)) -> (Vec<crate::project::Host>, Vec<Dynamic>) {
    let tracks = (0..project.tracks.len()).map(|track| (crate::project::Host::Track(track), format!("tracks/{track}")));
    let sends = (0..SEND_COUNT).map(|send| (crate::project::Host::Send(send), format!("returns/{send}")));
    let (mut hosts, mut dynamics) = (Vec::new(), Vec::new());
    for (host, at) in tracks.chain(sends).chain(std::iter::once((crate::project::Host::Master, String::from("master")))) {
        let rack = project.rack(host);
        let unheard = mcp::unheard(project, host);
        let lanes = project.automation(host);
        let dry = |row: usize, slot: &Slot| {
            let aim = Aim::Wet(row);
            let rests = |curve: &Curve| [from, until].into_iter().chain(curve.nodes.iter().map(|node| beats(node.tick)).filter(|beat| (from..until).contains(beat))).all(|beat| curve.at(beat) <= 0.0);
            lanes.wave(&aim).is_none() && lanes.curve(&aim).map_or(slot.wet <= 0.0, rests)
        };
        let found: Vec<Dynamic> = rack
            .iter()
            .enumerate()
            .filter_map(|(row, each)| match each {
                Row::Effect(slot) if slot.kind().meters_reduction() || matches!(&slot.params, Params::Utility(utility) if utility.limit) => {
                    let band = chained(rack, row).map(|(head, band)| format!("{at}/rack/{head}/bands/{band}"));
                    Some(Dynamic { host: hosts.len(), row, path: format!("{at}/rack/{row}"), kind: slot.kind().name(), band, unheard: unheard[row].clone(), dry: dry(row, slot) })
                }
                _ => None,
            })
            .collect();
        if !found.is_empty() {
            hosts.push(host);
            dynamics.extend(found);
        }
    }
    (hosts, dynamics)
}

fn report(remembered: &Remembered, spans: &[(f64, f64)], details: bool, wav: Option<Wrote>, preview: bool) -> String {
    let Remembered { asked, listened } = remembered;
    let heard = &listened.heard;
    let tenths = |value: f64| Json::Number((value * 10.0).round() / 10.0);
    let seconds = |beat: f64| (beat - asked.span.0) * 60.0 / asked.bpm;
    let beat = |seconds: f64| Json::Number(((asked.span.0 + seconds * asked.bpm / 60.0) * 1000.0).round() / 1000.0);
    let transients = |from: f64, until: f64| {
        let mut out = Vec::new();
        if let Some(at) = heard.peak_at(from, until) {
            out.push(("peakBeat", beat(at)));
        }
        let hits = heard.hits(from, until);
        if !hits.is_empty() {
            out.push(("hits", Json::Array(hits.iter().take(MOST_HITS).map(|hit| Json::Array(vec![beat(hit.seconds), tenths(amplitude_db(hit.peak)), Json::Number(hit.hz.round())])).collect())));
        }
        if hits.len() > MOST_HITS {
            out.push(("moreHits", Json::Number((hits.len() - MOST_HITS) as f64)));
        }
        out
    };
    let bands = |heard: &Heard| heard.bands_db.map_or(Json::Null, |bands| mcp::object(BANDS.iter().zip(bands).map(|((name, _, _), db)| (*name, tenths(db))).collect()));
    let mut fields = vec![("revision", Json::Number(asked.revision as f64)), ("fromBeat", Json::Number(asked.span.0)), ("untilBeat", Json::Number(asked.span.1)), ("seconds", tenths(heard.seconds))];
    match &asked.lineup {
        mcp::Lineup::Every => {}
        mcp::Lineup::Only(kept) => fields.push(("track", chosen(kept))),
        mcp::Lineup::Without(left) => fields.push(("exclude", chosen(left))),
    }
    if !asked.unmuted.is_empty() {
        fields.push(("unmute", chosen(&asked.unmuted)));
    }
    if let Some(core) = asked.core {
        fields.push(("row", Json::Number(core.row as f64)));
        fields.push(("effects", Json::Bool(core.effects)));
    }
    if let Some(send) = asked.alone {
        fields.push(("return", Json::Number(send as f64)));
    }
    let kept = |difference: bool| wav.iter().filter(move |wrote| wrote.difference == difference).flat_map(Wrote::fields);
    fields.extend(kept(false));
    if listened.preview.as_ref().is_some_and(|kept| preview && kept.cut) {
        fields.push(("previewUntilBeat", beat(PREVIEW_SECONDS)));
    }
    if let (Some(against), Some(null)) = (asked.against, &listened.null) {
        let mut entry = vec![("against", Json::Number(against as f64)), ("peakDb", tenths(null.peak_db)), ("lufs", tenths(null.lufs.unwrap_or(FLOOR_DB)))];
        for (at, field) in kept(true).enumerate() {
            entry.insert(1 + at, field);
        }
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        for (bar, _) in null.bars.iter().enumerate().filter(|(_, (peak, _))| *peak > FLOOR_DB) {
            match ranges.last_mut() {
                Some(last) if last.1 == bar => last.1 = bar + 1,
                _ => ranges.push((bar, bar + 1)),
            }
        }
        if let Some(at) = null.peak_at(0.0, null.seconds).filter(|_| null.peak_db > FLOOR_DB) {
            entry.push(("peakBeat", beat(at)));
        }
        if !ranges.is_empty() {
            let edge = |bar: usize| Json::Number((asked.span.0 + bar as f64 * f64::from(BEATS_PER_BAR)).min(asked.span.1));
            entry.push(("differs", Json::Array(ranges.iter().take(MOST_RANGES).map(|&(from, until)| Json::Array(vec![edge(from), edge(until)])).collect())));
        }
        if ranges.len() > MOST_RANGES {
            entry.push(("moreDiffers", Json::Number((ranges.len() - MOST_RANGES) as f64)));
        }
        if !spans.is_empty() {
            entry.push(("spans", Json::Array(spans.iter().map(|&(from, until)| tenths(null.between(seconds(from), seconds(until)).1)).collect())));
        }
        fields.push(("null", mcp::object(entry)));
    }
    let over = amplitude_db(listened.over).max(0.0);
    fields.extend([
        ("lufs", tenths(heard.lufs.unwrap_or(FLOOR_DB))),
        ("peakDb", tenths(heard.peak_db)),
        ("truePeakDb", tenths(heard.true_peak_db)),
        ("overDb", tenths(over)),
        ("rmsDb", tenths(heard.rms_db)),
        ("crestDb", tenths(heard.peak_db - heard.rms_db)),
        ("correlation", heard.correlation.map_or(Json::Null, |correlation| Json::Number((correlation * 100.0).round() / 100.0))),
        ("sideDb", tenths(heard.side_db)),
        ("bandsDb", bands(heard)),
    ]);
    fields.extend(transients(0.0, heard.seconds).into_iter().filter(|(key, _)| spans.is_empty() || *key == "peakBeat"));
    if details || spans.is_empty() {
        let rows = heard.bars.iter().map(|&(peak, lufs)| Json::Array(vec![tenths(peak), tenths(lufs)])).collect();
        fields.push(("bars", mcp::object(vec![("beatsEach", Json::Number(f64::from(BEATS_PER_BAR))), ("columns", Json::Array(vec![mcp::text("peakDb"), mcp::text("lufs")])), ("rows", Json::Array(rows))])));
    }
    let sections: Vec<(f64, f64)> = spans.iter().map(|&(from, until)| heard.between(seconds(from), seconds(until))).collect();
    if !spans.is_empty() {
        let measured = spans.iter().zip(&sections).map(|(&(from, until), &(lufs, peak))| {
            let mut entry = vec![("fromBeat", Json::Number(from)), ("untilBeat", Json::Number(until)), ("lufs", tenths(lufs)), ("peakDb", tenths(peak))];
            entry.extend(transients(seconds(from), seconds(until)));
            mcp::object(entry)
        });
        fields.push(("spans", Json::Array(measured.collect())));
    }
    let track_peak = |index: usize| listened.tracks.get(index).and_then(Option::as_ref).map_or(FLOOR_DB, |heard| heard.peak_db);
    let mix = asked.lineup.kept().is_none() && asked.alone.is_none();
    if mix {
        if details {
            fields.push(("measured", mcp::text("Mix: post-master. Tracks: after their rack and gain, before returns and master. Returns: after their rack and gain, before master.")));
        }
        let sounding = asked.names.iter().enumerate().filter_map(|(index, name)| {
            let heard = listened.tracks.get(index)?.as_ref().filter(|heard| heard.peak_db > FLOOR_DB)?;
            let mut fields = vec![("path", Json::String(format!("tracks/{index}"))), ("name", Json::String(name.clone())), ("lufs", tenths(heard.lufs.unwrap_or(FLOOR_DB))), ("peakDb", tenths(heard.peak_db)), ("bandsDb", bands(heard))];
            if !spans.is_empty() {
                fields.push(("spans", Json::Array(spans.iter().map(|&(from, until)| tenths(heard.between(seconds(from), seconds(until)).0)).collect())));
            }
            Some(mcp::object(fields))
        });
        fields.push(("tracks", Json::Array(sounding.collect())));
        let returning = listened.returns.iter().enumerate().filter_map(|(index, heard)| {
            let heard = heard.as_ref().filter(|heard| heard.peak_db > FLOOR_DB)?;
            let mut fields = vec![("path", Json::String(format!("returns/{index}"))), ("lufs", tenths(heard.lufs.unwrap_or(FLOOR_DB))), ("peakDb", tenths(heard.peak_db)), ("bandsDb", bands(heard))];
            if !spans.is_empty() {
                fields.push(("spans", Json::Array(spans.iter().map(|&(from, until)| tenths(heard.between(seconds(from), seconds(until)).0)).collect())));
            }
            Some(mcp::object(fields))
        });
        fields.push(("returns", Json::Array(returning.collect())));
    }
    let hops = listened.reductions.len();
    let reduction = |dynamic: &Dynamic, from: usize, until: usize| f64::from(listened.reductions[from.min(hops)..until.min(hops)].iter().map(|hop| hop.get(dynamic.host).and_then(|rows| rows.get(dynamic.row)).copied().unwrap_or(0.0)).fold(0.0, f32::max));
    let reduced: Vec<(&Dynamic, f64)> = asked.dynamics.iter().map(|dynamic| (dynamic, reduction(dynamic, 0, hops))).collect();
    let reduces = |db: f64| (db * 10.0).round() > 0.0;
    let dynamics = reduced.iter().filter(|(dynamic, db)| details || (dynamic.unheard.is_none() && reduces(*db))).map(|(dynamic, db)| {
        let mut fields = vec![("path", Json::String(dynamic.path.clone())), ("kind", mcp::text(dynamic.kind))];
        if let Some(band) = &dynamic.band {
            fields.push(("band", Json::String(band.clone())));
        }
        if let Some(why) = dynamic.unheard.as_deref().or((dynamic.dry && !reduces(*db)).then_some(DRY)) {
            fields.push(("unheard", mcp::text(why)));
            return mcp::object(fields);
        }
        fields.push(("reductionDb", tenths(*db)));
        if !spans.is_empty() {
            fields.push(("spans", Json::Array(spans.iter().map(|&(from, until)| tenths(reduction(dynamic, hop_of(seconds(from)), hop_of(seconds(until)).max(hop_of(seconds(from)) + 1)))).collect())));
        }
        mcp::object(fields)
    });
    fields.push(("dynamics", Json::Array(dynamics.collect())));
    let mut flags: Vec<String> = asked.held.iter().chain(&asked.thinned).chain(&asked.muted).chain(&asked.keyed).map(|told| format!("{told}.")).collect();
    if over > CLIPPED_DB {
        flags.push(format!("Master clipping: {over:.1} dB above full scale before clamping."));
    }
    if heard.true_peak_db > CLIPPED_DB {
        flags.push(format!("True peak: {:.1} dB above full scale.", heard.true_peak_db));
    }
    for (dynamic, db) in reduced.iter().filter(|(dynamic, db)| dynamic.path.starts_with("master") && dynamic.unheard.is_none() && *db > PINNED_DB) {
        flags.push(format!("{} {}: up to {db:.1} dB gain reduction.", dynamic.path, dynamic.kind));
    }
    for (index, name) in asked.names.iter().enumerate().filter(|(index, _)| mix && asked.scheduled.get(*index).copied().unwrap_or(false) && track_peak(*index) < SILENT_DB) {
        flags.push(format!("tracks/{index} {name}: clips present but nearly silent, peak {:.0} dB.", track_peak(index)));
    }
    let sounding = |track: usize, (from, until): (f64, f64)| listened.tracks.get(track).and_then(Option::as_ref).is_some_and(|heard| heard.between(seconds(from), seconds(until)).0 > HEARD_LUFS);
    let crossing = |from: (f64, f64), to: (f64, f64)| asked.names.iter().enumerate().filter(|(track, _)| !sounding(*track, from) && sounding(*track, to)).map(|(_, name)| name.as_str()).collect::<Vec<&str>>();
    for (index, pair) in sections.windows(2).enumerate() {
        let (before, after) = (pair[0].0, pair[1].0);
        if !(before > HEARD_LUFS && after > HEARD_LUFS && (after - before).abs() < FLAT_LU) {
            continue;
        }
        let (first, second) = (spans[index], spans[index + 1]);
        let (entering, leaving) = (crossing(first, second), crossing(second, first));
        let change = match (entering.is_empty(), leaving.is_empty()) {
            (true, true) => continue,
            (false, true) => format!("{} {}", named(&entering), if entering.len() == 1 { "enters" } else { "enter" }),
            (true, false) => format!("{} {}", named(&leaving), if leaving.len() == 1 { "leaves" } else { "leave" }),
            (false, false) => format!("{} {} and {} {}", named(&entering), if entering.len() == 1 { "enters" } else { "enter" }, named(&leaving), if leaving.len() == 1 { "leaves" } else { "leave" }),
        };
        let word = if after < before { "quieter" } else { "louder" };
        flags.push(format!("spans {index} and {}: {change} at one loudness, {:.1} LU {word}", index + 1, (after - before).abs()));
    }
    if heard.correlation.is_some_and(|correlation| correlation < 0.0) {
        flags.push(String::from("Negative stereo correlation: check mono compatibility."));
    }
    if !flags.is_empty() {
        fields.push(("flags", Json::Array(flags.into_iter().map(Json::String).collect())));
    }
    mcp::object(fields).write()
}

impl Host for App {
    fn document(&self) -> Json {
        let mut session = Fields::new();
        let file = self.disk.path.as_deref();
        session.push("projectPath", file.map_or(Json::Null, Json::from));
        session.push("projectName", file.map_or(Json::Null, |file| Json::String(stem_of(file))));
        session.list("folders", self.browser.folders().into_iter().map(Json::String).collect());
        session.list("folderPrompt", self.agent.prompted.iter().map(Prompted::to_json).collect());
        self.session_fields(&mut session);
        let mut document = files::before_tracks(self.with_state(self.project.to_json()), session);
        let mut names = Vec::new();
        wave_names(&document, &mut names);
        let pool = self.pool.waves_summary(&names);
        if !pool.is_empty()
            && let Json::Object(fields) = &mut document
        {
            fields.push((String::from("waves"), Json::Array(pool)));
        }
        document
    }

    fn manual(&self) -> Json {
        files::manual()
    }

    fn rebanded(&mut self, moved: &[(crate::project::Host, usize, Rebanded)]) {
        self.agent.rebanded = moved.to_vec();
    }

    fn adopt(&mut self, document: &Json) -> Result<(), String> {
        let rebanded = std::mem::take(&mut self.agent.rebanded);
        let project = Project::from_json(document).ok_or_else(|| String::from("The document would not read as a project"))?;
        let picked = self.follow_project(project, &rebanded);
        self.pick_rows(picked);
        if self.transport_moved(document) {
            self.transport_from_json(document);
        }
        self.settle_marks();
        Ok(())
    }

    fn connected(&mut self, client: String) {
        self.agent.status.connected(client);
    }

    fn import(&mut self, path: &str) -> Result<Json, String> {
        self.pool.import_wave(path)
    }

    fn import_upload(&mut self, handle: &str) -> Result<(String, Json), String> {
        let (file, bytes) = self.agent.held.uploaded(handle)?;
        self.pool.import_upload(&file, &bytes).map(|wave| (file, wave))
    }

    fn read_import(&self, asked: &str, upload: bool) -> Result<mcp::WaveRead, String> {
        if upload {
            let (file, bytes) = self.agent.held.sent(asked)?;
            let wave = pool::read_upload(&file, &bytes)?;
            return Ok(mcp::WaveRead { file, seconds: wave.seconds(), wave });
        }
        let wave = pool::read_wave(asked)?;
        let seconds = self.pool.wave_at(asked).filter(|kept| kept.frames() > 0).map_or_else(|| wave.seconds(), |kept| kept.seconds());
        Ok(mcp::WaveRead { file: String::from(asked), seconds, wave })
    }

    fn keep_import(&mut self, asked: &str, upload: bool, read: mcp::WaveRead) -> Json {
        if upload {
            self.agent.held.release(asked);
            return self.pool.keep_upload(read.wave, &read.file);
        }
        self.pool.keep_file(read.wave, asked)
    }

    fn upload_waiting(&self, handle: &str) -> Result<(), String> {
        self.agent.held.waiting(handle)
    }

    fn base(&self) -> String {
        self.agent.base()
    }

    fn snap_step(&self) -> i32 {
        self.timeline.grid_step()
    }

    fn play_from(&mut self, beat: Option<f64>, until: Option<f64>) -> Result<String, String> {
        let tick = |beat: f64| ticks(beat.max(0.0)).min(LONGEST_TICKS);
        let start = beat.map_or(self.play_from, tick);
        let end = until.map(tick);
        if let Some(end) = end.filter(|end| *end <= start) {
            return Err(format!("untilBeat {} is not after beat {}, where play starts", beats(end), beats(start)));
        }
        if let Some(firm) = self.project.firm_end.filter(|firm| end.is_some() && start >= *firm) {
            return Err(format!("beat {} lies at or past {}, so no loop fits there; play from before it", beats(start), mcp::song_end(firm)));
        }
        let marks = self.within_end(Marks { range: end.map(|end| Loop { start, end }), from: start });
        self.mark_start(marks.from);
        if end.is_some() {
            self.ruler.remember(marks.range);
        }
        self.play();
        let mut said = match self.loop_beats() {
            Some((from, to)) => format!("Playing from beat {}, looping beats {from} to {to}", beats(marks.from)),
            None => format!("Playing from beat {}", beats(marks.from)),
        };
        if let Some(firm) = self.project.firm_end {
            if marks.from != start {
                said.push_str(&format!("; beat {} pulled back to {}, the last grid line before {}", beats(start), beats(marks.from), mcp::song_end(firm)));
            }
            if end.zip(marks.range).is_some_and(|(asked, held)| asked != held.end) {
                said.push_str(&format!("; untilBeat {} pulled back to {}", until.unwrap_or_default(), mcp::song_end(firm)));
            }
        }
        Ok(said)
    }

    fn stop_playing(&mut self) -> String {
        self.stop();
        String::from("Stopped")
    }

    fn step_back(&mut self) -> Option<String> {
        let (step, song) = (self.history.undo()?, self.disk.song);
        self.restore(step);
        Some(self.stepped("Undone", song))
    }

    fn step_forward(&mut self) -> Option<String> {
        let (step, song) = (self.history.redo()?, self.disk.song);
        self.restore(step);
        Some(self.stepped("Redone", song))
    }

    fn shelves(&self) -> Vec<Shelf> {
        let factory = self.factory_folders().into_iter().map(|path| (path, true));
        let folders = self.browser.folders().into_iter().map(|path| (path, false));
        factory.chain(folders).map(|(path, fixed)| Shelf { name: folder_name(&path), path, fixed }).collect()
    }

    fn relist(&mut self, folder: String) {
        self.requests.push(Request::List { path: folder });
    }

    fn relocate(&mut self, from: String, to: String) {
        self.agent.lands_at = Some((from.clone(), format!("the move of {from} to {to}"), format!("{from} would not move to {to}")));
        self.requests.push(Request::Move { from, to });
    }

    fn trash(&mut self, path: String) {
        self.agent.lands_at = Some((path.clone(), format!("the move of {path} to the trash"), format!("{path} would not go to the trash")));
        self.requests.push(Request::Delete { path });
    }

    fn hearts(&self) -> Vec<String> {
        self.browser.hearts().to_vec()
    }

    fn heart(&mut self, path: String, on: bool) -> bool {
        let changed = self.browser.set_heart(&path, on);
        self.keep_hearts();
        changed
    }

    fn revisions(&mut self) -> &mut mcp::Revisions {
        &mut self.agent.revisions
    }

    fn project_path(&self) -> Option<String> {
        self.disk.path.clone()
    }

    fn save(&mut self, path: String) -> String {
        let own = self.disk.path.as_deref() == Some(path.as_str());
        let (json, save) = self.file_json(!own);
        self.assured(save);
        self.requests.push(Request::Write { path: path.clone(), json, save });
        self.agent.lands_at = Some((path.clone(), writing(&path), unwritten(&path)));
        if own { format!("Saved to {path}, the project's own file") } else { format!("Saved to {path}, now the project's file") }
    }

    fn save_copy(&mut self, to: mcp::Sink) -> String {
        let own = if self.disk.path.is_some() { "the project keeps its own file" } else { "the project, never saved, still has no file of its own" };
        let json = self.copy_json();
        format!("Wrote a copy{}; {own}", self.keep(to, json))
    }

    fn keep(&mut self, to: mcp::Sink, text: String) -> String {
        match to {
            mcp::Sink::File(path) => {
                self.agent.lands_at = Some((path.clone(), writing(&path), unwritten(&path)));
                self.requests.push(Request::Exported { path: path.clone(), bytes: text.into_bytes() });
                format!(" to {path}")
            }
            mcp::Sink::Held { name } => {
                self.note_export(&name, true);
                format!(", {}", self.agent.hold(&name, text.into_bytes()).told())
            }
        }
    }

    fn render(&mut self, to: mcp::Sink, mixdown: &mcp::Mixdown) -> Result<String, String> {
        if self.disk.exporting.is_some() {
            return Err(String::from("An export is rendering already; wait until it lands"));
        }
        let (span, lineup, passes, plain) = (mixdown.span, &mixdown.lineup, mixdown.repeat, mixdown.pcm);
        let extent = if self.ruler.range().is_some() { Extent::Loop } else { Extent::Song };
        let ((start, end), held) = match span {
            Some(span) => self.within_song(span)?,
            None => (self.export_span(extent).ok_or("The song is empty with no loop; pass fromBeat and untilBeat")?, None),
        };
        let held = held.map_or_else(String::new, |held| format!(", {held}"));
        let tail = match span {
            Some((_, until)) if ticks(until) < self.project.end() => audio::Tail::Cut,
            Some(_) => self.song_tail(),
            None => self.export_tail(extent),
        };
        let count = self.project.tracks.len();
        if let Some(&track) = lineup.tracks().iter().find(|track| **track >= count) {
            return Err(absent((track, count)));
        }
        if passes > 1 && audio::Reach::of(self.project.bpm, (start, end), tail, passes).is_some_and(|reach| !reach.whole()) {
            return Err(format!("repeat {passes} of beats {} to {} runs past the 4 GB a .wav holds; lower repeat or shorten the span", beats(start), beats(end)));
        }
        if self.playing {
            self.stop();
        }
        let project = lined(self.project.clone(), lineup, &[]).map_err(absent)?;
        let length = (end - start).saturating_mul(i32::try_from(passes).unwrap_or(i32::MAX));
        self.export_with(to.clone(), length, |app| audio::Export::looped(&project, &app.pool.waves, app.analyses(), (start, end), tail, passes, plain));
        if self.disk.exporting.is_none() {
            return Err(String::from("The render would not start"));
        }
        if let mcp::Sink::File(path) = &to
            && let Err(text) = mcp::housed(self, path)
        {
            self.cancel_export();
            return Err(text);
        }
        let times = if passes == 1 { String::from("once") } else { format!("{passes} times end to end") };
        let soloed = lineup.kept().map_or_else(|| Soloed::of(&project, |_, _| true), |_| None).map_or_else(String::new, |solo| format!(", as {}, leaving out {} ({} to keep {})", solo.is(), solo.silencing(), solo.lift(), solo.them()));
        let (told, header) = (lineup_told(&project, lineup) + &soloed, if plain { ", under a plain PCM header" } else { "" });
        let ending = match tail {
            audio::Tail::Rings => format!(", its tail ringing out past beat {}", beats(end)),
            audio::Tail::Cut | audio::Tail::Swell => format!(", cut at beat {}", beats(end)),
        };
        let into = match &to {
            mcp::Sink::File(path) => format!(", into {path}"),
            mcp::Sink::Held { .. } => String::new(),
        };
        Ok(format!("Rendered beats {} to {} {times}{ending}{held}{told}{header}{into}", beats(start), beats(end)))
    }

    fn swell(&mut self, clip: Option<(usize, usize)>) -> Result<String, String> {
        let (track, index) = match clip {
            Some((track, index)) => {
                let owner = self.project.tracks.get(track).ok_or_else(|| format!("There is no tracks/{track}: the song has {}", mcp::counted(self.project.tracks.len(), "track")))?;
                if index >= owner.clips.len() {
                    return Err(format!("There is no tracks/{track}/clips/{index}: it holds {}", mcp::counted(owner.clips.len(), "clip")));
                }
                (track, index)
            }
            None => match *self.selection.clips.as_slice() {
                [(track, start)] => self.project.tracks.get(track).and_then(|owner| owner.clips.iter().position(|clip| clip.start == start)).map(|index| (track, index)).ok_or("The selected clip is gone; pass clip")?,
                _ => return Err(String::from("Swell takes one selected clip; select one or pass clip as tracks/T/clips/C")),
            },
        };
        if let Some(refusal) = self.swell_refusal(track, index) {
            return Err(refusal);
        }
        if !self.swell_at(track, index) {
            return Err(String::from("The render would not start"));
        }
        Ok(format!("Swelling tracks/{track}/clips/{index}"))
    }

    fn flatten(&mut self, tracks: Option<Vec<usize>>) -> Result<String, String> {
        let named = |app: &App, track: usize| tracked(track, &app.project.tracks[track].name);
        let targets = match tracks {
            Some(tracks) => {
                let count = self.project.tracks.len();
                let mut targets = Vec::new();
                for &track in tracks.iter().rev() {
                    let owner = self.project.tracks.get(track).ok_or_else(|| absent((track, count)))?;
                    if owner.group {
                        return Err(format!("{} is a group; FLATTEN never turns a group into audio, so name its members", named(self, track)));
                    }
                    targets.push(self.flattening_of(track).ok_or_else(|| format!("{} has nothing to render: no clips on it or on a track it follows", named(self, track)))?);
                }
                targets
            }
            None => self.flatten_targets(),
        };
        if targets.is_empty() {
            let picked: Vec<String> = self.selection.picked_tracks().into_iter().filter(|&track| track < self.project.tracks.len()).map(|track| named(self, track)).collect();
            return Err(format!("FLATTEN is not in the app's header, as no track picked there, {}, is an audio or MIDI track with clips on it or on a track it follows; pass track", picked.join(", ")));
        }
        let told: Vec<String> = targets.iter().rev().map(|target| named(self, target.head)).collect();
        self.agent.flat = targets.iter().map(|target| Flat { track: target.head, was: self.project.tracks[target.head].clone(), failed: None }).collect();
        if !self.flatten_tracks(targets) {
            let flat = std::mem::take(&mut self.agent.flat);
            return Err(self.flat_report(flat, "its render would not start").map_or_else(|text| text, |_| String::from("The render would not start")));
        }
        Ok(format!("Flattening {}", told.join(", ")))
    }

    fn purge(&mut self) -> Result<String, String> {
        let doomed = self.purge_empty();
        if doomed.is_empty() {
            return Err(String::from("Nothing to purge: every track holds clips, follows a track that does, holds a staying member or gives a staying row its signal"));
        }
        let named: Vec<String> = doomed.iter().map(|(track, name, kind)| format!("tracks/{track} {name} ({})", kind.to_lowercase())).collect();
        Ok(format!("Purged {}, numbered as before: {}; the tracks left are renumbered, follows and sourceTrack with them", mcp::counted(doomed.len(), "track"), named.join(", ")))
    }

    fn duck(&mut self, row: Option<(crate::project::Host, usize)>) -> Result<String, String> {
        let (host, row) = row.or_else(|| self.shown().filter(|_| self.core_shown())).ok_or("duck takes a sidechain row; pass row as tracks/T/rack/R, returns/N/rack/R or master/rack/R, or open one in the app")?;
        if let Some(refusal) = mcp::duck_refusal(&self.project, host, row, sidechain_signalled) {
            return Err(refusal);
        }
        let before = self.project.clone();
        self.flatten_duck(host, row);
        if self.disk.exporting.is_none() {
            return Ok(mcp::duck_story(&before, &self.project, host, row));
        }
        self.agent.unducked = Some(before);
        Ok(String::from("Printing the duck"))
    }

    fn bounce(&mut self) -> Result<String, String> {
        if !self.bounce_offered() {
            return Err(if self.track_room() { String::from("The app offers no BOUNCE: no time selection is drawn and no loop is set; write loopStartBeat and loopEndBeat to loop the beats to bounce") } else { format!("The app offers no BOUNCE: the song holds {} tracks, the most it can, and a bounce lands on a new one", crate::project::TRACKS) });
        }
        let (start, end) = self.bounce_span().ok_or("The app offers no BOUNCE")?;
        if !self.start_bounce() {
            return Err(String::from("The render would not start"));
        }
        let (at, joins) = self.bounce_slot();
        self.agent.bounce_soloed = Soloed::of(&self.bounced_project(at, joins), |_, _| true).map(|solo| format!("; {}, so the bounce leaves out {}, as the app plays the song: {} and bounce again to take {} in", solo.is(), solo.silencing(), solo.lift(), solo.them()));
        Ok(format!("Bouncing beats {} to {}", beats(start), beats(end)))
    }

    fn reverse(&mut self, track: usize, index: usize) -> Result<String, String> {
        let at = format!("tracks/{track}/clips/{index}");
        let owner = self.project.tracks.get(track).ok_or_else(|| format!("There is no tracks/{track}: the song has {}", mcp::counted(self.project.tracks.len(), "track")))?;
        let clip = owner.clips.get(index).ok_or_else(|| format!("There is no {at}: it holds {}", mcp::counted(owner.clips.len(), "clip")))?;
        if !owner.audio {
            return Err(format!("{at} is on a MIDI track; reverse takes an audio clip, as REV in the wave view, and write reverse true turns a MIDI clip's notes back to front"));
        }
        let was = clip.file.as_ref().map(|file| file.name.clone()).ok_or_else(|| format!("{at} holds no wave to turn back to front"))?;
        if self.pool.wave(&was).is_none_or(|wave| wave.frames() == 0) {
            return Err(format!("{at} plays {was}, which has no sound loaded, so the wave view offers no REV; set wave.path or wave.upload, or import it"));
        }
        let name = self.reverse_clip_at(track, index).map_err(|reason| if reason == TOO_LONG { format!("{at} is too long to turn as one wave: a wave holds {} s at most", crate::wav::LONGEST_SECONDS) } else { format!("{at} plays {was}, which could not be read") })?;
        let level = self.project.tracks[track].clips[index].file.as_ref().map_or(0.0, |file| file.level);
        let restored = if level > 0.0 { format!(", but levelDb {level:.1} gives back what the render lowered to stay under full scale") } else { String::new() };
        Ok(format!("Reversed {at} as heard onto a wave of its own, {name}, in place of {was}: its trims, pitch, warp, level spans, ceilings and fades are in the sound, turned with it, and its wave keys are at their defaults{restored}; reverse it again to turn it back"))
    }

    fn export_midi(&mut self, parts: &[(String, Vec<Json>)], bpm: Option<f64>, span: Option<(f64, f64)>, to: mcp::Sink) -> Result<String, String> {
        let bpm = match bpm {
            Some(bpm) if (LEAST_BPM..=MOST_BPM).contains(&bpm) => bpm,
            Some(_) => return Err(format!("bpm is {LEAST_BPM} to {MOST_BPM}")),
            None => self.project.bpm,
        };
        let (start, end) = span.map_or((0, LONGEST_TICKS), |(from, until)| (ticks(from.max(0.0)), ticks(until).min(LONGEST_TICKS)));
        let mut tracks: Vec<(String, Vec<crate::project::Clip>)> = Vec::new();
        for (name, clips) in parts {
            let mut kept = Vec::new();
            for clip in clips {
                let clip = crate::project::codec::clip_from_json(clip).filter(|clip| clip.file.is_none()).ok_or_else(|| format!("{name} holds a clip that is not MIDI: startBeat, lengthBeats and notes, without a wave"))?;
                if !clip.notes.is_empty() && clip.start < end && clip.end() > start {
                    kept.push(clip);
                }
            }
            if !kept.is_empty() {
                tracks.push((name.clone(), kept));
            }
        }
        if tracks.is_empty() {
            return Err(String::from(if span.is_some() { "No notes between fromBeat and untilBeat" } else { "No notes to write" }));
        }
        let from = if span.is_some() { start } else { tracks.iter().flat_map(|(_, clips)| clips).map(|clip| clip.start).min().unwrap_or(0) };
        for clip in tracks.iter_mut().flat_map(|(_, clips)| clips) {
            *clip = clip.between(from, end, bpm);
        }
        let notes: usize = tracks.iter().flat_map(|(_, clips)| clips).map(|clip| clip.notes.len()).sum();
        let bytes = midi::write(&tracks, bpm);
        let joint = if to.written() { "" } else { "," };
        let landed = self.sent(to, bytes)?;
        let spread = if tracks.len() == 1 { String::new() } else { format!(" on {} tracks", tracks.len()) };
        Ok(format!("Wrote {}{spread} from beat {} at {bpm} bpm{joint} {landed}", mcp::counted(notes, "note"), beats(from)))
    }

    fn ask_folder(&mut self, at: Option<String>) -> String {
        self.prompt_folder(at)
    }

    fn sampled(&self, steps: &[String], beats: &[f64]) -> Result<Vec<f64>, String> {
        mcp::sampled(&self.project, &audio::sent(&self.project), steps, beats)
    }

    fn sent(&self, project: &Project) -> flatten::Sent {
        audio::sent(project)
    }

    fn fresh_rows(&self, kind: &str) -> Vec<Row> {
        fx::Kind::from_name(kind).map(|kind| self.fresh_effect(kind)).unwrap_or_default()
    }

    fn bounce_join(&self, parts: &[Clip], span: (i32, i32), bpm: f64, bounces: &mut mcp::Bounces) -> Result<File, String> {
        self.bounce_for(parts, span, bpm, "join", bounces)
    }

    fn bounce_clip(&self, clip: &Clip, bpm: f64, bounces: &mut mcp::Bounces) -> Result<Option<File>, String> {
        let Some(file) = &clip.file else {
            return Ok(None);
        };
        let whole = match self.pool.wave(&file.name).or_else(|| bounces.waves.iter().find(|wave| wave.name == file.name)) {
            Some(wave) => file.plays_whole(clip.length, wave.frames(), wave.rate, bpm),
            None => bounces.named.contains(&file.name) && file.plays_whole(clip.length, 0, 1.0, bpm),
        };
        if whole {
            return Ok(None);
        }
        self.bounce_for(std::slice::from_ref(clip), (clip.start, clip.end()), bpm, "cut", bounces).map(Some)
    }

    fn keep_wave(&mut self, wave: Arc<Wave>) {
        self.pool.keep(wave, None);
    }

    fn waves(&self, names: &[String]) -> Vec<Json> {
        self.pool.waves_summary(names)
    }

    fn alike(&self, clips: &[crate::project::Clip], like: usize) -> Vec<usize> {
        self.alike_among(clips, like)
    }

    fn heard_until(&self, clip: &crate::project::Clip) -> Option<f64> {
        App::heard_until(self, clip)
    }

    fn export_clip(&mut self, track: usize, index: usize, span: Option<(f64, f64)>, plain: bool, to: mcp::Sink) -> Result<String, String> {
        let at = format!("tracks/{track}/clips/{index}");
        let clip = self.project.tracks.get(track).and_then(|owner| owner.clips.get(index)).cloned().ok_or_else(|| format!("No clip at {at}"))?;
        if clip.file.is_none() {
            return Err(format!("{at} holds notes; a .wav takes an audio clip, and a .mid a MIDI one"));
        }
        let (start, end) = span.map_or((clip.start, clip.end()), |(from, until)| (ticks(from).max(clip.start), ticks(until).min(clip.end())));
        if end <= start {
            return Err(format!("fromBeat and untilBeat lie outside {at}, which plays beats {} to {}", beats(clip.start), beats(clip.end())));
        }
        let (wave, lowered) = self.bounced(std::slice::from_ref(&clip), start, end, str::to_owned).map_err(|reason| if reason == TOO_LONG { format!("{at} is too long to write as one wave") } else { format!("{at}: its wave is missing or empty; set wave.path or wave.upload, or import it") })?;
        let seconds = wave.seconds();
        let fitted = if lowered > 0.0 { format!(", lowered {lowered:.1} dB to stay under full scale") } else { String::new() };
        let header = if plain { ", under a plain PCM header" } else { "" };
        let landed = self.sent(to, wave.wav_headed(plain))?;
        Ok(format!("Wrote {at} as heard, beats {} to {}, {seconds:.3} s{fitted}{header}, {landed}", beats(start), beats(end)))
    }
}

impl App {
    fn bounce_for(&self, parts: &[Clip], (start, end): (i32, i32), bpm: f64, suffix: &str, bounces: &mut mcp::Bounces) -> Result<File, String> {
        let pending = |name: &str| bounces.waves.iter().find(|wave| wave.name == name).map(|wave| wave.frames() > 0).or_else(|| bounces.named.iter().any(|known| known == name).then_some(true));
        let held = |name: &str| self.pool.wave(name).map(|wave| wave.frames() > 0).or_else(|| pending(name));
        let name = clips::bounce_name(parts, held, |first| format!("{first} {suffix}")).map_err(|_| String::from("a wave its audio plays there is missing or empty, so the bounce ⌘J makes of it has nothing to play; import it first"))?;
        let seconds = beats(end - start) * 60.0 / bpm.max(1.0);
        let too_long = || format!("⌘J bounces its audio there into one wave of {seconds:.1} s, past the {} s a wave holds; join a shorter span", crate::wav::LONGEST_SECONDS);
        if seconds > crate::wav::LONGEST_SECONDS as f64 {
            return Err(too_long());
        }
        if !bounces.render {
            bounces.named.push(name.clone());
            return Ok(File::new(name));
        }
        let waves: Vec<Arc<Wave>> = self.pool.waves.iter().chain(&bounces.waves).cloned().collect();
        let (wave, level) = audio::bounce(name, parts, &waves, bpm, start, end).ok_or_else(too_long)?;
        let file = File { level, ..File::new(wave.name.clone()) };
        bounces.named.push(file.name.clone());
        bounces.waves.push(Arc::new(wave));
        Ok(file)
    }

    fn stepped(&self, did: &str, song: u64) -> String {
        if self.disk.song == song {
            return String::from(did);
        }
        let name = self.disk.path.as_deref().map_or_else(|| String::from("one never saved"), |file| format!("{} at {file}", stem_of(file)));
        format!("{did}: that step lay in another song, so the app now holds that song, {name}, in place of the one written to; read it again before writing")
    }

    pub(super) fn duck_landed(&mut self, host: crate::project::Host, row: usize) {
        if let Some(before) = self.agent.unducked.take() {
            let story = mcp::duck_story(&before, &self.project, host, row);
            self.agent.rendered(Ok(story));
        }
    }

    pub(super) fn duck_stopped(&mut self, why: &str) {
        if self.agent.unducked.take().is_some() {
            self.agent.rendered(Err(String::from(why)));
        }
    }

    pub(super) fn bounce_landed(&mut self, at: usize, start: i32, length: i32) {
        let Some(name) = self.project.tracks.get(at).map(|track| track.name.clone()) else {
            return;
        };
        let inside = self.project.group_of(at).map(|group| format!(" inside group tracks/{group} {}", self.project.tracks[group].name)).unwrap_or_default();
        let after = if at + 1 < self.project.tracks.len() { "; the tracks after it are renumbered, follows and sourceTrack with them" } else { "" };
        let soloed = self.agent.bounce_soloed.take().unwrap_or_default();
        self.agent.rendered(Ok(format!("Bounced beats {} to {} into tracks/{at} {name}, a new audio track{inside}, as one clip, tracks/{at}/clips/0, from beat {} for {} beats; its sound {name} is kept in the song with no file{after}{soloed}", beats(start), beats(start + length), beats(start), beats(length))));
    }

    fn sent(&mut self, to: mcp::Sink, bytes: Vec<u8>) -> Result<String, String> {
        match to {
            mcp::Sink::File(path) => {
                mcp::housed(self, &path)?;
                self.requests.push(Request::Exported { path: path.clone(), bytes });
                Ok(format!("into {path}"))
            }
            mcp::Sink::Held { name } => {
                self.note_export(&name, true);
                Ok(self.agent.hold(&name, bytes).told())
            }
        }
    }
}

type Listen = audio::Job<Result<(Listened, Option<Vec<u8>>), String>>;

fn start_staging(project: &Project, document: Json, waves: &[Arc<Wave>], known: audio::Analyses, span: (i32, i32), ceiling: f64) -> Option<audio::Job<Vec<mcp::Level>>> {
    let expected = audio::Reach::of(project.bpm, span, Tail::Cut, 1)?.expected();
    let (project, waves) = (project.clone(), waves.to_vec());
    audio::Job::spawn("bp-headroom", expected, move |counted, watch| {
        let mut levels = Vec::new();
        let mut trial = Some((0.0, project));
        while let Some((lowered, project)) = trial.take() {
            let mut peaks = (0.0, 0.0);
            render_span(&project, &waves, &known, span, (Tail::Cut, 1), (None, &[]), counted, watch, None, |_, _| {}, |_, _| {}, |audio| peaks = audio.master_peaks())?;
            levels.push(mcp::Level { lowered, peak: amplitude_db(peaks.0), between: amplitude_db(peaks.1) });
            trial = mcp::next_lowering(&levels, ceiling).and_then(|next| Some((next, mcp::lowered(&document, next)?)));
        }
        Some(levels)
    })
}

pub(super) struct Listened {
    heard: Heard,
    null: Option<Heard>,
    reductions: Vec<Vec<[f32; RACK_ROWS]>>,
    over: f32,
    tracks: Vec<Option<Heard>>,
    returns: Vec<Option<Heard>>,
    preview: Option<Preview>,
}

struct Preview {
    wav: String,
    cut: bool,
}

struct Previewing {
    mono: Vec<f32>,
    most: usize,
    cut: bool,
}

impl Previewing {
    fn new() -> Previewing {
        let most = (EXPORT_SAMPLE_RATE * PREVIEW_SECONDS).round() as usize;
        Previewing { mono: Vec::with_capacity(most), most, cut: false }
    }

    fn hear(&mut self, left: &[f32], right: &[f32]) {
        let room = self.most - self.mono.len();
        self.cut |= left.len() > room;
        self.mono.extend(left.iter().zip(right).take(room).map(|(l, r)| (l + r) * 0.5));
    }

    fn finish(self) -> Preview {
        let wave = Wave::sound(String::new(), EXPORT_SAMPLE_RATE, 1, crate::wav::Depth::Float32, self.mono);
        let step = EXPORT_SAMPLE_RATE / f64::from(PREVIEW_RATE);
        let frames = (wave.frames() as f64 / step).floor() as usize;
        let data = (frames * 2) as u32;
        let mut header = Vec::with_capacity(44);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&(36 + data).to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&PREVIEW_RATE.to_le_bytes());
        header.extend_from_slice(&(PREVIEW_RATE * 2).to_le_bytes());
        header.extend_from_slice(&2u16.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(b"data");
        header.extend_from_slice(&data.to_le_bytes());
        let mut bytes = header;
        bytes.extend((0..frames).flat_map(|frame| crate::wav::quantized(wave.at(frame as f64 * step, step).0).to_le_bytes()));
        Preview { wav: crate::base64::encode(&bytes), cut: self.cut }
    }
}

struct Nulled {
    ear: Ear,
    left: Vec<f32>,
    right: Vec<f32>,
    at: usize,
}

impl Nulled {
    fn hear(&mut self, left: &[f32], right: &[f32]) -> (&[f32], &[f32]) {
        let end = self.at + left.len();
        if self.left.len() < end {
            self.left.resize(end, 0.0);
            self.right.resize(end, 0.0);
        }
        let heard = std::mem::replace(&mut self.at, end)..end;
        for (held, now) in self.left[heard.clone()].iter_mut().zip(left).chain(self.right[heard.clone()].iter_mut().zip(right)) {
            *held = now - *held;
        }
        self.ear.hear(&self.left[heard.clone()], &self.right[heard.clone()]);
        (&self.left[heard.clone()], &self.right[heard])
    }

    fn finish(mut self) -> Heard {
        self.ear.hear(&self.left[self.at..], &self.right[self.at..]);
        self.ear.finish()
    }
}

fn start_listen(project: &Project, against: Option<Project>, waves: &[Arc<Wave>], known: audio::Analyses, span: (i32, i32), hosts: Vec<crate::project::Host>, (alone, solos): (Option<usize>, Vec<Option<CoreSolo>>), (keep, preview): (Option<bool>, bool)) -> Option<Listen> {
    let expected = audio::Reach::of(project.bpm, span, Tail::Cut, 1)?.expected();
    let bar = (frames_per_beat(EXPORT_SAMPLE_RATE, project.bpm) * f64::from(BEATS_PER_BAR)).round() as usize;
    let hop = ((EXPORT_SAMPLE_RATE * HOP_SECONDS).round() as usize).max(1);
    let (project, waves) = (project.clone(), waves.to_vec());
    audio::Job::spawn("bp-listen", expected, move |counted, watch| {
        let mut nulled = match &against {
            Some(reference) => {
                let (mut left, mut right) = (Vec::new(), Vec::new());
                let held = |l: &[f32], r: &[f32]| {
                    left.extend_from_slice(l);
                    right.extend_from_slice(r);
                };
                let apart = watch.apart();
                if render_span(reference, &waves, &known, span, (Tail::Cut, 1), (alone, &solos), &AtomicUsize::new(0), &apart, None, held, |_, _| {}, |_| {}).is_none() {
                    return apart.tripped().map(|trip| Err(trip_told(reference, trip)));
                }
                Some(Nulled { ear: Ear::sparse(EXPORT_SAMPLE_RATE, bar), left, right, at: 0 })
            }
            None => None,
        };
        let mut ear = Ear::new(EXPORT_SAMPLE_RATE, bar);
        let mut file = keep.map(|_| Wav::new(expected));
        let mut previewing = preview.then(Previewing::new);
        let (mut reductions, mut current, mut over, mut tracks, mut returns) = (Vec::new(), vec![[0.0; RACK_ROWS]; hosts.len()], 0.0, Vec::new(), Vec::new());
        let hear = |left: &[f32], right: &[f32]| {
            ear.hear(left, right);
            if let Some(previewing) = &mut previewing {
                previewing.hear(left, right);
            }
            let changed = nulled.as_mut().map(|nulled| nulled.hear(left, right)).filter(|_| keep == Some(true));
            if let Some(file) = &mut file {
                let (left, right) = changed.unwrap_or((left, right));
                file.append(left, right);
            }
        };
        let gauged = |audio: &Audio, done: usize| {
            audio.deepen(&hosts, &mut current);
            if reductions.len() < done / hop {
                reductions.resize(done / hop, current.clone());
                current.iter_mut().for_each(|rows| *rows = [0.0; RACK_ROWS]);
            }
        };
        render_span(&project, &waves, &known, span, (Tail::Cut, 1), (alone, &solos), counted, watch, Some(bar), hear, gauged, |audio| {
            over = audio.master_peak();
            tracks = audio.heard_tracks();
            returns = audio.heard_returns();
        })?;
        reductions.push(current);
        Some(Ok((Listened { heard: ear.finish(), null: nulled.map(Nulled::finish), reductions, over, tracks, returns, preview: previewing.map(Previewing::finish) }, file.map(Wav::finish))))
    })
}

fn sidechain_signalled(row: &Row) -> Option<bool> {
    match row {
        Row::Effect(slot @ fx::Slot { params: Params::Sidechain(_), .. }) => Some(slot.source().is_some()),
        _ => None,
    }
}
