use super::tools::{self, Host, flag_arg, revision_arg, text_arg};
use super::identity::{self, DRAWN};
use super::{aim, arrange, bands, counted, harmony, library, notes, path, picks, presets};
use crate::arp::Arp;
use crate::grid::Marks;
use sdk::json::{Json, tidy};
use sdk::schema::Fields;
use crate::project::codec::{CENTER_TRAVEL, FIRM_END, Laned, Route, clip_from_json, clip_span, fade_to_json, firm_end_of, fades_from_json, ceiling_from_json, lanes_landed, palette_column, palette_spelled, seed_from_json, span_from_json, takes_decibels};
use crate::project::{BEATS_PER_BAR, Ceiling, Clip, DECKS, DEFAULT_BPM, File, Host as Owner, LEAST_BPM, LONGEST_TICKS, LfoField, MOST_BPM, Note, Project, RACK_ROWS, Rebanded, Row, SEND_COUNT, Slope, SongNote, Span, TRACKS, beats, fresh_id, fresh_seed, is_track_id, moved_index, plays_no_core, removed_index, ticks, warp};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

const MOST_REVISIONS: usize = 32;
const YEAR_2026_MS: u64 = 1_767_225_600_000;
const MOST_PREVIEWED: usize = 40;
const MOST_PLAYED: usize = 8;
const MOST_STRAYED: usize = 12;
const STRAYED: &str = "Paths and track numbers read in the numbering earlier edits left:";
const DISPLACED: &str = "Dropped, one curve or LFO per lane:";
const UNHEARD: &str = "Kept, but not heard:";
const ROWS_LANDED: &str = "Rack rows landed elsewhere, so read and write them there:";
const CLIPS_LANDED: &str = "Clips landed elsewhere, so read and write them there:";
const ENTRIES_LANDED: &str = "Nodes and entries landed elsewhere, so read and write them there:";
const KEPT: &str = "Kept differently, so read it back:";
const PAIRED: &str = "Tracks written without an id, paired with those before this write:";
const MOST_HIDDEN: usize = 12;
const LABELS: [&str; 3] = ["name", "kind", "param"];
const TRACK_KEYS: [&str; 2] = ["sourceTrack", "follows"];
const ID: &str = "id";
const SEED: &str = "seed";
const VALUE: &str = "value";
const RACK: &str = "rack";
const CLIPS: &str = "clips";
const CURVES: &str = "curves";
const NODES: &str = "nodes";
const NOTES: &str = "notes";
const PALETTE: &str = "palette";
const WAVE: &str = "wave";
const SPANS: &str = "spans";
const CEILINGS: &str = "ceilings";
const LANES: [&str; 2] = [CURVES, "lfos"];
const LOOP_KEYS: [&str; 2] = ["loopStartBeat", "loopEndBeat"];
const PLAYHEAD: &str = "playheadBeat";
const BANDS: &str = "bands";
const CROSSOVERS: &str = "crossoversHz";
const IMPORTING: &str = "importing ";
const UPLOADED: &str = "importing upload ";
const WHOLE: &str = "whole sound";
const WHOLES: &str = "Spanned whole, no lengthBeats written:";
const OPERATIONS: [&str; 18] = [VALUE, "scale", "transpose", "fit", "insert", "remove", "copy", "cut", "join", "duplicate", "move", "match", "flatten", "quantize", "double", "halve", "reverse", "chords"];

pub struct Revisions {
    opened: u64,
    last: u64,
    kept: Vec<Revision>,
}

impl Default for Revisions {
    fn default() -> Revisions {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or_default());
        let opened = now.saturating_sub(YEAR_2026_MS);
        Revisions { opened, last: opened, kept: Vec::new() }
    }
}

struct Revision {
    id: u64,
    after: Json,
    changes: Vec<path::Change>,
}

type Sounded = (i32, i32, Note);

struct Sound {
    asked: String,
    held: String,
    upload: bool,
    read: tools::WaveRead,
}

pub(super) struct Edit {
    pub(super) steps: Vec<String>,
    pub(super) sent: Json,
    pub(super) did: Option<Did>,
    pub(super) arranged: bool,
    pub(super) reread: bool,
    pub(super) said: Option<Json>,
    pub(super) shifts: Vec<Shifted>,
    pub(super) kept: Vec<Placed>,
    pub(super) banded: Vec<Banding>,
}

#[derive(Clone, PartialEq)]
pub(super) struct Did {
    pub(super) lead: String,
    pub(super) on: Option<String>,
    pub(super) rest: String,
}

impl Did {
    pub(super) fn plain(said: String) -> Did {
        Did { lead: said, on: None, rest: String::new() }
    }
}

#[derive(Clone)]
pub(super) struct Banding {
    pub(super) row: Vec<String>,
    pub(super) moved: Rebanded,
    pub(super) before: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Shift {
    Insert(usize),
    Remove(usize),
    Move(usize, usize),
}

pub(super) struct Shifted {
    pub(super) list: Vec<String>,
    pub(super) shift: Shift,
}

struct Rebanding {
    row: Vec<String>,
    moved: Rebanded,
    numbered: Option<(Rebanded, usize)>,
}

fn composed(first: &Rebanded, then: &Rebanded) -> Rebanded {
    let follow = |at: Option<usize>, next: &[Option<usize>]| at.and_then(|at| next.get(at).copied().flatten());
    Rebanded { bands: first.bands.map(|band| follow(band, &then.bands)), crossovers: first.crossovers.map(|line| follow(line, &then.crossovers)) }
}

fn carry(inner: &mut [String], list: &[String], carried: impl Fn(usize) -> Option<usize>) -> bool {
    if inner.len() <= list.len() || !inner.starts_with(list) {
        return true;
    }
    let landed = inner[list.len()].parse().ok().and_then(carried);
    if let Some(landed) = landed {
        inner[list.len()] = landed.to_string();
    }
    landed.is_some()
}

#[derive(Default)]
struct Numbering {
    lists: Vec<(Vec<String>, Vec<Option<usize>>)>,
    bands: Vec<Rebanding>,
    strayed: Vec<String>,
}

impl Numbering {
    fn check(&mut self, asked: &Json, at: &[String], pinned: bool, document: &Json) {
        let gap = matches!(asked.get("insert"), Some(Json::Object(_)));
        let stacked = asked.get("join").and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_str).chain(copy_rows(asked)).filter_map(|clip| {
            let mut steps = path::steps(clip.trim());
            path::pinned(&mut steps, document).ok().map(|pinned| (steps, pinned))
        });
        let mut lines: Vec<String> = std::iter::once((at.to_vec(), pinned)).chain(stacked).flat_map(|(steps, pinned)| [self.stray(&steps, gap, pinned, document), self.banded(&steps, document)]).flatten().collect();
        let written = asked.get(VALUE).or_else(|| asked.get("insert").filter(|_| gap));
        if let Some(value) = written.filter(|_| !at.is_empty() && at != ["tracks"]) {
            self.named(value, &mut at.to_vec(), document, &mut lines);
        }
        for line in lines {
            if !self.strayed.contains(&line) {
                self.strayed.push(line);
            }
        }
    }

    fn named(&self, value: &Json, at: &mut Vec<String>, document: &Json, out: &mut Vec<String>) {
        match value {
            Json::Object(fields) => {
                for (key, inner) in fields {
                    at.push(key.clone());
                    self.named(inner, at, document, out);
                    at.pop();
                }
            }
            Json::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    at.push(index.to_string());
                    self.named(item, at, document, out);
                    at.pop();
                }
            }
            index if at.last().is_some_and(|key| TRACK_KEYS.contains(&key.as_str())) => out.extend(index.as_index(TRACKS).and_then(|track| self.renamed(track, at, document))),
            _ => {}
        }
    }

    fn renamed(&self, track: usize, at: &[String], document: &Json) -> Option<String> {
        let (_, known) = self.lists.iter().find(|(list, _)| *list == ["tracks"])?;
        let origin = known.get(track).copied().flatten().filter(|origin| *origin != track)?;
        let owner = [String::from("tracks"), track.to_string()];
        Some(match path::locate(document, &owner).and_then(called) {
            Some(name) => format!("{} {track} names {name}, which was tracks/{origin} before those edits", path::joined(at)),
            None => format!("{} {track} names what was tracks/{origin} before those edits", path::joined(at)),
        })
    }

    fn stray(&self, steps: &[String], gap: bool, pinned: bool, document: &Json) -> Option<String> {
        let (mut was, mut moved) = (Vec::new(), Vec::new());
        for (depth, step) in steps.iter().enumerate() {
            let held = self.lists.iter().find(|(list, _)| *list == steps[..depth]).zip(step.parse::<usize>().ok());
            let Some(((_, known), index)) = held else {
                was.push(step.clone());
                continue;
            };
            let Some(origin) = known.get(index).copied().flatten() else {
                break;
            };
            was.push(origin.to_string());
            let beside = gap && depth + 1 == steps.len() && (index == 0 || known[index - 1] == Some(index - 1));
            if origin != index && !beside && !(pinned && depth == 1) {
                moved.push(match path::locate(document, &steps[..=depth]).and_then(called) {
                    Some(name) => format!("{name}, which was {}", path::joined(&was)),
                    None => format!("what was {}", path::joined(&was)),
                });
            }
        }
        (!moved.is_empty()).then(|| format!("{} landed on {} before those edits", path::joined(steps), moved.join(" before those edits, and on ")))
    }

    fn banded(&self, steps: &[String], document: &Json) -> Option<String> {
        self.bands.iter().find_map(|banding| {
            let (moved, before) = banding.numbered.as_ref()?;
            let [key, at, ..] = steps.strip_prefix(&banding.row[..])? else {
                return None;
            };
            let count = path::locate(document, &banding.row).and_then(Row::from_json).and_then(|row| row.band_count())?;
            let at = at.parse::<usize>().ok()?;
            let (lines, used, was, noun, runs) = match key.as_str() {
                BANDS => (&moved.bands[..], count, *before, "band", "runs"),
                CROSSOVERS => (&moved.crossovers[..], count - 1, before - 1, "crossover", "uses"),
                _ => return None,
            };
            let (place, row) = (path::joined(steps), path::joined(&banding.row));
            if at >= used {
                return (at < was).then(|| format!("{place} landed on a {noun} past the {used} {row} {runs} after those edits"));
            }
            let origin = lines.iter().position(|line| *line == Some(at)).filter(|origin| *origin != at)?;
            Some(format!("{place} landed on what was {row}/{key}/{origin} before those edits"))
        })
    }

    fn rebanded(&self) -> Vec<(Vec<String>, Rebanded)> {
        self.bands.iter().map(|banding| (banding.row.clone(), banding.moved)).collect()
    }

    fn rebanding(&mut self, banding: &Banding) {
        let numbered = |held: Option<&(Rebanded, usize)>| match held {
            Some((moved, before)) => (composed(moved, &banding.moved), *before),
            None => (banding.moved, banding.before),
        };
        match self.bands.iter_mut().find(|held| held.row == banding.row) {
            Some(held) => {
                held.moved = composed(&held.moved, &banding.moved);
                held.numbered = Some(numbered(held.numbered.as_ref()));
            }
            None => self.bands.push(Rebanding { row: banding.row.clone(), moved: banding.moved, numbered: Some(numbered(None)) }),
        }
    }

    fn follow(&mut self, edit: &Edit, document: &Json) {
        let length = |list: &[String]| path::locate(document, list).and_then(Json::as_array).map(<[Json]>::len);
        if edit.did.is_some() {
            for Shifted { list, shift } in &edit.shifts {
                if let Some(length) = length(list) {
                    self.shift(list, *shift, length);
                }
            }
        } else {
            self.forget(&edit.steps);
            if let Some((index, list)) = edit.steps.split_last()
                && let Some((at, length)) = index.parse::<usize>().ok().zip(length(list))
            {
                match &edit.sent {
                    Json::Null if at < length => self.shift(list, Shift::Remove(at), length),
                    Json::Null => {}
                    _ if at == length => self.shift(list, Shift::Insert(at), length),
                    _ => {}
                }
            }
        }
        for banding in &edit.banded {
            self.rebanding(banding);
        }
        for (_, known) in &mut self.lists {
            for (index, placed) in known.iter_mut().enumerate() {
                placed.get_or_insert(index);
            }
        }
    }

    fn shift(&mut self, list: &[String], shift: Shift, length: usize) {
        let carried = |index: usize| match shift {
            Shift::Insert(at) => Some(index + usize::from(index >= at)),
            Shift::Remove(gone) => removed_index(index, gone),
            Shift::Move(from, to) => Some(moved_index(index, from, to)),
        };
        self.lists.retain_mut(|(inner, _)| carry(inner, list, carried));
        self.bands.retain_mut(|banding| carry(&mut banding.row, list, carried));
        if !self.lists.iter().any(|(held, _)| held == list) {
            self.lists.push((list.to_vec(), (0..length).map(Some).collect()));
        }
        let Some((_, known)) = self.lists.iter_mut().find(|(held, _)| held == list) else {
            return;
        };
        match shift {
            Shift::Insert(at) if at <= known.len() => known.insert(at, None),
            Shift::Remove(at) if at < known.len() => {
                known.remove(at);
            }
            Shift::Move(from, to) if from.max(to) < known.len() => {
                known.remove(from);
                known.insert(to, None);
            }
            _ => {}
        }
    }

    fn forget(&mut self, under: &[String]) {
        self.bands.retain(|banding| banding.row.len() <= under.len() || !banding.row.starts_with(under));
        self.repoured(under);
    }

    fn repoured(&mut self, under: &[String]) {
        self.lists.retain(|(list, _)| !list.starts_with(under));
        for banding in &mut self.bands {
            let listed = |key: &str| under.len() == banding.row.len() + 1 && under.starts_with(&banding.row) && under[banding.row.len()] == key;
            if banding.row.starts_with(under) || listed(BANDS) || listed(CROSSOVERS) {
                banding.numbered = None;
            }
        }
    }

    fn settle(&mut self, document: &Json) {
        self.lists.retain(|(list, known)| path::locate(document, list).and_then(Json::as_array).is_some_and(|items| items.len() == known.len()));
    }

    fn settled(&mut self, derived: &[Shifted], document: &Json) {
        for Shifted { list, shift } in derived {
            let length = path::locate(document, list).and_then(Json::as_array).map_or(0, <[Json]>::len);
            let origin = |from: usize| self.lists.iter().find(|(held, _)| held == list).map_or(Some(from), |(_, known)| known.get(from).copied().flatten());
            let kept = match shift {
                Shift::Move(from, to) => Some((*to, origin(*from))),
                Shift::Insert(_) | Shift::Remove(_) => None,
            };
            self.shift(list, *shift, length);
            if let Some((to, origin)) = kept
                && let Some(slot) = self.lists.iter_mut().find(|(held, _)| held == list).and_then(|(_, known)| known.get_mut(to))
            {
                *slot = origin;
            }
        }
    }

    fn strayed(mut self) -> Vec<String> {
        if self.strayed.len() > MOST_STRAYED {
            let more = self.strayed.len() - MOST_STRAYED;
            self.strayed.truncate(MOST_STRAYED);
            self.strayed.push(format!("and {}", counted(more, "more path")));
        }
        self.strayed
    }
}

fn overrun(current: &Json, next: &Json) -> Option<String> {
    let orphan = arrange::orphan(next).filter(|_| arrange::orphan(current).is_none()).map(|track| format!("tracks/{track} would be marked inGroup with no group or member right above it"));
    let crowded = arrange::crowded(next).filter(|_| arrange::crowded(current).is_none());
    let lost = || {
        let kept = Project::from_json(next)?.to_json();
        let dropped: Vec<String> = aim::displaced(next, &kept).into_iter().map(|(at, why)| format!("{at} would be dropped as {why}")).collect();
        if !dropped.is_empty() {
            return Some(dropped.join("; "));
        }
        let (racks, clips) = (Racks::of(next, &[]), Lists::clips(next));
        let laid = clips.relaid(racks.relaid(next).ok()?).ok()?;
        let unkept: Vec<String> = [racks.dropped(next, &|_| false, &[]), clips.dropped(next, &|_| false, &racks), Lists::inner(&laid, &kept).dropped(next, &|_| false, &racks)].concat().into_iter().map(said_at).collect();
        (!unkept.is_empty()).then(|| format!("undone, it would be kept differently: {}", unkept.join("; ")))
    };
    orphan.or(crowded).or_else(lost).map(|why| format!("{why}; read and write instead of undoing"))
}

fn called(item: &Json) -> Option<&str> {
    LABELS.into_iter().find_map(|key| item.get(key).and_then(Json::as_str).map(str::trim).filter(|name| !name.is_empty()))
}

impl Revisions {
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    fn record(&mut self, after: &Json, changes: Vec<path::Change>) -> Option<u64> {
        (!changes.is_empty()).then(|| self.keep(after, changes))
    }

    pub(super) fn mark(&mut self, now: &Json) -> u64 {
        match self.kept.last() {
            Some(last) if path::revised(&last.after, now).changes.is_empty() => last.id,
            _ => self.keep(now, Vec::new()),
        }
    }

    fn keep(&mut self, after: &Json, changes: Vec<path::Change>) -> u64 {
        self.last += 1;
        self.kept.push(Revision { id: self.last, after: after.clone(), changes });
        self.kept.drain(..self.kept.len().saturating_sub(MOST_REVISIONS));
        self.last
    }

    fn kept(&self, id: u64) -> Result<&Revision, String> {
        if let Some(revision) = self.kept.iter().find(|revision| revision.id == id) {
            return Ok(revision);
        }
        Err(if id <= self.opened || id > self.last {
            format!("No revision {id} was made since the app opened, so it names nothing here; read again for a new one")
        } else {
            format!("Revision {id} is no longer kept: the app keeps the last {MOST_REVISIONS}, and none from before the open project was opened; read again for a new one")
        })
    }

    fn reverted(&self, id: u64, current: &Json) -> Result<Json, String> {
        let revision = self.kept(id)?;
        if revision.changes.is_empty() {
            return Err(format!("Revision {id} marks a read, not a write; nothing to undo"));
        }
        path::reverted(current, &revision.after, &revision.changes).and_then(|next| overrun(current, &next).map_or(Ok(next), Err)).map_err(|why| format!("Revision {id} stays: {why}"))
    }

    pub(super) fn document_of(&self, id: u64) -> Result<&Json, String> {
        self.kept(id).map(|revision| &revision.after)
    }
}

pub(super) fn written(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let mut named = Vec::new();
    for (asked, _) in asked(args).unwrap_or_default() {
        let wave = path::steps(text_arg(asked, "path").unwrap_or("")).last().is_some_and(|step| step == WAVE);
        if let Json::Object(fields) = asked {
            fields.iter().for_each(|(key, value)| handles(value, wave || key == WAVE, &mut named));
        }
    }
    applied(host, args).map_err(|why| {
        let held: Vec<&str> = named.iter().map(String::as_str).filter(|handle| host.upload_waiting(handle).is_ok()).collect();
        match held.as_slice() {
            [] => why,
            _ if held.len() == named.len() => format!("{why}; every upload the write names stays held"),
            [one] => format!("{why}; upload {one} stays held"),
            many => format!("{why}; uploads {} stay held", many.join(", ")),
        }
    })
}

fn handles(json: &Json, wave: bool, out: &mut Vec<String>) {
    match json {
        Json::Object(fields) => {
            for (key, value) in fields {
                match value.as_str().map(str::trim) {
                    Some(handle) if wave && key == "upload" => {
                        if !out.iter().any(|known| known == handle) {
                            out.push(String::from(handle));
                        }
                    }
                    _ => handles(value, key == WAVE, out),
                }
            }
        }
        Json::Array(items) => items.iter().for_each(|item| handles(item, false, out)),
        _ => {}
    }
}

fn applied(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let current = host.document();
    let preview = flag_arg(args, "preview");
    let stale = match revision_arg(args, "unchangedSince")? {
        Some(revision) => {
            let then = host.revisions().document_of(revision)?;
            let moved = path::revised(then, &current);
            Some((revision, moved.aligned(then), moved))
        }
        None => None,
    };
    let mut next = current.clone();
    let (mut edits, mut typed, mut waves, mut patterns) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut sounds = presets::Report::default();
    let (shelves, base) = (host.shelves(), host.base());
    let manual = host.manual();
    let files = library::Fetched::of(&shelves);
    let preset = |file: &str| files.file(file).map(|read| Json::clone(&read));
    let fetch = |file: &str| files.file(file).ok();
    let preset_kind = |file: &str| files.file(file).ok().and_then(|fetched| fetched.get("document")?.get("kind")?.as_str().map(String::from));
    let mut held: Vec<Vec<String>> = Vec::new();
    let mut ledger = Ledger::default();
    let requests = asked(args)?;
    let count = requests.len();
    let mut again = Vec::new();
    let mut shifts = Some(Vec::new());
    let mut numbering = Numbering::default();
    let mut bounces = tools::Bounces { render: !preview, waves: Vec::new(), named: Vec::new() };
    let mut given = Vec::new();
    let (mut occupants, mut unnamed): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut sources: Vec<Vec<String>> = Vec::new();
    let mut done: Vec<Did> = Vec::new();
    let mut open = notes::Open::of(&current);
    let mut seeds = Seeds::of(&current);
    let mut identities = identity::Identities::of(&current);
    let mut bound = firm_end_of(&current).unwrap_or(LONGEST_TICKS);
    for (asked, missing) in requests {
        let inserting = matches!(asked.get("insert"), Some(Json::Object(_)));
        let mut at = path::steps(text_arg(asked, "path").unwrap_or(""));
        let pinned = path::pinned(&mut at, &next)?;
        path::ended(&mut at, &next);
        if let Some((_, _, moved)) = &stale {
            occupants.extend(moved.occupant(&at, &next, &current).filter(|_| !pinned));
            unnamed.extend(moved.seated(&at, &next, &current));
            unnamed.extend(lane_rows(asked, &at).iter().filter_map(|row| moved.seated(row, &next, &current)));
            occupants.extend(indexed(asked, &at).into_iter().filter_map(|track| moved.pointed(track, &next, &current)));
            for row in copy_rows(asked) {
                let mut row = path::steps(row.trim());
                let named = path::pinned(&mut row, &next).unwrap_or(true);
                occupants.extend(moved.occupant(&row, &next, &current).filter(|_| !named));
                unnamed.extend(moved.seated(&row, &next, &current));
                sources.push(row);
            }
            let folded = folded_sources(asked, &at);
            unnamed.extend(folded.iter().filter_map(|steps| listed_track(steps)).filter_map(|track| moved.pointed(track, &next, &current)));
            sources.extend(folded);
        }
        numbering.check(asked, &at, pinned, &next);
        ids_given(asked, &at, &mut given)?;
        let mut asked = asked.clone();
        identities.paired(&mut asked, &at, &next);
        let mut asked = pinned_edit(asked, &at, &next)?;
        let picked = picks::settled(&mut asked, &at, &next, &manual, &preset_kind);
        let asked = &asked;
        let own = done.len();
        for mut edit in edit(&*host, asked, at, &next, missing, &mut bounces, &fetch, open.as_ref())? {
            if edit.reread {
                numbering.settled(&ledger.reread(&edit, &next, &held, (&edits, &typed), &manual), &next);
            }
            done.extend(edit.did.clone().filter(|did| !done[own..].contains(did)));
            let seat = arrange::seat(&next, &edit.steps);
            match (edit.did.is_some(), edit.steps.as_slice()) {
                (true, _) => shifts.iter_mut().for_each(|known| known.extend(edit.shifts.iter().filter(|moved| moved.list == ["tracks"]).map(|moved| moved.shift))),
                (false, []) => shifts = None,
                (false, [tracks]) if tracks == "tracks" => shifts = None,
                (false, [tracks, index]) if tracks == "tracks" && edit.sent != Json::Null && path::locate(&next, &edit.steps).is_none() => {
                    let at = index.parse().ok();
                    shifts = shifts.zip(at).map(|(mut known, at)| {
                        known.push(Shift::Insert(at));
                        known
                    });
                }
                _ => {}
            }
            path::unfold(&mut edit.sent, edit.steps.last().map(String::as_str), &next, &fetch)?;
            harmony::unchorded(&mut edit.sent);
            if edit.did.is_none() {
                kept_id(&mut edit.sent, &edit.steps, &next)?;
            }
            let unkept = if edit.did.is_none() { arrange::kept_midi(&next, &edit.steps, &mut edit.sent, &preset_kind) } else { None };
            let kept = unkept.is_some().then(|| edit.steps[..2].to_vec());
            let midi = kept.as_ref().map(|owner| [&owner[..], &[String::from(RACK), String::from("0")]].concat());
            edit.said = unkept.or(edit.said.take());
            identities.written(&mut edit, inserting, &next, &preset_kind);
            typed.push(edit.sent.clone());
            let (steps, rewritten) = (edit.steps.clone(), sounds.rewritten.len());
            let owned: Vec<Vec<String>> = held.iter().filter(|owner| !racked(owner, &steps)).cloned().chain(kept.clone()).collect();
            presets::poured(&mut edit.sent, &mut edit.steps, &mut next, &manual, &preset, &mut sounds)?;
            edit.banded.append(&mut sounds.banded);
            again.push((sounds.rewritten.len() > rewritten).then_some(steps));
            let settled = sounds.settled.take();
            let hosts = settled.as_ref().map_or(&[][..], |(hosts, _)| &hosts[..]);
            sounds.rewritten[rewritten..].iter().filter(|owner| !hosts.contains(owner)).for_each(|owner| ledger.repoured(owner));
            let grown = std::mem::take(&mut sounds.grown);
            let mut poured = Ledger::default();
            if let Some((hosts, scratch)) = &settled {
                let sent = |at: &[String]| edits.iter().chain(std::iter::once(&edit)).any(|edit| edit.did.is_none() && edit.sent != Json::Null && at.starts_with(&edit.steps));
                poured.poured(scratch, &owned, hosts, &sent, if edit.did.is_none() { &grown } else { &[] });
            }
            sounds.rewritten[rewritten..].iter().for_each(|owner| numbering.repoured(owner));
            held.retain(|owner| !racked(owner, &edit.steps) && !sounds.rewritten[rewritten..].contains(owner));
            held.extend(kept.filter(|owner| !hosts.contains(owner)));
            notes::patterned(&mut edit.sent, &edit.steps, &next, &mut patterns)?;
            let marked = pending(&*host, (&shelves, &base), &mut edit.sent, edit.steps.last().is_some_and(|step| step == "wave"), preview, &mut waves)?;
            if !edit.steps.is_empty() {
                path::opened(&mut next, &edit.steps, edit.sent == Json::Null, &manual)?;
                numbering.follow(&edit, &next);
                ledger.follow(&edit, &next, midi.as_deref());
                path::place(&mut next, &edit.steps, edit.sent.clone())?;
                identities.placed(&mut next)?;
                arrange::seated(&next, seat, &edit.steps)?;
            } else if edit.sent.get("kind").and_then(Json::as_str) == Some("project") {
                numbering.follow(&edit, &next);
                ledger.follow(&edit, &next, None);
                next = edit.sent.clone();
            } else {
                return Err(String::from("A whole document says kind project; for one part, pass its path"));
            }
            if let Some(over) = overfull(&next) {
                return Err(format!("Nothing written: {over}"));
            }
            ledger.record(&mut edit, &typed[edits.len()], &mut sounds);
            let firm = edit.did.is_none() && matches!(edit.steps.as_slice(), [] | [_]) && edit.steps.iter().all(|key| key == FIRM_END);
            if marked {
                spanned_whole(&*host, &mut next, &waves, (!firm && bound < LONGEST_TICKS).then_some(bound), &mut ledger.wholes);
                path::locate_mut(&mut next, &edit.steps).into_iter().for_each(unmarked);
                unmarked(&mut edit.sent);
            }
            if firm {
                bound = firm_end_of(&next).map_or(LONGEST_TICKS, |end| end.max(reached(&next, LONGEST_TICKS).0));
            } else if bound < LONGEST_TICKS
                && let (_, Some(past)) = reached(&next, bound)
            {
                return Err(format!("Nothing written: {past}, past {}", arrange::no_room(Some(bound))));
            }
            identified(&mut next, &current);
            seeds.settle(&mut next, &edit)?;
            numbering.settle(&next);
            ledger.settle(&next);
            ledger.extend(poured, &next);
            edits.push(edit);
        }
        ledger.differing.extend(picked);
        open.iter_mut().for_each(|open| open.follow(&next, asked));
    }
    seeds.restore(&mut next);
    let rebanded = numbering.rebanded();
    let strayed = numbering.strayed();
    let operations = operations(&done);
    let named = arrange::numbered(&mut next);
    if let Some(track) = arrange::orphan(&next).filter(|_| arrange::orphan(&current).is_none()) {
        let stranding = shifts.as_deref().and_then(|shifts| arrange::stranding(&next, track, shifts));
        return Err(format!("Nothing written: {}", stranding.unwrap_or_else(|| format!("tracks/{track} would be marked inGroup with no group or member right above it; a member leaves its group by inGroup false at its own path, which moves it below the group"))));
    }
    if let Some(crowded) = arrange::crowded(&next).filter(|_| arrange::crowded(&current).is_none()) {
        return Err(format!("Nothing written: {crowded}"));
    }
    if let Some(shared) = shared_id(&next) {
        return Err(format!("Nothing written: {shared}"));
    }
    let elsewhere = match &stale {
        Some((revision, then, moved)) => {
            let mut reached: Vec<Vec<String>> = edits.iter().map(|edit| edit.steps.clone()).chain(sources).collect();
            let plain = |(edit, again): &(&Edit, &Option<Vec<String>>)| edit.did.is_none() && again.is_none();
            let hosts: Vec<&[String]> = edits.iter().zip(&again).filter(plain).filter_map(|(edit, _)| presets::reshaped(&edit.steps)).collect();
            if !moved.changes.is_empty() && (!sounds.rewritten.is_empty() || !hosts.is_empty()) {
                let was = replayed(then, &edits, &typed, &again, &manual, &preset).ok();
                for owner in &sounds.rewritten {
                    footprint(owner, then, &current, Some(&next), was.as_ref(), &mut reached);
                }
                if !hosts.is_empty() {
                    let settled = |document: &Json| Project::from_json(document).map(|project| project.to_json());
                    let (landed, was) = (settled(&next), was.as_ref().and_then(settled));
                    for owner in hosts {
                        footprint(owner, then, &current, landed.as_ref(), was.as_ref(), &mut reached);
                    }
                }
            }
            let changed: Vec<String> = moved.changes.iter().filter(|change| reached.iter().any(|at| change.reaches(at))).map(|change| path::joined(&change.at)).collect();
            let named = if occupants.is_empty() || !unnamed.is_empty() || !changed.is_empty() { "" } else { ", or name a track by its id to write it wherever it sits" };
            let mut touched: Vec<String> = Vec::new();
            for at in occupants.into_iter().chain(unnamed).chain(changed) {
                if !touched.contains(&at) {
                    touched.push(at);
                }
            }
            if !touched.is_empty() {
                return Err(format!("Nothing written: the song changed since revision {revision} at {}; read with since {revision}{named}", touched.join(", ")));
            }
            (!moved.changes.is_empty()).then(|| format!(" · {} elsewhere since revision {revision}; read with since {revision}", counted(moved.changes.len(), "change")))
        }
        None => None,
    };
    let mut stopped = match parted(&next, &edits)? {
        Cow::Owned(stopped) => Some(stopped),
        Cow::Borrowed(_) => None,
    };
    if preview {
        let revision = host.revisions().mark(&current);
        let (asked, landed) = (stopped.as_ref().unwrap_or(&next), settled(&current, stopped.as_ref().unwrap_or(&next), host.snap_step()));
        let mut after = landed.clone();
        let told = identities.tell(&after, true);
        drawn(&mut after, &current, &given);
        rows_drawn(&mut after, &current, args);
        let displaced = aim::displaced(asked, &after);
        let mut out = previewed(revision, elsewhere, &operations, &current, &after, &strayed);
        listed(&mut out, PAIRED, &identities.tell_tracks(&after));
        let (racks, clips) = (Racks::of(&next, &held), Lists::clips(&next));
        let laid = clips.relaid(racks.relaid(&next)?)?;
        let inner = Lists::inner(&laid, &after);
        let relaid = inner.relaid(laid)?;
        let reported = ledger.reported(&racks, &clips, &inner);
        let sent = |at: &[String]| edits.iter().any(|edit| edit.did.is_none() && edit.sent != Json::Null && at.starts_with(&edit.steps));
        let (ends, covered) = ends_told(asked, &after);
        let differing = uncovered(differing(Meant { edits: &edits, typed: &typed, as_sent: &sounds.as_sent, next: &next, asked: &relaid }, &landed, &manual, (&racks, &clips, &inner), &displaced), &covered);
        let dropped = [racks.dropped(&next, &sent, &displaced), clips.dropped(&next, &sent, &racks), inner.dropped(&next, &sent, &racks)].concat().into_iter().map(said_at);
        let kept: Vec<String> = reported.dropped.iter().cloned().chain(seeds.tell(&after)).chain(told).chain(dropped).chain(ends).chain(differing).collect();
        listed(&mut out, WHOLES, &whole_lines(&ledger.wholes, &clips));
        listed(&mut out, ROWS_LANDED, &[reported.rows, racks.relanded(&after)].concat());
        listed(&mut out, CLIPS_LANDED, &[reported.clips, clips.relanded()].concat());
        listed(&mut out, ENTRIES_LANDED, &[reported.entries, inner.relanded()].concat());
        listed(&mut out, DISPLACED, &reported.displaced.into_iter().chain(displaced.into_iter().map(|(at, why)| format!("{at}: {why}"))).collect::<Vec<_>>());
        listed(&mut out, KEPT, &kept);
        listed(&mut out, UNHEARD, &unheard_lines(&after, &path::compared(&current, &after).values(), &reported.arps, &reported.written, &clips));
        return Ok(out);
    }
    let imports = imported(host, &mut next, stopped.as_mut(), waves, &mut ledger.wholes);
    let racks = Racks::of(&next, &held);
    let clips = Lists::clips(&next);
    let laid = clips.relaid(racks.relaid(&next)?)?;
    bounces.waves.into_iter().for_each(|wave| host.keep_wave(wave));
    if !rebanded.is_empty() {
        host.rebanded(&rebanded_rows(stopped.as_ref().unwrap_or(&next), rebanded));
    }
    host.adopt(stopped.as_ref().unwrap_or(&next))?;
    let kept = host.document();
    let inner = Lists::inner(&laid, &kept);
    let asked = inner.relaid(laid)?;
    let reported = ledger.reported(&racks, &clips, &inner);
    let displaced = aim::displaced(stopped.as_ref().unwrap_or(&next), &kept);
    let details = flag_arg(args, "details");
    let mut out = if details || (count == 1 && edits[0].did.is_none()) { told(&edits, &operations, &next, &kept, &racks) } else { format!("Applied {}", counted(count, "edit")) };
    let compared = path::compared(&current, &kept);
    let before = compared.aligned(&current);
    let changes = compared.values();
    let sent = |at: &[String]| edits.iter().any(|edit| edit.did.is_none() && edit.sent != Json::Null && at.starts_with(&edit.steps));
    let (ends, covered) = ends_told(stopped.as_ref().unwrap_or(&next), &kept);
    let differing = uncovered(differing(Meant { edits: &edits, typed: &typed, as_sent: &sounds.as_sent, next: &next, asked: &asked }, &kept, &manual, (&racks, &clips, &inner), &displaced), &covered);
    let dropped = [racks.dropped(&next, &sent, &displaced), clips.dropped(&next, &sent, &racks), inner.dropped(&next, &sent, &racks)].concat().into_iter().map(said_at);
    let lines: Vec<String> = reported.dropped.iter().cloned().chain(seeds.tell(&kept)).chain(identities.tell(&kept, false)).chain(dropped).chain(ends).chain(differing).collect();
    let unheard = unheard_lines(&kept, &changes, &reported.arps, &reported.written, &clips);
    let relanded: Vec<String> = reported.rows.iter().cloned().chain(racks.relanded(&kept)).collect();
    let overlaps = overlapping(&kept, &changes);
    let played = if edits.iter().any(|edit| edit.arranged) { Vec::new() } else { played(host, &before, &kept, &changes) };
    if let Some(revision) = host.revisions().record(&kept, path::changes(&current, &kept)) {
        out.push_str(&format!(" as revision {revision}"));
    } else {
        out.push_str(" (unchanged)");
    }
    if let Some(elsewhere) = elsewhere {
        out.push_str(&elsewhere);
    }
    if details {
        out.push_str(" · ");
        out.push_str(&summary(&kept));
        listed(&mut out, "Imports:", &imports);
        listed(&mut out, "Presets:", &reported.loaded);
        listed(&mut out, "Patterns:", &patterns);
    } else {
        for (label, count) in [("imports", imports.len()), ("presets", reported.loaded.len()), ("patterns", patterns.len())] {
            if count > 0 {
                out.push_str(&format!(" · {label}: {count}"));
            }
        }
        listed(&mut out, "Operations:", &operations);
    }
    listed(&mut out, STRAYED, &strayed);
    listed(&mut out, "Named as the app names a new track:", &named);
    listed(&mut out, WHOLES, &whole_lines(&ledger.wholes, &clips));
    listed(&mut out, PAIRED, &identities.tell_tracks(&kept));
    listed(&mut out, "Ids of new tracks, each standing in for its index in paths:", &new_ids(&current, &kept));
    listed(&mut out, ROWS_LANDED, &relanded);
    listed(&mut out, CLIPS_LANDED, &[reported.clips, clips.relanded()].concat());
    listed(&mut out, ENTRIES_LANDED, &[reported.entries, inner.relanded()].concat());
    listed(&mut out, "Notes:", &played);
    listed(&mut out, "Preset pitch:", &reported.pitch);
    listed(&mut out, DISPLACED, &reported.displaced.into_iter().chain(displaced.into_iter().map(|(at, why)| format!("{at}: {why}"))).collect::<Vec<_>>());
    listed(&mut out, KEPT, &lines);
    listed(&mut out, UNHEARD, &unheard);
    listed(&mut out, "Kept, overlapping on one track:", &overlaps);
    Ok(out)
}

struct Meant<'a> {
    edits: &'a [Edit],
    typed: &'a [Json],
    as_sent: &'a [Vec<String>],
    next: &'a Json,
    asked: &'a Json,
}

fn differing(meant: Meant, kept: &Json, manual: &Json, (racks, clips, inner): (&Racks, &Lists, &Lists), displaced: &[(String, String)]) -> Vec<String> {
    let Meant { edits, typed, as_sent, next, asked } = meant;
    let explaining: Vec<String> = displaced.iter().filter_map(|(at, _)| racks.landed(&path::steps(at))).map(|steps| path::joined(&steps)).collect();
    let explained = |line: &String| explaining.iter().any(|at| line.strip_prefix(at.as_str()).is_some_and(|rest| rest.starts_with([' ', ':', '/'])));
    let (mut lines, mut seen) = (Vec::new(), Vec::new());
    let own = |at: &str| {
        let steps = racks.written(&clips.written(&inner.written(&path::steps(at))?)?)?;
        if as_sent.iter().any(|kept| steps.starts_with(kept)) { path::locate(next, &steps) } else { said(edits, typed, &path::joined(&steps)) }
    };
    for edit in edits {
        let Some(steps) = racks.landed(&edit.steps).and_then(|steps| clips.landed(&steps)).and_then(|steps| inner.landed(&steps)) else {
            continue;
        };
        if seen.contains(&steps) {
            continue;
        }
        seen.push(steps.clone());
        kept_lines(path::locate(asked, &steps), kept, &steps, manual, &own, &mut lines);
    }
    for at in as_sent.iter().filter_map(|at| racks.landed(at).and_then(|at| clips.landed(&at)).and_then(|at| inner.landed(&at))) {
        if seen.iter().any(|steps| at.starts_with(steps) || steps.starts_with(&at)) {
            continue;
        }
        seen.push(at.clone());
        if let Some(meant) = path::locate(asked, &at) {
            path::differences(meant, path::locate(kept, &at), path::manual_at(manual, kept, &at).flatten(), &path::joined(&at), &own, &mut lines);
        }
    }
    lines.iter().enumerate().filter(|(index, line)| !lines[..*index].contains(line) && !explained(line)).map(|(_, line)| line.clone()).collect()
}

fn kept_lines<'a>(meant: Option<&Json>, kept: &Json, steps: &[String], manual: &Json, own: &dyn Fn(&str) -> Option<&'a Json>, lines: &mut Vec<String>) {
    let at = path::joined(steps);
    let Some(meant) = meant else {
        lines.extend(path::locate(kept, steps).map(|still| format!("{at}: removal kept {}", path::short(still))));
        return;
    };
    let defaulted = path::defaulted(kept, steps, manual);
    let landed = path::locate(&defaulted, steps);
    match path::manual_at(manual, &defaulted, steps) {
        Some(None) if landed.is_none() => lines.push(format!("{at}: not a key here, so it does nothing")),
        guide => path::differences(meant, landed, guide.flatten(), &at, own, lines),
    }
}

struct Racks {
    moved: Vec<Relaid>,
}

type Grown = (Vec<String>, Vec<Option<usize>>, usize);

pub(super) type Placed = (Vec<String>, String);

type Rows = (Vec<(usize, usize)>, Vec<(String, usize)>);

#[derive(Default)]
struct Ledger {
    landings: Vec<Landing>,
    said: Vec<Said>,
    differing: Vec<Placed>,
    pitch: Vec<Placed>,
    loaded: Vec<Placed>,
    written: Vec<Vec<String>>,
    arps: Vec<(bool, Vec<String>)>,
    wholes: Vec<Whole>,
}

struct Landing {
    list: Vec<String>,
    count: usize,
    offset: usize,
    shuffled: bool,
    fresh: bool,
    moved: Vec<(usize, Option<usize>)>,
    added: Vec<(String, Option<usize>)>,
}

struct Said {
    list: Vec<String>,
    item: Option<String>,
    why: String,
    displaced: bool,
}

#[derive(Default)]
struct Reported {
    rows: Vec<String>,
    clips: Vec<String>,
    entries: Vec<String>,
    dropped: Vec<String>,
    displaced: Vec<String>,
    pitch: Vec<String>,
    loaded: Vec<String>,
    written: Vec<Vec<String>>,
    arps: Vec<(bool, Vec<String>)>,
}

impl Landing {
    fn new(list: Vec<String>, document: &Json) -> Landing {
        let count = path::locate(document, &list).and_then(Json::as_array).map_or(0, <[Json]>::len);
        Landing { list, count, offset: 0, shuffled: false, fresh: true, moved: Vec::new(), added: Vec::new() }
    }

    fn heard(&self) -> bool {
        !self.moved.is_empty() || !self.added.is_empty() || self.offset > 0
    }
}

impl Said {
    fn of((at, why): Placed, displaced: bool) -> Said {
        let item = at.last().filter(|step| step.parse::<usize>().is_ok()).cloned();
        let list = at[..at.len() - usize::from(item.is_some())].to_vec();
        Said { list, item, why, displaced }
    }
}

fn shifted(list: &[String], landed: &[Option<usize>], slots: usize) -> Vec<Shifted> {
    let mut origins = vec![None; slots];
    for (written, slot) in landed.iter().enumerate() {
        if let Some(origin) = slot.and_then(|slot| origins.get_mut(slot)) {
            *origin = Some(written);
        }
    }
    arrange::reshuffled(&origins, landed.len()).into_iter().map(|shift| Shifted { list: list.to_vec(), shift }).collect()
}

fn moved_from(landed: &[Option<usize>], offset: usize) -> Vec<(usize, Option<usize>)> {
    landed.iter().enumerate().skip(offset).filter(|(written, slot)| slot.is_some_and(|slot| slot != written - offset)).map(|(written, _)| (written - offset, Some(written))).collect()
}

impl Ledger {
    fn reread(&mut self, edit: &Edit, document: &Json, held: &[Vec<String>], (edits, typed): (&[Edit], &[Json]), manual: &Json) -> Vec<Shifted> {
        let region = edit.steps.clone();
        let sent = &|at: &[String]| edits.iter().any(|edit| edit.did.is_none() && edit.sent != Json::Null && at.starts_with(&edit.steps));
        let within = |at: &[String]| at.starts_with(&region);
        let Some(kept) = Project::from_json(document).map(|project| project.to_json()) else {
            return Vec::new();
        };
        let racks = Racks::among(document, held, within, &[]);
        let mut clips = Lists::clips(document);
        clips.moved.retain(|(list, ..)| within(list));
        let Ok(laid) = racks.relaid(document).and_then(|laid| clips.relaid(laid)) else {
            return Vec::new();
        };
        let inner = Lists::inner(&laid, &kept);
        let Ok(asked) = inner.relaid(laid) else {
            return Vec::new();
        };
        let written = |at: &[String]| clips.written(at).and_then(|at| racks.written(&at));
        let own: Vec<Vec<String>> = edit.shifts.iter().map(|shifted| shifted.list.clone()).collect();
        let (mut landings, mut derived, mut gone) = (Vec::new(), Vec::new(), Vec::new());
        for (list, landed, slots) in inner.moved.iter().filter(|(list, ..)| within(list)) {
            let Some(list) = written(list) else {
                continue;
            };
            let mut landing = Landing::new(list.clone(), document);
            if list.last().is_none_or(|key| key != NOTES) {
                landing.moved = moved_from(landed, 0);
            }
            if !own.contains(&list) {
                derived.extend(shifted(&list, landed, *slots));
            }
            landings.push(landing);
        }
        for (at, why) in inner.gone.iter().filter(|(at, _)| within(at)) {
            let Some((item, list)) = at.split_last() else {
                continue;
            };
            gone.extend(written(list).map(|list| Said { list, item: Some(item.clone()), why: why.clone(), displaced: false }));
        }
        for (list, landed, slots) in &clips.moved {
            let mut landing = Landing::new(list.clone(), document);
            landing.moved = moved_from(landed, 0);
            if !own.contains(list) {
                derived.extend(shifted(list, landed, *slots));
            }
            landings.push(landing);
        }
        gone.extend(clips.dropped(document, sent, &racks).into_iter().map(|placed| Said::of(placed, false)));
        let displaced: Vec<(String, String)> = aim::displaced(document, &kept).into_iter().filter(|(at, _)| within(&path::steps(at))).collect();
        for rack in &racks.moved {
            let at = rack.at(RACK);
            let mut landing = Landing::new(at.clone(), document);
            (landing.offset, landing.shuffled, landing.moved) = (rack.offset, rack.shuffled, moved_from(&rack.landed, rack.offset));
            landing.added = rack.placed(&kept).1.into_iter().map(|(kind, row)| (kind, Some(row))).collect();
            if !own.contains(&at) {
                derived.extend(shifted(&at, &rack.landed, rack.rows));
            }
            landings.push(landing);
            for (key, lanes) in &rack.lanes {
                let list = rack.at(key);
                if !own.contains(&list) {
                    derived.extend(shifted(&list, lanes, lanes.iter().flatten().count()));
                }
            }
            gone.extend(rack.dropped(document, sent, &displaced).into_iter().map(|placed| Said::of(placed, false)));
        }
        let explaining: Vec<String> = displaced.iter().filter_map(|(at, _)| racks.landed(&path::steps(at))).map(|steps| path::joined(&steps)).collect();
        let own = |at: &str| said(edits, typed, &path::joined(&racks.written(&clips.written(&inner.written(&path::steps(at))?)?)?));
        let mut seen = Vec::new();
        for edit in edits {
            let at = if edit.steps.starts_with(&region) { edit.steps.clone() } else if region.starts_with(&edit.steps) { region.clone() } else { continue };
            let Some(steps) = racks.landed(&at).and_then(|at| clips.landed(&at)).and_then(|at| inner.landed(&at)).filter(|steps| !seen.contains(steps)) else {
                continue;
            };
            let mut lines = Vec::new();
            kept_lines(path::locate(&asked, &steps), &kept, &steps, manual, &own, &mut lines);
            let explained = |line: &String| explaining.iter().any(|at| line.strip_prefix(at.as_str()).is_some_and(|rest| rest.starts_with([' ', ':', '/'])));
            let anchor = path::joined(&steps);
            for line in lines.into_iter().filter(|line| !explained(line)) {
                let rest = String::from(line.strip_prefix(anchor.as_str()).unwrap_or(&line));
                if !self.differing.iter().any(|(known, said)| format!("{}{said}", path::joined(known)) == line) {
                    self.differing.push((at.clone(), rest));
                }
            }
            seen.push(steps);
        }
        gone.extend(displaced.into_iter().map(|(at, why)| Said::of((path::steps(&at), why), true)));
        self.landings.extend(landings.into_iter().filter(Landing::heard));
        self.said.extend(gone);
        for Shifted { list, shift } in &derived {
            self.shift(list, *shift);
        }
        derived
    }

    fn poured(&mut self, scratch: &Json, own: &[Vec<String>], hosts: &[Vec<String>], sent: &dyn Fn(&[String]) -> bool, grown: &[Grown]) {
        let Some(settled) = Project::from_json(scratch).map(|project| project.to_json()) else {
            return;
        };
        for rack in Racks::among(scratch, own, |owner| hosts.iter().any(|host| host == owner), grown).moved {
            let (moved, added) = rack.placed(&settled);
            let landing = Landing { list: rack.at(RACK), count: rack.rows, offset: rack.offset, shuffled: rack.shuffled, fresh: false, moved: moved.into_iter().map(|(written, row)| (written, Some(row))).collect(), added: added.into_iter().map(|(kind, row)| (kind, Some(row))).collect() };
            self.said.extend(rack.dropped(scratch, sent, &[]).into_iter().map(|placed| Said::of(placed, false)));
            if landing.heard() {
                self.landings.push(landing);
            }
        }
    }

    fn follow(&mut self, edit: &Edit, document: &Json, kept: Option<&[String]>) {
        if edit.did.is_some() {
            for Shifted { list, shift } in &edit.shifts {
                self.shift(list, *shift);
            }
        } else {
            self.forget(&edit.steps, kept);
            if let Some((index, list)) = edit.steps.split_last()
                && let Some((at, length)) = index.parse::<usize>().ok().zip(path::locate(document, list).and_then(Json::as_array).map(<[Json]>::len))
            {
                match &edit.sent {
                    Json::Null if at < length => self.shift(list, Shift::Remove(at)),
                    Json::Null => {}
                    _ if at == length => self.shift(list, Shift::Insert(at)),
                    _ => {
                        for landing in self.landings.iter_mut().filter(|landing| landing.list == list) {
                            landing.moved.retain(|(_, now)| *now != Some(at));
                            landing.added.retain(|(_, now)| *now != Some(at));
                        }
                    }
                }
            }
        }
        self.landings.iter_mut().for_each(|landing| landing.fresh = false);
    }

    fn record(&mut self, edit: &mut Edit, typed: &Json, sounds: &mut presets::Report) {
        if let Some(own) = edit.said.as_ref().or(edit.did.is_none().then_some(typed)) {
            leaves(own, &mut edit.steps.clone(), &mut self.written);
            self.arps.extend(arped(&edit.steps, own));
        }
        self.differing.append(&mut edit.kept);
        self.pitch.append(&mut sounds.pitch);
        self.loaded.append(&mut sounds.loaded);
    }

    fn shift(&mut self, list: &[String], shift: Shift) {
        let carried = |index: usize| match shift {
            Shift::Insert(at) => Some(index + usize::from(index >= at)),
            Shift::Remove(gone) => removed_index(index, gone),
            Shift::Move(from, to) => Some(moved_index(index, from, to)),
        };
        self.landings.retain_mut(|landing| carry(&mut landing.list, list, carried));
        self.said.retain_mut(|said| carry(&mut said.list, list, carried));
        for lines in [&mut self.differing, &mut self.pitch, &mut self.loaded] {
            lines.retain_mut(|(at, _)| carry(at, list, carried));
        }
        self.written.retain_mut(|at| carry(at, list, carried));
        self.arps.retain_mut(|(_, at)| carry(at, list, carried));
        self.wholes.retain_mut(|whole| carry(&mut whole.at, list, carried));
        for landing in self.landings.iter_mut().filter(|landing| landing.list == list) {
            landing.moved.iter_mut().for_each(|(_, now)| *now = now.and_then(carried));
            if !landing.fresh {
                landing.added.iter_mut().for_each(|(_, now)| *now = now.and_then(carried));
            }
            landing.count = match shift {
                Shift::Insert(_) => landing.count + 1,
                Shift::Remove(gone) if gone < landing.count => landing.count - 1,
                Shift::Remove(_) | Shift::Move(..) => landing.count,
            };
        }
    }

    fn forget(&mut self, under: &[String], kept: Option<&[String]>) {
        let stays = |at: &[String]| !at.starts_with(under) || kept.is_some_and(|kept| at.starts_with(kept));
        self.landings.retain(|landing| stays(&landing.list));
        self.said.retain(|said| stays(&said.list));
        for lines in [&mut self.differing, &mut self.pitch, &mut self.loaded] {
            lines.retain(|(at, _)| stays(at));
        }
        self.written.retain(|at| stays(at));
        self.arps.retain(|(_, at)| stays(at));
        self.wholes.retain(|whole| stays(&whole.at));
    }

    fn repoured(&mut self, owner: &[String]) {
        for key in [RACK, CURVES, "lfos"] {
            self.forget(&[owner, &[String::from(key)]].concat(), None);
        }
    }

    fn extend(&mut self, poured: Ledger, document: &Json) {
        self.landings.extend(poured.landings.into_iter().map(|landing| Landing { count: path::locate(document, &landing.list).and_then(Json::as_array).map_or(0, <[Json]>::len), ..landing }));
        self.said.extend(poured.said);
    }

    fn settle(&mut self, document: &Json) {
        for landing in &mut self.landings {
            if path::locate(document, &landing.list).and_then(Json::as_array).map_or(0, <[Json]>::len) != landing.count {
                landing.moved.clear();
                landing.added.clear();
            }
        }
    }

    fn reported(&self, racks: &Racks, clips: &Lists, inner: &Lists) -> Reported {
        let landed = |at: &[String]| racks.landed(at).and_then(|at| clips.landed(&at)).and_then(|at| inner.landed(&at));
        let mut told = Reported::default();
        for landing in &self.landings {
            let list = landed(&landing.list).unwrap_or_else(|| landing.list.clone());
            let place = |now: Option<usize>| landed(&[&landing.list[..], &[now?.to_string()]].concat())?.last()?.parse::<usize>().ok();
            let moved: Vec<(usize, usize)> = landing.moved.iter().filter_map(|(written, now)| place(*now).filter(|now| now != written).map(|now| (*written, now))).collect();
            match list.last().map(String::as_str) {
                Some(RACK) => {
                    let added: Vec<(String, usize)> = landing.added.iter().filter_map(|(kind, now)| Some((kind.clone(), place(*now)?))).collect();
                    told.rows.extend(rows_relanded(&list, landing.offset, &moved, &added, landing.shuffled));
                }
                Some(CLIPS) => told.clips.extend(list_relanded(&list, &moved)),
                _ => told.entries.extend(list_relanded(&list, &moved)),
            }
        }
        for said in &self.said {
            let list = landed(&said.list).unwrap_or_else(|| said.list.clone());
            let line = said_at((list.into_iter().chain(said.item.clone()).collect(), said.why.clone()));
            if said.displaced { &mut told.displaced } else { &mut told.dropped }.push(line);
        }
        let anchored = |(at, rest): &Placed| format!("{}{rest}", path::joined(&landed(at).unwrap_or_else(|| at.clone())));
        told.dropped.extend(self.differing.iter().map(anchored));
        told.pitch = self.pitch.iter().map(anchored).collect();
        told.loaded = self.loaded.iter().map(anchored).collect();
        told.written = self.written.iter().filter_map(|at| landed(at)).collect();
        for (chose, at) in &self.arps {
            let Some(at) = landed(at) else {
                continue;
            };
            match told.arps.iter_mut().find(|(_, known)| *known == at) {
                Some(known) => known.0 |= chose,
                None => told.arps.push((*chose, at)),
            }
        }
        told
    }
}

fn said_at((at, why): Placed) -> String {
    format!("{}: {why}", path::joined(&at))
}

fn rows_relanded(at: &[String], offset: usize, moved: &[(usize, usize)], added: &[(String, usize)], shuffled: bool) -> Option<String> {
    if moved.is_empty() && offset == 0 && (added.is_empty() || !shuffled) {
        return None;
    }
    let (noun, sit) = if moved.len() == 1 { ("row", "sits") } else { ("rows", "sit") };
    let (written, now): (Vec<String>, Vec<String>) = moved.iter().map(|(written, now)| (written.to_string(), now.to_string())).unzip();
    let keeping = (offset > 0).then(|| String::from("the rack written has no midi row, so the track's own stays at 0"));
    let moved = (!written.is_empty()).then(|| format!("{noun} written {} {sit} at {}", written.join(", "), now.join(", ")));
    let adding = (!added.is_empty()).then(|| format!("the app adding {}", added.iter().map(|(kind, row)| format!("a default {kind} row at {row}")).collect::<Vec<_>>().join(" and ")));
    let said: Vec<String> = [keeping, moved, adding].into_iter().flatten().collect();
    Some(format!("{}: {}", path::joined(at), said.join(", ")))
}

fn list_relanded(list: &[String], moved: &[(usize, usize)]) -> Option<String> {
    if moved.is_empty() {
        return None;
    }
    let (noun, why) = match list.last().map(String::as_str) {
        Some(CLIPS) => ("clip", "a track keeping one clip a start, in startBeat order"),
        Some(PALETTE) => ("entry", "the palette keeping one entry a column, in deck then degree order, its defaults left out"),
        Some(SPANS) => ("span", "a wave keeping its spans in fromSeconds order"),
        Some(CEILINGS) => ("ceiling", "a wave keeping its ceilings in fromSeconds then toSeconds order"),
        _ => ("node", "a curve keeping its nodes in beat order"),
    };
    let (written, now): (Vec<String>, Vec<String>) = moved.iter().map(|(written, now)| (written.to_string(), now.to_string())).unzip();
    let (noun, sit) = if written.len() == 1 { (String::from(noun), "sits") } else { (format!("{}s", noun.strip_suffix('y').map_or_else(|| String::from(noun), |stem| format!("{stem}ie"))), "sit") };
    Some(format!("{}: {noun} written {} {sit} at {}, {why}", path::joined(list), written.join(", "), now.join(", ")))
}

fn racked(owner: &[String], steps: &[String]) -> bool {
    [owner, &[String::from(RACK)]].concat().starts_with(steps)
}

struct Relaid {
    owner: Vec<String>,
    offset: usize,
    rows: usize,
    shuffled: bool,
    landed: Vec<Option<usize>>,
    brought: Vec<usize>,
    lanes: Vec<(&'static str, Vec<Option<usize>>)>,
    riding: Vec<String>,
    strays: Vec<(String, String)>,
}

impl Relaid {
    fn at(&self, key: &str) -> Vec<String> {
        [&self.owner[..], &[String::from(key)]].concat()
    }

    fn list(&self, key: &str) -> Option<&[Option<usize>]> {
        if key == RACK {
            return Some(&self.landed);
        }
        self.lanes.iter().find(|(known, _)| *known == key).map(|(_, list)| &list[..])
    }

    fn row(&self, row: usize) -> usize {
        self.landed.get(row).copied().flatten().unwrap_or(row)
    }

    fn placed(&self, kept: &Json) -> Rows {
        let rows = path::locate(kept, &self.at(RACK)).and_then(Json::as_array).unwrap_or(&[]);
        let bound = rows.len().max(self.rows);
        let moved = self.landed.iter().enumerate().skip(self.offset).filter_map(|(index, row)| row.filter(|row| *row != index - self.offset && *row < bound).map(|row| (index - self.offset, row))).collect();
        let added = (0..rows.len()).filter(|row| !self.landed.contains(&Some(*row)) && !self.brought.contains(row)).map(|row| (String::from(rows[row].get("kind").and_then(Json::as_str).unwrap_or_default()), row)).collect();
        (moved, added)
    }

    fn relanded(&self, kept: &Json) -> Option<String> {
        let (moved, added) = self.placed(kept);
        rows_relanded(&self.at(RACK), self.offset, &moved, &added, self.shuffled)
    }

    fn dropped(&self, document: &Json, sent: &dyn Fn(&[String]) -> bool, displaced: &[(String, String)]) -> Vec<Placed> {
        let mut lines = Vec::new();
        let list = self.at(RACK);
        let entries = path::locate(document, &list).and_then(Json::as_array).unwrap_or(&[]);
        let gone: Vec<String> = entries
            .iter()
            .zip(&self.landed)
            .enumerate()
            .skip(self.offset)
            .filter(|(_, (_, row))| row.is_none())
            .map(|(index, (entry, _))| {
                let index = index - self.offset;
                let at = if sent(&[&list[..], &[index.to_string()]].concat()) { "sent at" } else { "at" };
                match entry.get("kind").and_then(Json::as_str) {
                    Some(kind) => format!("the {kind} {at} row {index}"),
                    None => format!("{} {at} row {index}", path::short(entry)),
                }
            })
            .collect();
        if !gone.is_empty() {
            let counts = if sent(&list) { format!("{} sent, {} kept; ", counted(entries.len() - self.offset, "item"), entries.len() - self.offset - gone.len()) } else { String::new() };
            let lanes = if self.riding.is_empty() { String::new() } else { format!(", with the {} on {}", self.riding.join(" and "), if gone.len() == 1 { "it" } else { "them" }) };
            lines.push((list, format!("{counts}dropped {}{lanes}", gone.join(" and "))));
        }
        let strays = self.strays.iter().filter(|(at, _)| !displaced.iter().any(|(known, _)| known == at));
        lines.extend(strays.map(|(at, why)| (path::steps(at), format!("dropped, {why}"))));
        lines
    }
}

impl Racks {
    fn of(document: &Json, own: &[Vec<String>]) -> Racks {
        Racks::among(document, own, |_| true, &[])
    }

    fn among(document: &Json, own: &[Vec<String>], wanted: impl Fn(&[String]) -> bool, grown: &[Grown]) -> Racks {
        let Some(project) = Project::from_json(document) else {
            return Racks { moved: Vec::new() };
        };
        let owned = |list: &str, index: usize| vec![String::from(list), index.to_string()];
        let tracks = (0..project.tracks.len()).map(|track| (Owner::Track(track), owned("tracks", track)));
        let returns = (0..SEND_COUNT).map(|send| (Owner::Send(send), owned("returns", send)));
        let mut moved = Vec::new();
        for (host, owner) in tracks.chain(returns).chain(std::iter::once((Owner::Master, vec![String::from("master")]))).filter(|(_, owner)| wanted(owner)) {
            let Some(held) = path::locate(document, &owner) else {
                continue;
            };
            let entries = held.get(RACK).and_then(Json::as_array);
            let mut rows = project.rack(host).len();
            let mut landed: Vec<Option<usize>> = entries.map_or_else(Vec::new, |entries| entries.iter().enumerate().map(|(index, entry)| Row::from_json(entry).and_then(|_| presets::settled(&project, host, entries, index))).collect());
            let mut brought = Vec::new();
            if let Some((_, total, grew)) = grown.iter().find(|(grew, ..)| *grew == owner) {
                landed.iter_mut().for_each(|row| *row = row.and_then(|row| total.get(row).copied().flatten()));
                rows = *grew;
                brought = (0..rows).filter(|row| !total.contains(&Some(*row))).collect();
            }
            let shuffled = entries.is_some() && !(landed.len() == rows && landed.iter().enumerate().all(|(index, row)| *row == Some(index)));
            let laned = lanes_landed(held, host, project.cores(host));
            let offset = usize::from(own.contains(&owner));
            if offset == 0 && !shuffled && laned.iter().all(|list| list.iter().enumerate().all(|(index, lane)| *lane == Laned::At(index))) {
                continue;
            }
            let rides = |lane: &Json| lane.get("row").and_then(|row| row.as_index(RACK_ROWS)).is_some_and(|row| landed.get(row).is_some_and(Option::is_none));
            let (mut lanes, mut riding, mut strays) = (Vec::new(), Vec::new(), Vec::new());
            for (key, list) in LANES.into_iter().zip(laned) {
                let written = held.get(key).and_then(Json::as_array).unwrap_or(&[]);
                let mut rode = 0;
                for (index, (lane, why)) in written.iter().zip(&list).enumerate() {
                    match why {
                        Laned::At(_) => {}
                        Laned::Unread if key == "lfos" && lane.get("amount").and_then(Json::as_f64).is_some_and(|amount| amount <= 0.0) => {}
                        _ if rides(lane) => rode += 1,
                        why => strays.push((format!("{}/{key}/{index}", path::joined(&owner)), astray(key, lane, *why))),
                    }
                }
                if rode > 0 {
                    riding.push(counted(rode, if key == "lfos" { "LFO lane" } else { "curve" }));
                }
                lanes.push((key, list.into_iter().map(|lane| if let Laned::At(at) = lane { Some(at) } else { None }).collect()));
            }
            moved.push(Relaid { owner, offset, rows, shuffled, landed, brought, lanes, riding, strays });
        }
        Racks { moved }
    }

    fn relaid<'a>(&self, document: &'a Json) -> Result<Cow<'a, Json>, String> {
        let mut relaid = Cow::Borrowed(document);
        for rack in &self.moved {
            if rack.shuffled {
                let entries = path::locate(document, &rack.at(RACK)).and_then(Json::as_array).unwrap_or(&[]);
                let mut rows = vec![Json::Null; rack.rows];
                for (entry, row) in entries.iter().zip(&rack.landed) {
                    if let Some(slot) = row.and_then(|row| rows.get_mut(row)) {
                        *slot = entry.clone();
                    }
                }
                path::place(relaid.to_mut(), &rack.at(RACK), Json::Array(rows))?;
            }
            for (key, kept) in &rack.lanes {
                if let Some(Json::Array(lanes)) = path::locate(document, &rack.at(key)) {
                    let lanes = lanes.iter().zip(kept).filter(|(_, kept)| kept.is_some()).map(|(lane, _)| arrange::rerowed(lane, &|row| rack.row(row))).collect();
                    path::place(relaid.to_mut(), &rack.at(key), Json::Array(lanes))?;
                }
            }
        }
        Ok(relaid)
    }

    fn relanded(&self, kept: &Json) -> Vec<String> {
        self.moved.iter().filter_map(|rack| rack.relanded(kept)).collect()
    }

    fn dropped(&self, document: &Json, sent: &dyn Fn(&[String]) -> bool, displaced: &[(String, String)]) -> Vec<Placed> {
        self.moved.iter().flat_map(|rack| rack.dropped(document, sent, displaced)).collect()
    }

    fn relays(&self, steps: &[String]) -> bool {
        self.moved.iter().any(|rack| rack.shuffled && steps.len() == rack.owner.len() + 2 && steps.starts_with(&rack.at(RACK)))
    }

    fn landed(&self, steps: &[String]) -> Option<Vec<String>> {
        self.renumbered(steps, |list, index| list.get(index).copied())
    }

    fn written(&self, steps: &[String]) -> Option<Vec<String>> {
        self.renumbered(steps, |list, index| Some(list.iter().position(|at| *at == Some(index))))
    }

    fn renumbered(&self, steps: &[String], to: impl Fn(&[Option<usize>], usize) -> Option<Option<usize>>) -> Option<Vec<String>> {
        let mut steps = steps.to_vec();
        for rack in &self.moved {
            let at = rack.owner.len() + 1;
            let list = steps.get(rack.owner.len()).filter(|_| steps.starts_with(&rack.owner)).and_then(|key| rack.list(key));
            if let Some(index) = list.zip(steps.get(at).and_then(|index| index.parse().ok())).and_then(|(list, index)| to(list, index)) {
                steps[at] = index?.to_string();
            }
        }
        Some(steps)
    }
}

#[derive(Default)]
struct Lists {
    moved: Vec<(Vec<String>, Vec<Option<usize>>, usize)>,
    gone: Vec<(Vec<String>, String)>,
}

impl Lists {
    fn clips(document: &Json) -> Lists {
        let tracks = document.get("tracks").and_then(Json::as_array).map_or(0, |tracks| tracks.len().min(TRACKS));
        let mut lists = Lists::default();
        lists.extend((0..tracks).map(|track| {
            let landed = arrange::sorted_slots(document, track);
            let slots = landed.iter().flatten().count();
            (vec![String::from("tracks"), track.to_string(), String::from(CLIPS)], landed, slots)
        }));
        lists
    }

    fn inner(laid: &Json, kept: &Json) -> Lists {
        let owned = |list: &str, index: usize| vec![String::from(list), index.to_string()];
        let count = kept.get("tracks").and_then(Json::as_array).map_or(0, <[Json]>::len);
        let tracks = (0..count).map(|track| owned("tracks", track));
        let owners = tracks.chain((0..SEND_COUNT).map(|send| owned("returns", send))).chain(std::iter::once(vec![String::from("master")]));
        let mut lists = Lists::default();
        for owner in owners {
            let at = [&owner[..], &[String::from(CURVES)]].concat();
            let held = path::locate(kept, &at).and_then(Json::as_array).unwrap_or(&[]);
            let rack = path::locate(kept, &[&owner[..], &[String::from("rack")]].concat()).and_then(Json::as_array).unwrap_or(&[]);
            let rows = |row: usize| rack.get(row).and_then(Row::from_json).map(|entry| (row, entry));
            for (index, curve) in path::locate(laid, &at).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate().take(held.len()) {
                let decibels = takes_decibels(&held[index], &rows);
                let ticks: Vec<Option<i32>> = curve.get(NODES).and_then(Json::as_array).unwrap_or(&[]).iter().map(|node| node_tick(node, decibels)).collect();
                let mut order: Vec<usize> = (0..ticks.len()).filter(|node| ticks[*node].is_some()).collect();
                order.sort_by_key(|node| ticks[*node]);
                order.dedup_by_key(|node| ticks[*node]);
                if order.len() != held[index].get(NODES).and_then(Json::as_array).map_or(0, <[Json]>::len) {
                    continue;
                }
                let list = [&at[..], &[index.to_string(), String::from(NODES)]].concat();
                let mut landed = vec![None; ticks.len()];
                for (slot, node) in order.iter().enumerate() {
                    landed[*node] = Some(slot);
                }
                for (node, tick) in ticks.iter().enumerate().filter(|(node, _)| landed[*node].is_none()) {
                    let why = match tick.and_then(|tick| order.iter().find(|first| ticks[**first] == Some(tick)).map(|first| (tick, first))) {
                        Some((tick, first)) => format!("dropped, node {first} holds beat {} first, and a curve keeps one node a beat", tidy(beats(tick))),
                        None => format!("dropped, it does not read; a node takes a beat or bar, 0 or more, and a value{}", if decibels { " or valueDb" } else { "" }),
                    };
                    lists.gone.push(([&list[..], &[node.to_string()]].concat(), why));
                }
                lists.extend([(list, landed, order.len())]);
            }
        }
        for track in 0..count {
            let at = vec![String::from("tracks"), track.to_string(), String::from(CLIPS)];
            let held = path::locate(kept, &at).and_then(Json::as_array).unwrap_or(&[]);
            for (index, clip) in path::locate(laid, &at).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate().take(held.len()) {
                let Some(notes) = held[index].get(NOTES).and_then(Json::as_array) else {
                    continue;
                };
                let length = held[index].get("lengthBeats").and_then(Json::as_f64).unwrap_or(0.0) as f32;
                let mut found = 0..;
                let landed: Vec<Option<usize>> = clip.get(NOTES).and_then(Json::as_array).unwrap_or(&[]).iter().map(|note| sounding_note(note, length).then(|| found.next()).flatten()).collect();
                if landed.iter().flatten().count() != notes.len() {
                    continue;
                }
                let list = [&at[..], &[index.to_string(), String::from(NOTES)]].concat();
                for note in (0..landed.len()).filter(|note| landed[*note].is_none()) {
                    lists.gone.push(([&list[..], &[note.to_string()]].concat(), String::from("dropped, a note takes a whole pitch 0 to 127, startBeat 0 or more and lengthBeats above 0; the notes after it moved up one")));
                }
                lists.extend([(list, landed, notes.len())]);
            }
        }
        for track in 0..count {
            let at = vec![String::from("tracks"), track.to_string(), String::from(CLIPS)];
            let held = path::locate(kept, &at).and_then(Json::as_array).unwrap_or(&[]);
            for (index, clip) in path::locate(laid, &at).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate().take(held.len()) {
                if let (Some(written), Some(waved)) = (clip.get(WAVE), held[index].get(WAVE)) {
                    let wave = [&at[..], &[index.to_string(), String::from(WAVE)]].concat();
                    lists.spans(&wave, written, waved);
                    lists.ceilings(&wave, written, waved);
                }
            }
        }
        let written = laid.get(PALETTE).and_then(Json::as_array).unwrap_or(&[]);
        let held = kept.get(PALETTE).and_then(Json::as_array).unwrap_or(&[]);
        let columns: Vec<Option<(usize, i32)>> = written.iter().map(palette_column).collect();
        let overwritten = |index: usize| columns[index].and_then(|column| columns[index + 1..].iter().position(|later| *later == Some(column)).map(|later| (index + 1 + later, column)));
        let landed: Vec<Option<usize>> = (0..written.len()).map(|index| columns[index].filter(|_| overwritten(index).is_none()).and_then(|column| held.iter().position(|entry| palette_column(entry) == Some(column)))).collect();
        if landed.iter().flatten().count() == held.len() {
            for (index, entry) in written.iter().enumerate() {
                let why = match overwritten(index) {
                    _ if columns[index].is_none() => Some(format!("dropped, a palette entry takes deck 0 to {} and degree 1 to 7", DECKS - 1)),
                    Some((later, (deck, degree))) if palette_spelled(entry) => Some(format!("dropped, entry {later} written after it sets deck {deck} degree {degree}, and the palette keeps one entry a column")),
                    _ => None,
                };
                lists.gone.extend(why.map(|why| (vec![String::from(PALETTE), index.to_string()], why)));
            }
            lists.extend([(vec![String::from(PALETTE)], landed, held.len())]);
        }
        lists
    }

    fn spans(&mut self, wave: &[String], written: &Json, held: &Json) {
        let read: Vec<Option<Span>> = written.get(SPANS).and_then(Json::as_array).unwrap_or(&[]).iter().map(span_from_json).collect();
        let mut file = File::new(String::new());
        let mut origins: Vec<usize> = Vec::new();
        for (index, span) in read.iter().enumerate().filter_map(|(index, span)| span.map(|span| (index, span))) {
            let before: Vec<(usize, Span)> = origins.iter().copied().zip(file.spans.iter().copied()).collect();
            let at = file.lay_span(span);
            origins = file.spans.iter().enumerate().map(|(slot, piece)| if slot == at { index } else { before.iter().find(|(_, whole)| whole.from <= piece.from && piece.to <= whole.to).map_or(index, |(origin, _)| *origin) }).collect();
        }
        if file.spans.len() != held.get(SPANS).and_then(Json::as_array).map_or(0, <[Json]>::len) {
            return;
        }
        let list = [wave, &[String::from(SPANS)]].concat();
        let mut landed = Vec::new();
        for (index, span) in read.iter().enumerate() {
            let pieces: Vec<usize> = (0..origins.len()).filter(|slot| origins[*slot] == index).collect();
            let at = [&list[..], &[index.to_string()]].concat();
            let Some(span) = span else {
                self.gone.push((at, format!("dropped, a span takes fromSeconds and toSeconds {} s or more apart and a levelDb", Span::LEAST)));
                landed.push(None);
                continue;
            };
            if let [slot] = pieces[..]
                && file.spans[slot] == *span
            {
                landed.push(Some(slot));
                continue;
            }
            landed.push(None);
            let later: Vec<String> = read.iter().enumerate().skip(index + 1).filter(|(_, other)| other.is_some_and(|other| other.from < span.to && other.to > span.from)).map(|(later, _)| later.to_string()).collect();
            let kept_as = match pieces[..] {
                [] => String::from("dropped, all of it"),
                [slot] => format!("trimmed to {} to {} s at spans/{slot}, the rest", tidy(file.spans[slot].from), tidy(file.spans[slot].to)),
                _ => format!("split into spans {}, the rest", pieces.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")),
            };
            let noun = if later.len() == 1 { "span" } else { "spans" };
            self.gone.push((at, format!("{kept_as} held by {noun} {} written after it, as a later span replaces an earlier one where they overlap", later.join(", "))));
        }
        self.extend([(list, landed, file.spans.len())]);
    }

    fn ceilings(&mut self, wave: &[String], written: &Json, held: &Json) {
        let read: Vec<Option<Ceiling>> = written.get(CEILINGS).and_then(Json::as_array).unwrap_or(&[]).iter().map(ceiling_from_json).collect();
        let mut file = File::new(String::new());
        for ceiling in read.iter().flatten() {
            file.lay_ceiling(*ceiling);
        }
        if file.ceilings.len() != held.get(CEILINGS).and_then(Json::as_array).map_or(0, <[Json]>::len) {
            return;
        }
        let list = [wave, &[String::from(CEILINGS)]].concat();
        let mut landed = vec![None; read.len()];
        for (slot, ceiling) in file.ceilings.iter().enumerate() {
            if let Some(index) = (0..read.len()).find(|index| landed[*index].is_none() && read[*index] == Some(*ceiling)) {
                landed[index] = Some(slot);
            }
        }
        for index in (0..read.len()).filter(|index| read[*index].is_none()) {
            self.gone.push(([&list[..], &[index.to_string()]].concat(), format!("dropped, a ceiling takes fromSeconds and toSeconds {} s or more apart", Span::LEAST)));
        }
        self.extend([(list, landed, file.ceilings.len())]);
    }

    fn extend(&mut self, lists: impl IntoIterator<Item = (Vec<String>, Vec<Option<usize>>, usize)>) {
        self.moved.extend(lists.into_iter().filter(|(_, landed, slots)| *slots != landed.len() || landed.iter().enumerate().any(|(index, at)| *at != Some(index))));
    }

    fn relaid<'a>(&self, mut relaid: Cow<'a, Json>) -> Result<Cow<'a, Json>, String> {
        for (list, landed, slots) in &self.moved {
            let entries = path::locate(&relaid, list).and_then(Json::as_array).unwrap_or(&[]);
            let mut kept = vec![Json::Null; *slots];
            for (entry, at) in entries.iter().zip(landed) {
                if let Some(slot) = at.and_then(|at| kept.get_mut(at)) {
                    *slot = entry.clone();
                }
            }
            path::place(relaid.to_mut(), list, Json::Array(kept))?;
        }
        Ok(relaid)
    }

    fn relanded(&self) -> Vec<String> {
        let moved = |landed: &[Option<usize>]| landed.iter().enumerate().filter_map(|(written, at)| at.filter(|at| *at != written).map(|at| (written, at))).collect::<Vec<_>>();
        self.moved.iter().filter(|(list, _, _)| list.last().is_none_or(|key| key != NOTES)).filter_map(|(list, landed, _)| list_relanded(list, &moved(landed))).collect()
    }

    fn dropped(&self, document: &Json, sent: &dyn Fn(&[String]) -> bool, racks: &Racks) -> Vec<Placed> {
        let mut lines: Vec<Placed> = self.gone.iter().map(|(at, why)| (racks.written(at).unwrap_or_else(|| at.clone()), why.clone())).collect();
        for (list, landed, _) in self.moved.iter().filter(|(list, _, _)| list.last().is_some_and(|key| key == CLIPS)) {
            let gone: Vec<usize> = landed.iter().enumerate().filter(|(_, at)| at.is_none()).map(|(index, _)| index).collect();
            if gone.is_empty() {
                continue;
            }
            let entries = path::locate(document, list).and_then(Json::as_array).unwrap_or(&[]);
            let counts = if sent(list) { format!("{} sent, {} kept; ", counted(entries.len(), "item"), entries.len() - gone.len()) } else { String::new() };
            let (mut unread, mut said) = (Vec::new(), Vec::new());
            for index in gone {
                match arrange::first_at_start(entries, index) {
                    Some((first, start)) => said.push(format!("dropped clip {index}, as clip {first} holds beat {} first, and a track keeps one clip a start", tidy(beats(start)))),
                    None => unread.push(index.to_string()),
                }
            }
            if !unread.is_empty() {
                let noun = if unread.len() == 1 { "clip" } else { "clips" };
                said.insert(0, format!("dropped {noun} {}, as a clip starts at beat 0 or later, lasts a tick, 1/960 beat, or more and ends by beat {}", unread.join(" and "), beats(LONGEST_TICKS)));
            }
            lines.push((list.clone(), format!("{counts}{}", said.join("; "))));
        }
        lines
    }

    fn landed(&self, steps: &[String]) -> Option<Vec<String>> {
        self.renumbered(steps, |landed, index| landed.get(index).copied())
    }

    fn written(&self, steps: &[String]) -> Option<Vec<String>> {
        self.renumbered(steps, |landed, index| Some(landed.iter().position(|at| *at == Some(index))))
    }

    fn renumbered(&self, steps: &[String], to: impl Fn(&[Option<usize>], usize) -> Option<Option<usize>>) -> Option<Vec<String>> {
        let mut steps = steps.to_vec();
        for (list, landed, _) in &self.moved {
            if steps.starts_with(list)
                && let Some(index) = steps.get(list.len()).and_then(|index| index.parse().ok()).and_then(|index| to(landed, index))
            {
                steps[list.len()] = index?.to_string();
            }
        }
        Some(steps)
    }
}

fn sounding_note(note: &Json, length: f32) -> bool {
    let float = |key: &str| note.get(key).and_then(Json::as_f64).map(|value| value as f32).filter(|value| value.is_finite());
    let start = float("startBeat").unwrap_or(0.0);
    note.get("pitch").and_then(Json::as_i64).is_some_and(|pitch| (0..=127).contains(&pitch)) && start >= 0.0 && float("lengthBeats").unwrap_or(length - start) > 0.0
}

fn node_tick(node: &Json, decibels: bool) -> Option<i32> {
    let beat = match (node.get("beat").and_then(Json::as_f64), node.get("bar").and_then(Json::as_f64)) {
        (Some(beat), _) => beat,
        (None, Some(bar)) => (bar - 1.0) * f64::from(BEATS_PER_BAR),
        (None, None) => return None,
    };
    let valued = node.get(VALUE).and_then(Json::as_f64).is_some() || (decibels && node.get("valueDb").and_then(Json::as_f64).is_some());
    Some(ticks(beat)).filter(|tick| valued && (0..=LONGEST_TICKS).contains(tick))
}

fn rebanded_rows(document: &Json, rebanded: Vec<(Vec<String>, Rebanded)>) -> Vec<(Owner, usize, Rebanded)> {
    let Some(project) = Project::from_json(document) else {
        return Vec::new();
    };
    let landed = |row: &[String]| {
        let (host, _) = arrange::rack_of(&project, row)?;
        let (index, list) = row.split_last()?;
        let entries = path::locate(document, list).and_then(Json::as_array)?;
        presets::settled(&project, host, entries, index.parse().ok()?).map(|at| (host, at))
    };
    rebanded.into_iter().filter_map(|(row, moved)| landed(&row).map(|(host, at)| (host, at, moved))).collect()
}

fn astray(key: &str, lane: &Json, why: Laned) -> String {
    let lfo = key == "lfos";
    let param = lane.get("param").and_then(Json::as_str).unwrap_or_default();
    match why {
        Laned::Aimless => String::from("its param, row or send names nothing here to move"),
        Laned::Laneless => format!("{param} takes no lane"),
        Laned::Routed(Route::Send(send)) => format!("a send's lane is written with send {}, not param {param}", send.map_or_else(|| format!("S, 0 to {}", SEND_COUNT - 1), |send| send.to_string())),
        Laned::Routed(Route::Row(row)) => format!("a row's lane is written with row {row} and param {}, not param {param}", param.split_once('.').map(|(_, key)| key).filter(|key| !key.is_empty()).unwrap_or("one of its lanes")),
        Laned::Routed(Route::Setting) => match param.split_once('.').map_or_default(|(_, field)| field) {
            CENTER_TRAVEL => format!("an LFO's center, which {CENTER_TRAVEL} places, moves by a curve on that LFO's lane with lfoParam center, its nodes' travel the exact control position, not param {param}"),
            field => format!("an LFO's {field} moves by a curve on that LFO's lane with lfoParam {field}, not param {param}"),
        },
        Laned::Unread if lfo => String::from("an LFO lane needs an amount above 0"),
        Laned::Unread if lane.get("lfoParam").is_some_and(|field| field.as_str().and_then(LfoField::from_name).is_none()) => String::from("its lfoParam names no field of an LFO"),
        Laned::Unread => String::from("none of its nodes reads; each takes a beat or bar and a value"),
        Laned::Doubled => format!("a second {} on its lane; the lane keeps its first", if lfo { "LFO" } else { "curve" }),
        Laned::Waved | Laned::At(_) => String::from("a curve on a lane whose LFO plays instead"),
    }
}

fn track_ids(document: &Json) -> Vec<String> {
    document.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(|track| track.get(ID)?.as_str().map(String::from)).collect()
}

fn numbered_tracks(tracks: Option<&Json>) -> Vec<(String, &Json)> {
    tracks.and_then(Json::as_array).unwrap_or(&[]).iter().enumerate().map(|(index, track)| (format!("tracks/{index}"), track)).collect()
}

fn ids_given(asked: &Json, at: &[String], given: &mut Vec<String>) -> Result<(), String> {
    for written in [asked.get(VALUE), asked.get("insert")].into_iter().flatten() {
        let tracks = match at {
            [] => numbered_tracks(written.get("tracks")),
            [tracks] if tracks == "tracks" => numbered_tracks(Some(written)),
            [tracks, _] if tracks == "tracks" => vec![(path::joined(at), written)],
            _ => Vec::new(),
        };
        for (at, track) in tracks {
            match track.get(ID) {
                None | Some(Json::Null) => {}
                Some(Json::String(id)) if is_track_id(id) => given.push(id.clone()),
                Some(other) => return Err(format!("Nothing written: {at}/id is {}, not a track's id, which is four lowercase letters and digits, a letter first; a track's id is read only, so leave it out: a track written over one keeps its id, as the guide's Tracks ids tells, and a new track takes a fresh one", path::short(other))),
            }
        }
    }
    Ok(())
}

fn pinned_edit(mut pinned: Json, at: &[String], document: &Json) -> Result<Json, String> {
    let Json::Object(fields) = &mut pinned else {
        return Ok(pinned);
    };
    let track = matches!(at, [tracks, _] if tracks == "tracks");
    for (key, value) in fields.iter_mut() {
        match (key.as_str(), value) {
            ("join" | "copy", Json::Array(items)) => {
                for item in items {
                    if let Json::String(named) = item {
                        *named = path::joined(&tools::song_steps(document, named)?);
                    }
                }
            }
            ("copy", Json::String(row)) => {
                *row = path::joined(&tools::song_steps(document, row)?);
            }
            ("move", moved @ Json::String(_)) => {
                *moved = match path::track_named(document, moved) {
                    Some(found) if track => Json::Number(found? as f64),
                    _ => Json::String(path::joined(&tools::song_steps(document, moved.as_str().unwrap_or_default())?)),
                };
            }
            (VALUE | "insert", written) => {
                let scope = match at {
                    [] => written.clone(),
                    [tracks] if tracks == "tracks" => Json::Object(vec![(String::from("tracks"), written.clone())]),
                    _ => document.clone(),
                };
                sourced(written, &scope, at.last().is_some_and(|key| TRACK_KEYS.contains(&key.as_str())))?;
            }
            _ => {}
        }
    }
    Ok(pinned)
}

fn copy_rows(asked: &Json) -> Vec<&str> {
    match asked.get("copy") {
        Some(Json::String(row)) => vec![row.as_str()],
        Some(Json::Array(rows)) => rows.iter().filter_map(Json::as_str).collect(),
        _ => Vec::new(),
    }
}

fn values_of(asked: &Json) -> impl Iterator<Item = &Json> {
    asked.get(VALUE).into_iter().chain(asked.get("insert").filter(|insert| matches!(insert, Json::Object(_))))
}

fn folded_sources(asked: &Json, at: &[String]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    values_of(asked).for_each(|value| path::folded_sources(value, at.last().map(String::as_str), &mut out));
    out
}

fn indexed(asked: &Json, at: &[String]) -> Vec<usize> {
    let mut out = Vec::new();
    if !(at.is_empty() || at == ["tracks"]) {
        values_of(asked).for_each(|value| referenced(value, at.last().is_some_and(|key| TRACK_KEYS.contains(&key.as_str())), &mut out));
    }
    let clips = asked.get("join").and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_str);
    out.extend(clips.filter_map(|clip| listed_track(&path::steps(clip.trim()))));
    match (asked.get("move"), at) {
        (Some(Json::String(band)), [.., rack, _]) if rack == RACK => out.extend(listed_track(&path::steps(band.trim()))),
        (Some(to), [tracks, _]) if tracks == "tracks" => out.extend(track_at(to)),
        _ => {}
    }
    out
}

fn lane_rows(asked: &Json, at: &[String]) -> Vec<Vec<String>> {
    let hosted = match at {
        [master, ..] if master == "master" => 1,
        [list, _, ..] if list == "tracks" || list == "returns" => 2,
        _ => return Vec::new(),
    };
    let aim = |lane: &Json| lane.get("row").and_then(|row| row.as_index(RACK_ROWS));
    let rows: Vec<usize> = match &at[hosted..] {
        [list] if LANES.contains(&list.as_str()) => values_of(asked).flat_map(|value| value.as_array().unwrap_or(&[]).iter().filter_map(aim)).collect(),
        [list, _] if LANES.contains(&list.as_str()) => values_of(asked).filter_map(aim).collect(),
        [list, _, row] if LANES.contains(&list.as_str()) && row == "row" => values_of(asked).filter_map(|value| value.as_index(RACK_ROWS)).collect(),
        _ => Vec::new(),
    };
    rows.into_iter().map(|row| [&at[..hosted], &[String::from(RACK), row.to_string()]].concat()).collect()
}

fn referenced(json: &Json, track: bool, out: &mut Vec<usize>) {
    match json {
        Json::Object(fields) => fields.iter().for_each(|(key, value)| referenced(value, TRACK_KEYS.contains(&key.as_str()), out)),
        Json::Array(items) => items.iter().for_each(|item| referenced(item, false, out)),
        other if track => out.extend(track_at(other)),
        _ => {}
    }
}

fn track_at(value: &Json) -> Option<usize> {
    match value {
        Json::String(at) => match path::steps(at.trim()).as_slice() {
            [tracks, track] if tracks == "tracks" => track.parse().ok(),
            _ => None,
        },
        other => other.as_index(TRACKS),
    }
}

fn listed_track(steps: &[String]) -> Option<usize> {
    match steps {
        [tracks, track, ..] if tracks == "tracks" => track.parse().ok(),
        _ => None,
    }
}

fn sourced(json: &mut Json, scope: &Json, track: bool) -> Result<(), String> {
    match json {
        Json::String(_) if track => {
            if let Some(found) = path::track_named(scope, json) {
                *json = Json::Number(found? as f64);
            }
        }
        Json::Object(fields) => fields.iter_mut().try_for_each(|(key, value)| sourced(value, scope, TRACK_KEYS.contains(&key.as_str())))?,
        Json::Array(items) => items.iter_mut().try_for_each(|item| sourced(item, scope, false))?,
        _ => {}
    }
    Ok(())
}

fn kept_id(sent: &mut Json, steps: &[String], document: &Json) -> Result<(), String> {
    let owner = match steps {
        [tracks, _, key] if tracks == "tracks" && key == ID => {
            let held = path::locate(document, steps);
            return match held {
                Some(id) if id == sent => Ok(()),
                Some(id) => Err(format!("Nothing written: {} is read only, so the track keeps {}", path::joined(steps), path::short(id))),
                None => Err(format!("Nothing written: {} is read only; a new track takes a fresh id", path::joined(steps))),
            };
        }
        [tracks, _] if tracks == "tracks" => [steps, &[String::from(ID)]].concat(),
        _ => return Ok(()),
    };
    let (Some(held), Json::Object(fields)) = (path::locate(document, &owner).and_then(Json::as_str), sent) else {
        return Ok(());
    };
    match fields.iter().find(|(key, _)| key == ID).map(|(_, id)| id) {
        None | Some(Json::Null) => {
            fields.retain(|(key, _)| key != ID);
            fields.insert(0, (String::from(ID), Json::String(String::from(held))));
            Ok(())
        }
        Some(Json::String(id)) if id == held => Ok(()),
        Some(other) => Err(format!("Nothing written: {} holds the id {held}, and a track's id is read only, so write {held} or leave id out; {} names no track there", path::joined(steps), path::short(other))),
    }
}

fn identified(document: &mut Json, current: &Json) {
    let mut taken = track_ids(current);
    taken.extend(track_ids(document));
    for track in document.get_mut("tracks").and_then(Json::as_array_mut).into_iter().flatten() {
        let Json::Object(keys) = track else {
            continue;
        };
        if keys.iter().any(|(key, id)| key == ID && id.as_str().is_some_and(is_track_id)) {
            continue;
        }
        let id = fresh_id(|id| taken.iter().any(|known| known == id));
        keys.retain(|(key, _)| key != ID);
        keys.insert(0, (String::from(ID), Json::String(id.clone())));
        taken.push(id);
    }
}

struct Seeds {
    untouched: Vec<u64>,
    taken: Vec<(u64, u64)>,
}

impl Seeds {
    fn of(current: &Json) -> Seeds {
        Seeds { untouched: core_seeds(current).into_iter().map(|(seed, _)| seed).collect(), taken: Vec::new() }
    }

    fn settle(&mut self, next: &mut Json, edit: &Edit) -> Result<(), String> {
        let held = core_seeds(next);
        for &seed in &self.untouched {
            let (rewritten, kept): (Vec<&Vec<String>>, Vec<&Vec<String>>) = holders(&held, seed).into_iter().partition(|at| wrote(edit, at));
            if kept.len() != 1 {
                continue;
            }
            for at in rewritten {
                let taken = core_seeds(next);
                let place = at[1].parse::<usize>().ok().zip(at[3].parse::<usize>().ok()).map(|(track, row)| (track * RACK_ROWS + row) as u64);
                let fresh = fresh_seed(place, |free| !holders(&taken, free).is_empty());
                path::place(next, &seeded(at), Json::Number(fresh as f64))?;
                self.taken.push((seed, fresh));
            }
        }
        let held = core_seeds(next);
        self.untouched.retain(|seed| matches!(holders(&held, *seed)[..], [at] if !wrote(edit, at)));
        Ok(())
    }

    fn restore(&mut self, next: &mut Json) {
        self.taken.retain(|&(seed, fresh)| {
            let held = core_seeds(next);
            let [at] = holders(&held, fresh)[..] else {
                return true;
            };
            !(holders(&held, seed).is_empty() && path::place(next, &seeded(at), Json::Number(seed as f64)).is_ok())
        });
    }

    fn tell(&self, kept: &Json) -> Vec<String> {
        let held = core_seeds(kept);
        let line = |&(seed, fresh): &(u64, u64)| match (&holders(&held, fresh)[..], &holders(&held, seed)[..]) {
            ([copy], [holder]) => Some(format!("{}: sent {seed}, kept {fresh}, as {} held seed {seed} before this write and keeps it", path::joined(&seeded(copy)), path::joined(holder))),
            _ => None,
        };
        self.taken.iter().filter_map(line).collect()
    }
}

fn core_seeds(document: &Json) -> Vec<(u64, Vec<String>)> {
    let tracks = document.get("tracks").and_then(Json::as_array).unwrap_or(&[]);
    let cored = |track: &Json| !matches!(track.get("kind").and_then(Json::as_str), Some("audio" | "group"));
    let mut out = Vec::new();
    for (index, track) in tracks.iter().take(TRACKS).enumerate().filter(|(_, track)| cored(track)) {
        for (row, entry) in track.get(RACK).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
            let seed = seed_from_json(entry);
            if seed != 0 && entry.get("kind").and_then(Json::as_str) == Some("core") {
                out.push((seed, vec![String::from("tracks"), index.to_string(), String::from(RACK), row.to_string()]));
            }
        }
    }
    out
}

fn holders(held: &[(u64, Vec<String>)], seed: u64) -> Vec<&Vec<String>> {
    held.iter().filter(|(held, _)| *held == seed).map(|(_, at)| at).collect()
}

fn seeded(core: &[String]) -> Vec<String> {
    [core, &[String::from(SEED)]].concat()
}

fn wrote(edit: &Edit, core: &[String]) -> bool {
    let leaf = seeded(core);
    let said = || edit.said.as_ref().and_then(|said| path::locate(said, &leaf[edit.steps.len()..])).is_some_and(|seed| *seed != Json::Null);
    edit.sent != Json::Null && leaf.starts_with(&edit.steps) && (edit.did.is_none() || said())
}

fn shared_id(document: &Json) -> Option<String> {
    let ids: Vec<Option<&str>> = document.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().map(|track| track.get(ID).and_then(Json::as_str)).collect();
    ids.iter().enumerate().find_map(|(later, id)| {
        let id = (*id)?;
        let first = ids[..later].iter().position(|earlier| *earlier == Some(id))?;
        Some(format!("tracks/{first} and tracks/{later} would share the id {id}, and a track's id is its own and read only; leave id out of a copied track and it takes a fresh one, unless it pairs with another track the song held, as the guide's Tracks ids tells"))
    })
}

fn drawn(after: &mut Json, current: &Json, given: &[String]) {
    let held = track_ids(current);
    for track in after.get_mut("tracks").and_then(Json::as_array_mut).into_iter().flatten() {
        if let Some(id) = track.get_mut(ID)
            && id.as_str().is_some_and(|id| !held.iter().chain(given).any(|known| known == id))
        {
            *id = Json::String(String::from(DRAWN));
        }
    }
}

fn racks_mut(document: &mut Json) -> Vec<&mut Vec<Json>> {
    let Json::Object(fields) = document else {
        return Vec::new();
    };
    let mut racks = Vec::new();
    for (key, value) in fields.iter_mut() {
        match (key.as_str(), value) {
            ("tracks" | "returns", Json::Array(hosts)) => racks.extend(hosts.iter_mut().filter_map(|host| host.get_mut("rack").and_then(Json::as_array_mut))),
            ("master", master) => racks.extend(master.get_mut("rack").and_then(Json::as_array_mut)),
            _ => {}
        }
    }
    racks
}

fn row_ids(document: &Json) -> Vec<String> {
    racks_mut(&mut document.clone()).into_iter().flatten().filter_map(|row| row.get(ID)?.as_str().map(String::from)).collect()
}

fn rows_drawn(after: &mut Json, current: &Json, args: &Json) {
    let held: Vec<String> = row_ids(current).into_iter().chain(identity::sent_ids(args)).collect();
    for row in racks_mut(after).into_iter().flatten() {
        if let Some(id) = row.get_mut(ID)
            && id.as_str().is_some_and(|id| !held.iter().any(|known| known == id))
        {
            *id = Json::String(String::from(DRAWN));
        }
    }
}

fn new_ids(current: &Json, kept: &Json) -> Vec<String> {
    let held = track_ids(current);
    let ids = kept.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().map(|track| track.get(ID).and_then(Json::as_str));
    ids.enumerate().filter_map(|(index, id)| id.filter(|id| !held.iter().any(|known| known == id)).map(|id| format!("tracks/{index} is tracks/{id}"))).collect()
}

pub(super) fn overfull(document: &Json) -> Option<String> {
    let count = |key: &str| document.get(key).and_then(Json::as_array).map_or(0, <[Json]>::len);
    match (count("tracks"), count("returns")) {
        (tracks, _) if tracks > TRACKS => Some(format!("tracks would hold {tracks}, and a song holds {TRACKS} at most")),
        (_, returns) if returns > SEND_COUNT => Some(format!("returns would hold {returns}, and a song holds {SEND_COUNT}, one for each send A-P")),
        _ => None,
    }
}

fn parted<'a>(next: &'a Json, edits: &[Edit]) -> Result<Cow<'a, Json>, String> {
    let mut parted = Cow::Borrowed(next);
    for steps in edits.iter().rev().filter(|edit| edit.did.is_none()).map(|edit| &edit.steps) {
        let fade = steps.iter().position(|step| step == "wave").map_or(steps.len(), |wave| wave + 1);
        let written = steps.get(fade).and_then(|step| Slope::BOTH.into_iter().find(|slope| slope.key() == step));
        if let Some(slope) = written
            && let Some(wave) = path::locate(&parted, &steps[..fade])
        {
            let stopped = fades_from_json(wave, slope).of(slope).map_or(Json::Null, fade_to_json);
            path::place(parted.to_mut(), &steps[..=fade], stopped)?;
        }
    }
    Ok(parted)
}

fn settled(current: &Json, document: &Json, step: i32) -> Json {
    let song = |document: &Json| Project::from_json(document).map(|project| project.to_json());
    let (Some(Json::Object(was)), Some(Json::Object(now)), Json::Object(held), Json::Object(asked)) = (song(current), song(document), current, document) else {
        return document.clone();
    };
    let has = |fields: &[(String, Json)], key: &str| fields.iter().any(|(known, _)| known == key);
    let firm = now.iter().find(|(key, _)| key == FIRM_END).and_then(|(_, beat)| beat.as_f64()).map(ticks);
    let mut marks = Fields::new();
    firm.map_or_else(|| Marks::read(document), |end| Marks::read(document).trimmed(end, step)).spell(&mut marks);
    let marks = marks.into_json();
    let mut fields: Vec<(String, Json)> = asked
        .iter()
        .filter(|(key, _)| !has(&now, key) && !has(&was, key))
        .filter_map(|(key, _)| if path::MOVING.contains(&key.as_str()) { marks.get(key).map(|mark| (key.clone(), mark.clone())) } else { held.iter().find(|(known, _)| known == key).cloned() })
        .collect();
    fields.extend(now);
    Json::Object(fields)
}

fn items<'a>(owner: &'a Json, key: &str) -> &'a [Json] {
    owner.get(key).and_then(Json::as_array).unwrap_or(&[])
}

fn reached(document: &Json, bound: i32) -> (i32, Option<String>) {
    let listed = |key: &str| document.get(key).and_then(Json::as_array).map_or_else(Vec::new, |owners| owners.iter().enumerate().map(|(index, owner)| (format!("{key}/{index}"), owner)).collect());
    let owners = listed("tracks").into_iter().chain(listed("returns")).chain(document.get("master").map(|master| (String::from("master"), master)));
    let (mut reach, mut past) = (0, None);
    for (at, owner) in owners {
        for (index, clip) in items(owner, CLIPS).iter().enumerate() {
            if let Some(end) = clip_span(clip).map(|(start, length)| start + length) {
                reach = reach.max(end);
                if end > bound && past.is_none() {
                    past = Some(format!("{at}/{CLIPS}/{index} would end at beat {}", tidy(beats(end))));
                }
            }
        }
        for (curve, lane) in items(owner, CURVES).iter().enumerate() {
            for (index, node) in items(lane, NODES).iter().enumerate() {
                if let Some(tick) = node_tick(node, true) {
                    reach = reach.max(tick);
                    if tick > bound && past.is_none() {
                        past = Some(format!("{at}/{CURVES}/{curve}/{NODES}/{index} would sit at beat {}", tidy(beats(tick))));
                    }
                }
            }
        }
    }
    (reach, past)
}

fn ends_told(asked: &Json, kept: &Json) -> (Vec<String>, Vec<&'static str>) {
    let (mut lines, mut covered) = (Vec::new(), Vec::new());
    let firm = firm_end_of(kept);
    if let (Some(written), Some(end)) = (firm_end_of(asked), firm)
        && end > written
    {
        lines.push(format!("{FIRM_END} {} raised to {}, where the last clip or automation node ends, as the song end never cuts material", tidy(beats(written)), tidy(beats(end))));
        covered.push(FIRM_END);
    }
    let (wanted, landed) = (Marks::read(asked), Marks::read(kept));
    let given: Vec<String> = LOOP_KEYS.iter().filter_map(|key| asked.get(key).filter(|value| **value != Json::Null).map(|value| format!("{key} {}", path::short(value)))).collect();
    let said = given.join(" and ");
    match (wanted.range, landed.range, firm) {
        (None, _, _) if !given.is_empty() => {
            lines.push(format!("{said}: no loop kept, as a loop takes loopStartBeat 0 or more and loopEndBeat after it"));
            covered.extend(LOOP_KEYS);
        }
        (Some(_), None, Some(end)) => {
            lines.push(format!("{said}: no loop kept, as it starts at or past {}", arrange::song_end(end)));
            covered.extend(LOOP_KEYS);
        }
        (Some(range), Some(held), Some(end)) if held != range => {
            lines.push(format!("{} {} pulled back to {}", LOOP_KEYS[1], tidy(beats(range.end)), arrange::song_end(end)));
            covered.push(LOOP_KEYS[1]);
        }
        _ => {}
    }
    if let Some(end) = firm.filter(|_| wanted.from != landed.from) {
        lines.push(format!("{PLAYHEAD} {} pulled back to {}, the last grid line before {}", tidy(beats(wanted.from)), tidy(beats(landed.from)), arrange::song_end(end)));
        covered.push(PLAYHEAD);
    }
    (lines, covered)
}

fn uncovered(lines: Vec<String>, covered: &[&str]) -> Vec<String> {
    lines.into_iter().filter(|line| !covered.iter().any(|key| line.strip_prefix(key).is_some_and(|rest| rest.starts_with([':', ' '])))).collect()
}

fn said<'a>(edits: &'a [Edit], typed: &'a [Json], at: &str) -> Option<&'a Json> {
    let at = path::steps(at);
    for (edit, typed) in edits.iter().zip(typed).rev().filter(|(edit, _)| at.starts_with(&edit.steps)) {
        let rest = &at[edit.steps.len()..];
        match (&edit.did, &edit.said) {
            (None, _) => return path::locate(typed, rest),
            (Some(_), Some(said)) => {
                if let Some(own) = path::locate(said, rest).filter(|own| **own != Json::Null) {
                    return Some(own);
                }
            }
            (Some(_), None) => {}
        }
    }
    None
}

fn found<'a>(document: &'a Json, at: &[String]) -> &'a Json {
    path::locate(document, at).unwrap_or(&Json::Null)
}

fn footprint(owner: &[String], then: &Json, current: &Json, landed: Option<&Json>, was: Option<&Json>, reached: &mut Vec<Vec<String>>) {
    let (before, now) = (found(then, owner), found(current, owner));
    match (landed, was) {
        (Some(landed), Some(was)) => {
            path::lost(now, found(landed, owner), before, &mut owner.to_vec(), reached);
            path::lost(before, found(was, owner), now, &mut owner.to_vec(), reached);
        }
        _ => reached.push(owner.to_vec()),
    }
}

fn replayed(then: &Json, edits: &[Edit], typed: &[Json], again: &[Option<Vec<String>>], manual: &Json, preset: &dyn Fn(&str) -> Result<Json, String>) -> Result<Json, String> {
    let mut was = then.clone();
    for ((edit, typed), again) in edits.iter().zip(typed).zip(again) {
        let (mut sent, mut steps) = (edit.sent.clone(), edit.steps.clone());
        if let Some(asked) = again {
            (sent, steps) = (typed.clone(), asked.clone());
            presets::poured(&mut sent, &mut steps, &mut was, manual, preset, &mut presets::Report::default())?;
        }
        if steps.is_empty() {
            was = sent;
        } else {
            path::opened(&mut was, &steps, sent == Json::Null, manual)?;
            path::place(&mut was, &steps, sent)?;
        }
    }
    Ok(was)
}

fn operations(done: &[Did]) -> Vec<String> {
    let mut folded: Vec<(&Did, Vec<&str>)> = Vec::new();
    for did in done {
        match (folded.last_mut(), did.on.as_deref()) {
            (Some((held, on)), Some(track)) if !on.is_empty() && !on.contains(&track) && held.lead == did.lead && held.rest == did.rest => on.push(track),
            (_, track) => folded.push((did, track.into_iter().collect())),
        }
    }
    let line = |(did, on): (&Did, Vec<&str>)| match on.as_slice() {
        [] => format!("{}{}", did.lead, did.rest),
        [one] => format!("{} on {one}{}", did.lead, did.rest),
        [first @ .., last] => format!("{} on each of {} and {last}{}", did.lead, first.join(", "), did.rest),
    };
    folded.into_iter().map(line).collect()
}

fn told(edits: &[Edit], operations: &[String], next: &Json, kept: &Json, racks: &Racks) -> String {
    let mut said = operations.to_vec();
    let plain: Vec<&Edit> = edits.iter().filter(|edit| edit.did.is_none()).collect();
    match plain.as_slice() {
        [] => {}
        [one] => {
            let at = path::joined(&one.steps);
            said.push(match (&one.sent, path::locate(kept, &one.steps)) {
                (Json::Null, _) if racks.relays(&one.steps) => format!("Removed {at}"),
                (Json::Null, Some(_)) if shortened(next, kept, &one.steps) => format!("Removed {at}; the items after it moved up one"),
                (Json::Null, Some(still)) => format!("{at} is still there as {}", path::short(still)),
                (Json::Null, None) => format!("Removed {at}"),
                _ if one.steps.is_empty() => String::from("Written, the whole document"),
                _ => format!("Written at {at}"),
            });
        }
        many => said.push(format!("Written at {}", many.iter().map(|edit| if edit.steps.is_empty() { String::from("the whole document") } else { path::joined(&edit.steps) }).collect::<Vec<_>>().join(", "))),
    }
    said.join("; ")
}

fn shortened(next: &Json, kept: &Json, steps: &[String]) -> bool {
    let Some((index, list)) = steps.split_last() else {
        return false;
    };
    let count = |document: &Json| path::locate(document, list).and_then(Json::as_array).map(<[Json]>::len);
    index.parse::<usize>().is_ok() && matches!((count(next), count(kept)), (Some(meant), Some(landed)) if landed <= meant)
}

fn previewed(revision: u64, elsewhere: Option<String>, operations: &[String], current: &Json, next: &Json, strayed: &[String]) -> String {
    let mut lines = vec![format!("Nothing written at revision {revision}; write with unchangedSince {revision}{}", elsewhere.unwrap_or_default())];
    lines.extend(operations.iter().cloned());
    let changes = path::compared(current, next).changes;
    lines.extend(changes.iter().take(MOST_PREVIEWED).map(|change| match &change.was {
        path::Was::Held(before) => format!("{}: was {}, now {}", path::joined(&change.at), shown(before.as_ref()), shown(path::locate(next, &change.at))),
        path::Was::Moved(place) => format!("{}: was {place}, now moved", path::joined(&change.at)),
        path::Was::Removed(place) => format!("{}: was {place}, now removed", path::joined(&change.at)),
    }));
    if changes.len() > MOST_PREVIEWED {
        lines.push(format!("and {} more", changes.len() - MOST_PREVIEWED));
    }
    if changes.is_empty() {
        lines.push(String::from("Nothing would change"));
    }
    let mut out = lines.join("\n");
    listed(&mut out, STRAYED, strayed);
    out
}

fn shown(value: Option<&Json>) -> String {
    match value {
        None => String::from("nothing"),
        Some(scalar @ (Json::Number(_) | Json::Bool(_) | Json::String(_) | Json::Null)) => scalar.write_at(0),
        Some(other) => path::short(other),
    }
}

fn pending(host: &dyn Host, reach: (&[library::Shelf], &str), json: &mut Json, wave: bool, preview: bool, out: &mut Vec<Sound>) -> Result<bool, String> {
    match json {
        Json::Object(fields) if wave => {
            let given = |key: &str| fields.iter().find(|(known, _)| known == key).and_then(|(_, value)| value.as_str()).map(String::from);
            let (asked, upload) = match (given("path"), given("upload")) {
                (None, None) => {
                    let named = given("name").is_some();
                    if named && !fields.iter().any(|(key, _)| key == WHOLE) {
                        fields.push((String::from(WHOLE), Json::Bool(true)));
                    }
                    return Ok(named);
                }
                (Some(_), Some(_)) => return Err(String::from("A wave's path names a .wav in a browser folder and its upload a file sent to /upload; a wave takes one of the two")),
                (Some(path), None) => (path, false),
                (None, Some(handle)) => (String::from(handle.trim()), true),
            };
            if preview {
                return Err(String::from(if upload { "preview does not import waves; import it first or write without preview" } else { "preview does not import waves; import first or write without preview" }));
            }
            let (asked, held) = if upload {
                host.upload_waiting(&asked)?;
                let held = format!("{UPLOADED}{asked}");
                (asked, held)
            } else {
                let path = library::whole(reach.0, &asked)?;
                library::wave_in(reach.0, &path, reach.1, library::BY_WRITE)?;
                let held = format!("{IMPORTING}{path}");
                (path, held)
            };
            if !out.iter().any(|known| known.held == held) {
                let read = host.read_import(&asked, upload).map_err(|refusal| format!("Nothing written or imported: {refusal}"))?;
                out.push(Sound { asked, held: held.clone(), upload, read });
            }
            fields.retain(|(key, _)| key != "path" && key != "upload" && key != "name" && key != WHOLE);
            fields.insert(0, (String::from("name"), Json::String(held)));
            fields.push((String::from(WHOLE), Json::Bool(true)));
            Ok(true)
        }
        Json::Object(fields) => {
            let mut marked = false;
            for (key, value) in fields.iter_mut() {
                marked |= pending(host, reach, value, key == "wave", preview, out)?;
            }
            Ok(marked)
        }
        Json::Array(items) => {
            let mut marked = false;
            for item in items {
                marked |= pending(host, reach, item, false, preview, out)?;
            }
            Ok(marked)
        }
        _ => Ok(false),
    }
}

fn imported(host: &mut dyn Host, next: &mut Json, mut stopped: Option<&mut Json>, sounds: Vec<Sound>, wholes: &mut [Whole]) -> Vec<String> {
    let mut lines = Vec::new();
    for Sound { asked, held, upload, read } in sounds {
        let file = read.file.clone();
        let found = host.keep_import(&asked, upload, read);
        let seconds = found.get("seconds").and_then(Json::as_f64).unwrap_or(0.0);
        let from = if upload { format!("upload {asked} of {file}") } else { file };
        let name = found.get("name").cloned().unwrap_or(Json::Null);
        lines.push(format!("{from} as wave {}, {seconds:.3} s", name.as_str().unwrap_or("")));
        for whole in wholes.iter_mut().filter(|whole| whole.name == held) {
            whole.name = String::from(name.as_str().unwrap_or(""));
        }
        for document in std::iter::once(&mut *next).chain(stopped.as_deref_mut()) {
            pooled(document, &held, &name, false);
        }
    }
    lines
}

struct Whole {
    at: Vec<String>,
    name: String,
    seconds: f64,
    length: f64,
    warped: Option<f64>,
    cut: Option<i32>,
}

fn spanned_whole(host: &dyn Host, next: &mut Json, sounds: &[Sound], firm: Option<i32>, out: &mut Vec<Whole>) {
    let bpm = sdk::schema::number(Some(next), "bpm", DEFAULT_BPM).clamp(LEAST_BPM, MOST_BPM);
    let marked = |clip: &Json| clip.get(WAVE).filter(|wave| wave.get(WHOLE).is_some()).and_then(|wave| wave.get("name")).and_then(Json::as_str).map(String::from);
    let names: Vec<String> = next.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(|track| track.get(CLIPS).and_then(Json::as_array)).flatten().filter_map(marked).collect();
    let pool = host.waves(&names);
    let played = |name: &str| -> Option<Played> {
        if let Some(sound) = sounds.iter().find(|sound| sound.held == name) {
            let stem = std::path::Path::new(&sound.read.file).file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
            let seconds = sound.read.seconds;
            return Some(Played { seconds, tempo: warp::tempo_of(stem, seconds, bpm), bpm });
        }
        let seconds = pool.iter().find(|wave| wave.get("name").and_then(Json::as_str) == Some(name))?.get("seconds").and_then(Json::as_f64)?;
        Some(Played { seconds, tempo: warp::tempo_of(name, seconds, bpm), bpm })
    };
    let Some(Json::Array(tracks)) = next.get_mut("tracks") else {
        return;
    };
    for (track, json) in tracks.iter_mut().enumerate() {
        let Some(Json::Array(clips)) = json.get_mut(CLIPS) else {
            continue;
        };
        for (index, clip) in clips.iter_mut().enumerate() {
            let Some(name) = marked(clip) else {
                continue;
            };
            let Some(sound) = played(&name) else {
                continue;
            };
            if clip.get("lengthBeats").is_some() {
                continue;
            }
            if let Some((length, warped, cut)) = spanning(clip, &sound, firm) {
                let at = vec![String::from("tracks"), track.to_string(), String::from(CLIPS), index.to_string()];
                out.push(Whole { at, name, seconds: sound.seconds, length, warped, cut });
            }
        }
    }
}

fn whole_lines(wholes: &[Whole], clips: &Lists) -> Vec<String> {
    wholes
        .iter()
        .filter_map(|whole| {
            let at = path::joined(&clips.landed(&whole.at)?);
            let warp = whole.warped.map_or_else(String::new, |tempo| format!(", warp true, warpBpm {}", sdk::json::number(tempo)));
            let cut = whole.cut.map_or_else(String::new, |end| format!(", cut short at {}", arrange::song_end(end)));
            Some(format!("{at}: wave {}, {:.3} s, lengthBeats {}{warp}{cut}", whole.name, whole.seconds, sdk::json::number(whole.length)))
        })
        .collect()
}

fn unmarked(json: &mut Json) {
    path::walk_mut(json, &mut Vec::new(), &mut |value, _, _| {
        if let Json::Object(fields) = value {
            fields.retain(|(key, _)| key != WHOLE);
        }
        true
    });
}

#[derive(Clone, Copy)]
struct Played {
    seconds: f64,
    tempo: Option<f64>,
    bpm: f64,
}

fn spanning(clip: &mut Json, sound: &Played, firm: Option<i32>) -> Option<(f64, Option<f64>, Option<i32>)> {
    let mut warped = None;
    if let Some(tempo) = sound.tempo
        && let Some(Json::Object(wave)) = clip.get_mut("wave")
        && !wave.iter().any(|(key, _)| key == "warp" || key == "warpBpm")
    {
        wave.extend([(String::from("warp"), Json::Bool(true)), (String::from("warpBpm"), Json::Number(tempo))]);
        warped = Some(tempo);
    }
    let played = clip_from_json(clip)?;
    let file = played.file.as_ref()?;
    let heard = (sound.seconds - file.tail - file.entry()).max(0.0) / file.stretch(sound.bpm) * sound.bpm / 60.0;
    let whole = ticks(heard).max(1);
    let held = whole.min((firm.unwrap_or(LONGEST_TICKS) - played.start).max(1));
    let length = beats(held);
    let Json::Object(fields) = clip else {
        return None;
    };
    fields.push((String::from("lengthBeats"), Json::Number(length)));
    Some((length, warped, firm.filter(|_| held < whole)))
}

fn pooled(json: &mut Json, held: &str, name: &Json, wave: bool) {
    match json {
        Json::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                if wave && key == "name" && value.as_str() == Some(held) {
                    *value = name.clone();
                } else {
                    pooled(value, held, name, key == "wave");
                }
            }
        }
        Json::Array(items) => items.iter_mut().for_each(|item| pooled(item, held, name, false)),
        _ => {}
    }
}

fn played(host: &dyn Host, current: &Json, kept: &Json, changes: &[path::Change]) -> Vec<String> {
    let mut out = Vec::new();
    let home = harmony::home_of(kept);
    let project = Project::from_json(kept);
    let mut sent = None;
    for track in 0..kept.get("tracks").and_then(Json::as_array).map_or(0, <[Json]>::len) {
        let lane = [String::from("tracks"), track.to_string(), String::from("clips")];
        if !path::reached(changes, &lane) {
            continue;
        }
        let clips = |document: &Json| -> Vec<Clip> { path::locate(document, &lane).and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(clip_from_json).collect() };
        let (before, after) = (clips(current), clips(kept));
        let olds: Vec<(i32, Sounded)> = before.iter().flat_map(|clip| sounding(clip).into_iter().map(|note| (clip.start, note))).collect();
        let mut slots: HashMap<(i32, u8), Vec<usize>> = HashMap::new();
        for (slot, (_, old)) in olds.iter().enumerate() {
            slots.entry((old.0, old.2.pitch)).or_default().push(slot);
        }
        let mut was: Vec<Vec<Sounded>> = vec![Vec::new(); after.len()];
        for (clip, was) in after.iter().zip(&mut was) {
            for note in sounding(clip) {
                let alike = |slot: &usize| (olds[*slot].1.1, olds[*slot].1.2.velocity, olds[*slot].1.2.articulation) == (note.1, note.2.velocity, note.2.articulation);
                let found = slots.get_mut(&(note.0, note.2.pitch)).and_then(|slots| slots.iter().position(alike).map(|at| slots.swap_remove(at)));
                if found.is_some() {
                    was.push(note);
                }
            }
        }
        for slot in slots.into_values().flatten() {
            let (start, note) = olds[slot];
            let under = after.iter().position(|clip| (clip.start..clip.end()).contains(&note.0));
            let own = || after.iter().position(|clip| clip.start == start && !clip.notes.contains(&note.2));
            if let Some(index) = under.or_else(own) {
                was[index].push(note);
            }
        }
        let mut heard: Option<Option<Vec<SongNote>>> = None;
        for (index, (clip, was)) in after.iter().zip(&was).enumerate() {
            let at: Vec<String> = lane.iter().cloned().chain(std::iter::once(index.to_string())).collect();
            if !path::reached(changes, &at) || (was.is_empty() && !before.iter().any(|old| old.start == clip.start)) {
                continue;
            }
            let across = |notes: &[Sounded]| Clip { start: clip.start, length: clip.length, label: String::new(), notes: notes.iter().map(|&(start, length, note)| Note { start: beats(start - clip.start) as f32, length: beats(length) as f32, ..note }).collect(), file: None };
            let heard = heard.get_or_insert_with(|| project.as_ref().and_then(|project| harmony::arp_output(project, track, sent.get_or_insert_with(|| host.sent(project)))));
            if let Some(line) = notes::compared(&across(was), &across(&sounding(clip)), home, heard.as_deref()) {
                out.push(format!("{}: {line}", path::joined(&at)));
            }
        }
    }
    if out.len() > MOST_PLAYED {
        let more = out.len() - MOST_PLAYED;
        out.truncate(MOST_PLAYED);
        out.push(format!("and {}", counted(more, "more clip")));
    }
    out
}

fn sounding(clip: &Clip) -> Vec<Sounded> {
    let placed = |note: &Note| {
        let start = ticks(f64::from(note.start));
        let length = ticks(f64::from(note.length)).max(1).min(clip.length - start);
        (start < clip.length).then_some((clip.start + start, length, *note))
    };
    clip.notes.iter().filter_map(placed).collect()
}

fn silent(kept: &Json, changes: &[path::Change], clips: &Lists) -> Vec<String> {
    let pool: Vec<&str> = kept.get("waves").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(|wave| wave.get("name")).filter_map(Json::as_str).collect();
    let mut out = Vec::new();
    for (track, owner) in kept.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
        for (index, clip) in owner.get("clips").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
            let at = [String::from("tracks"), track.to_string(), String::from("clips"), index.to_string()];
            if !path::reached(changes, &at) {
                continue;
            }
            if let Some(name) = clip.get("wave").and_then(|wave| wave.get("name")).and_then(Json::as_str)
                && !pool.contains(&name)
            {
                out.push(format!("{}: wave {name} is missing; set wave.path or wave.upload, or import it", path::joined(&at)));
            }
            let length = clip.get("lengthBeats").and_then(Json::as_f64).unwrap_or(notes::CLIP_BEATS);
            let start = clip.get("startBeat").and_then(Json::as_f64).unwrap_or(0.0);
            let notes = clip.get("notes").and_then(Json::as_array).unwrap_or(&[]);
            let begins = |note: &Json| note.get("startBeat").and_then(Json::as_f64).unwrap_or(0.0);
            let late = notes.iter().filter(|note| begins(note) >= length).count();
            if late > 0 {
                let in_song_beats = start > 0.0 && notes.iter().all(|note| (0.0..length).contains(&(begins(note) - start)));
                let hint = if in_song_beats { format!("subtract clip startBeat {start} from note starts") } else { format!("lengthen the clip or move {}", if late == 1 { "it" } else { "them" }) };
                let starting = match (late, notes.len()) {
                    (_, 1) => String::from("its note starts"),
                    (1, all) => format!("1 of {all} notes starts"),
                    (late, all) => format!("{late} of {all} notes start"),
                };
                out.push(format!("{}: {starting} outside lengthBeats {length}; {hint}", path::joined(&at)));
            }
            let grown: Vec<String> = at.iter().cloned().chain(std::iter::once(String::from("lengthBeats"))).collect();
            let ends = notes.iter().map(|note| begins(note) + note.get("lengthBeats").and_then(Json::as_f64).unwrap_or(0.0)).fold(0.0, f64::max);
            if let Some(before) = clips.written(&grown).and_then(|was| path::before(changes, &was)).and_then(Json::as_f64)
                && before < length
                && !notes.is_empty()
                && ends <= before
            {
                out.push(format!("{}: lengthBeats {before} → {length}, notes end at {}; write notes to fill it", path::joined(&at), tidy(ends)));
            }
        }
    }
    out
}

fn unplayed(kept: &Json, changes: &[path::Change]) -> Vec<String> {
    let mut out = Vec::new();
    for (track, owner) in kept.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
        let at = [String::from("tracks"), track.to_string(), String::from(RACK)];
        if !path::reached(changes, &at) {
            continue;
        }
        let rack: Vec<Row> = owner.get(RACK).and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(Row::from_json).collect();
        let silent = (0..rack.len()).filter(|&row| plays_no_core(&rack, row));
        out.extend(silent.map(|row| format!("{}/{row}: a midi row with no Core below it in its bus plays none; move it above the Cores it should play", path::joined(&at))));
    }
    out
}

fn leaves(json: &Json, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    let children: Vec<(String, &Json)> = match json {
        Json::Null => return,
        Json::Object(fields) => fields.iter().map(|(key, value)| (key.clone(), value)).collect(),
        Json::Array(items) => items.iter().enumerate().map(|(index, item)| (index.to_string(), item)).collect(),
        _ => return out.push(at.clone()),
    };
    for (step, child) in children {
        at.push(step);
        leaves(child, at, out);
        at.pop();
    }
}

fn arped(steps: &[String], typed: &Json) -> Vec<(bool, Vec<String>)> {
    let mut found = Vec::new();
    path::arps(typed, &mut steps.to_vec(), &mut found);
    found.into_iter().map(|at| (chose(typed, steps, &at), at)).collect()
}

fn unheard_lines(kept: &Json, changes: &[path::Change], arps: &[(bool, Vec<String>)], written: &[Vec<String>], clips: &Lists) -> Vec<String> {
    let arped: Vec<(&Vec<String>, String)> = arps.iter().filter(|(_, at)| path::reached(changes, at)).filter_map(|(chose, at)| unheard(kept, at, *chose).map(|line| (at, line))).collect();
    let told: Vec<&Vec<String>> = arped.iter().map(|(at, _)| *at).collect();
    let mut out: Vec<String> = arped.iter().map(|(_, line)| line.clone()).collect();
    out.extend(silent(kept, changes, clips));
    out.extend(unplayed(kept, changes));
    out.extend(hidden(kept, written, &told));
    out
}

fn row_of(at: &[String]) -> Option<usize> {
    [3, 4].into_iter().find(|&end| end < at.len() && presets::host_of(&at[..end]).is_some())
}

fn hidden(kept: &Json, written: &[Vec<String>], told: &[&Vec<String>]) -> Vec<String> {
    let mut rows: Vec<(&[String], Option<Row>)> = Vec::new();
    let mut out = Vec::new();
    for at in written {
        let Some(end) = row_of(at) else {
            continue;
        };
        let (owner, key) = at.split_at(end);
        if told.iter().any(|arp| at.starts_with(arp)) {
            continue;
        }
        let Some(entry) = path::locate(kept, owner) else {
            continue;
        };
        let row = match rows.iter().find(|(known, _)| *known == owner) {
            Some((_, row)) => *row,
            None => {
                let row = Row::from_json(entry);
                rows.push((owner, row));
                row
            }
        };
        let Some(shows) = row.and_then(|row| shown_by(entry, row, key)) else {
            continue;
        };
        let owner = path::joined(owner);
        let shows: Vec<String> = shows.iter().map(|(key, value)| format!("{owner}/{} {}", slashed(key), value.as_str().map_or_else(|| value.write_at(0), String::from))).collect();
        let line = match shows.split_last() {
            None => format!("{}: the row's face hides it as the row stands", path::joined(at)),
            Some((last, [])) => format!("{}: the row's face hides it as the row stands; {last} shows it", path::joined(at)),
            Some((last, rest)) => format!("{}: the row's face hides it as the row stands; {} or {last} shows it", path::joined(at), rest.join(", ")),
        };
        if !out.contains(&line) {
            out.push(line);
        }
    }
    if out.len() > MOST_HIDDEN {
        let more = out.len() - MOST_HIDDEN;
        out.truncate(MOST_HIDDEN);
        out.push(format!("and {} their rows' faces hide", counted(more, "more key")));
    }
    out
}

fn shown_by(entry: &Json, row: Row, key: &[String]) -> Option<Vec<(String, Json)>> {
    let dotted = aim::dotted(key);
    let past = match key {
        [bands, band, ..] if bands == BANDS => band.parse::<usize>().ok().filter(|band| row.band_count().is_some_and(|count| count <= *band)),
        _ => None,
    };
    let Some(band) = past else {
        return row.unheard(&dotted);
    };
    let count = Json::Number((band + 1) as f64);
    let mut raised = entry.clone();
    path::place(&mut raised, &[String::from("bandCount")], count.clone()).ok()?;
    let raised = Row::from_json(&raised).filter(|raised| raised.band_count().is_some_and(|count| count > band))?;
    Some(if raised.unheard(&dotted).is_none() { vec![(String::from("bandCount"), count)] } else { Vec::new() })
}

pub(super) fn hidden_keys(document: &Json, steps: &[String]) -> Vec<String> {
    let mut keys = Vec::new();
    let owners = document.get("tracks").and_then(Json::as_array).map_or(0, <[Json]>::len);
    let owners = (0..owners).map(|track| vec![String::from("tracks"), track.to_string()]).chain((0..SEND_COUNT).map(|send| vec![String::from("returns"), send.to_string()])).chain(std::iter::once(vec![String::from("master")]));
    for owner in owners {
        let rack = [&owner[..], &[String::from(RACK)]].concat();
        for (index, entry) in path::locate(document, &rack).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
            let at = [&rack[..], &[index.to_string()]].concat();
            if !(at.starts_with(steps) || steps.starts_with(&at)) {
                continue;
            }
            let Some(row) = Row::from_json(entry) else {
                continue;
            };
            let mut found = Vec::new();
            leaves(entry, &mut at.clone(), &mut found);
            let hides = |leaf: &Vec<String>| leaf.starts_with(steps) && shown_by(entry, row, &leaf[at.len()..]).is_some();
            keys.extend(found.iter().filter(|leaf| hides(leaf)).map(|leaf| path::joined(leaf)));
        }
    }
    keys
}

fn slashed(dotted: &str) -> String {
    dotted.split(['.', '[']).filter(|step| !step.is_empty()).map(|step| step.trim_end_matches(']')).collect::<Vec<_>>().join("/")
}

fn overlapping(kept: &Json, changes: &[path::Change]) -> Vec<String> {
    let mut out = Vec::new();
    for (track, owner) in kept.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
        if !path::reached(changes, &[String::from("tracks"), track.to_string(), String::from("clips")]) {
            continue;
        }
        let mut spans: Vec<(f64, f64, usize)> = owner.get("clips").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate().map(|(index, clip)| {
            let start = clip.get("startBeat").and_then(Json::as_f64).unwrap_or(0.0);
            (start, start + clip.get("lengthBeats").and_then(Json::as_f64).unwrap_or(notes::CLIP_BEATS), index)
        }).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut reach: Option<(f64, usize)> = None;
        for (start, end, index) in spans {
            if let Some((until, first)) = reach.filter(|(until, _)| start < *until) {
                out.push(format!("tracks/{track}/clips/{first} and {index}: both play at beats {start}–{}", until.min(end)));
            }
            if reach.is_none_or(|(until, _)| end > until) {
                reach = Some((end, index));
            }
        }
    }
    out
}

pub(crate) fn listed(out: &mut String, title: &str, lines: &[String]) {
    if !lines.is_empty() {
        out.push('\n');
        out.push_str(title);
        for line in lines {
            out.push_str("\n  ");
            out.push_str(line);
        }
    }
}

fn chose(typed: &Json, steps: &[String], at: &[String]) -> bool {
    if steps.len() > at.len() {
        return steps[at.len()] == "on";
    }
    path::locate(typed, &at[steps.len()..]).is_none_or(|arp| arp.get("on").is_some())
}

fn unheard(document: &Json, at: &[String], chose: bool) -> Option<String> {
    let arp = Arp::from_json(path::locate(document, at));
    let at = path::joined(at);
    if !arp.on {
        return (!chose).then(|| format!("{at} is off; set on true"));
    }
    let keys = arp.unheard();
    (!keys.is_empty()).then(|| format!("{at}: stepMode {} ignores its {}; stepMode {} plays them", arp.stepped, keys.join(", "), !arp.stepped))
}

fn asked(args: &Json) -> Result<Vec<(&Json, &'static str)>, String> {
    let Some(edits) = args.get("edits").filter(|edits| !matches!(edits, Json::Null)) else {
        return Ok(vec![(args, "value is needed, or scale, transpose, fit, insert, remove, copy, cut, join, duplicate, move, match, flatten, quantize, double, halve, reverse, chords or edits")]);
    };
    let edits = edits.as_array().filter(|edits| !edits.is_empty()).ok_or("edits is a list of objects, each a write of its own")?;
    Ok(edits.iter().map(|each| (each, "each edit needs value, scale, transpose, fit, insert, remove, copy, cut, join, duplicate, move, match, flatten, quantize, double, halve, reverse or chords")).collect())
}

fn edit(host: &dyn Host, args: &Json, steps: Vec<String>, document: &Json, missing: &str, bounces: &mut tools::Bounces, fetch: &dyn Fn(&str) -> Option<Rc<Json>>, open: Option<&notes::Open>) -> Result<Vec<Edit>, String> {
    let meant = |key: &&str| args.get(key).is_some_and(|given| *key == VALUE || !matches!(given, Json::Null | Json::Bool(false)));
    let mut named: Vec<&str> = OPERATIONS.into_iter().filter(meant).collect();
    if named.len() > 1 && args.get(VALUE) == Some(&Json::Null) {
        named.retain(|key| *key != VALUE);
    }
    let operation = match named.as_slice() {
        [] => return Err(String::from(missing)),
        [one] => *one,
        many => return Err(format!("One operation per edit, and this one carries {}; split them across edits", many.join(" and "))),
    };
    if operation == "insert"
        && let Some(given @ Json::Object(_)) = args.get("insert")
    {
        if !(steps.iter().rev().nth(1).is_some_and(|step| step == "rack") || bands::band_path(&steps).is_some()) {
            return arrange::tracked(given, document, &steps);
        }
        let mut kept = Vec::new();
        let (row, chain) = arrange::fresh(host, given, &steps, &mut kept);
        return arrange::racked(&row, given, chain, kept, document, &steps, fetch);
    }
    if operation == "move" {
        return arrange::relocated(args.get("move").unwrap_or(&Json::Null), document, &steps);
    }
    if operation == "duplicate" {
        return arrange::duplicated(document, &steps);
    }
    if operation == "cut" {
        return arrange::reclipped(document, |document| arrange::cut(args.get("cut"), document, &steps));
    }
    if operation == "match" {
        return arrange::matched(host, document, &steps);
    }
    if operation == "flatten" {
        return arrange::reclipped(document, |document| arrange::flattened(host, document, &steps));
    }
    if operation == "join"
        && let Some(Json::Array(clips)) = args.get("join")
    {
        return arrange::reclipped(document, |document| arrange::stacked_clips(clips, document, &steps, host, bounces));
    }
    if operation == "copy"
        && let Some(given @ (Json::String(_) | Json::Array(_))) = args.get("copy")
    {
        return arrange::rows_copied(given, document, &steps);
    }
    if let Some(verb) = arrange::verb(operation) {
        return arrange::reclipped(document, |document| arrange::arranged(verb, args, document, &steps, host, bounces));
    }
    let given = args.get(operation).unwrap_or(&Json::Null);
    let at = if steps.is_empty() { String::from("the document") } else { path::joined(&steps) };
    let found = |what: &str| path::locate(document, &steps).ok_or_else(|| format!("{what}; nothing is at {at}"));
    let filter = notes::filter(args, open, document, &at)?;
    if let "quantize" | "double" | "halve" | "reverse" | "chords" = operation {
        return arrange::rolled(operation, given, document, &steps, &filter);
    }
    let (mut kept, mut said) = (Vec::new(), None);
    let on = || if steps.is_empty() { at.clone() } else { arrange::spoken(document, &steps) };
    let (sent, did) = match operation {
        "transpose" => notes::transposed(found("transpose needs a clip or track")?, given, &on(), &filter).map(|(sent, did)| (sent, Some(Did::plain(did))))?,
        "scale" => notes::scaled(found("scale needs a curve, clip or track")?, given, &on(), &filter).map(|(sent, did)| (sent, Some(Did::plain(did))))?,
        "fit" => notes::fitted(found("fit needs a clip or track")?, given, &on(), &filter).map(|(sent, did)| (sent, Some(Did::plain(did))))?,
        _ if filter.any() => return Err(String::from("fromBeat, untilBeat, above, below and picked choose notes for transpose, scale, fit or quantize; value takes none")),
        _ => match arrange::regrouped(given, document, &steps)? {
            Some(edits) => return Ok(edits),
            None if arrange::added(document, &steps) => match arrange::fresh(host, given, &steps, &mut kept) {
                (row, chain) if chain.is_empty() => {
                    said = Some(given.clone());
                    (row, None)
                }
                (row, chain) => return arrange::racked(&row, given, chain, kept, document, &steps, fetch),
            },
            None => (given.clone(), None),
        },
    };
    Ok(vec![Edit { steps, sent, did, arranged: false, reread: false, said, shifts: Vec::new(), kept, banded: Vec::new() }])
}

pub(super) fn reverted(host: &mut dyn Host, revision: u64) -> Result<String, String> {
    let current = host.document();
    let next = host.revisions().reverted(revision, &current)?;
    host.adopt(&next)?;
    let kept = host.document();
    let changes = path::changes(&current, &kept);
    let mut undone = match host.revisions().record(&kept, changes) {
        Some(id) => format!("Undid revision {revision} as revision {id}"),
        None => format!("Revision {revision}: no remaining changes"),
    };
    listed(&mut undone, KEPT, &ends_told(&next, &kept).0);
    Ok(undone)
}

fn summary(document: &Json) -> String {
    let tracks = document.get("tracks").and_then(Json::as_array).unwrap_or(&[]);
    let clips: Vec<&Json> = tracks.iter().filter_map(|track| track.get("clips")).filter_map(Json::as_array).flatten().collect();
    let end = document.get("endBeat").and_then(Json::as_f64).unwrap_or(0.0);
    let bpm = document.get("bpm").and_then(Json::as_f64).unwrap_or(0.0);
    let key = format!("{} {}", document.get("root").and_then(Json::as_str).unwrap_or("C"), document.get("scale").and_then(Json::as_str).unwrap_or("major"));
    format!("{}, {}, {}, {bpm} bpm, {key}", counted(tracks.len(), "track"), counted(clips.len(), "clip"), counted((end / 4.0).ceil() as usize, "bar"))
}
