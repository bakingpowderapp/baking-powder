use super::write::{Did, Edit, Placed, Shift, Shifted};
use super::notes::Filter;
use super::{bands, path, presets, tools};
use crate::arp::MidiRow;
use crate::flatten::{self, Flattened};
use crate::roll;
use sdk::json::{Json, tidy};
use crate::project::codec::clip_from_json;
use crate::project::{Automation, CHAINS, Clip, Cores, Host, LONGEST_TICKS, Note, Preset, Project, RACK_ROWS, Row, SEND_COUNT, TICKS_PER_BAR, TRACKS, Track, band_rows, beats, chained, group, settled_index, settling, taken, ticks, wanted};
use std::rc::Rc;

const MOST_COPIES: i32 = 1024;
const MOST_LAID: usize = 4096;
const MOST_BARS: usize = 6;
const MOST_MATCHED: usize = 12;
const STACKS: &str = "join takes beats, or a list of clip paths like tracks/0/clips/2";
const CLIP_TAG: char = '\u{1}';
const LOCKED: &str = "automation left where it was, as automationLock is on";
const COPY_ROWS: &str = "copy at a rack, as tracks/1/rack, takes a row of another rack as a string, as tracks/0/rack/2, or a list of rows of one rack, as [\"tracks/0/rack/2\", \"tracks/0/rack/4\"]";

#[derive(Clone, Copy)]
pub(super) enum Verb {
    Insert,
    Remove,
    Copy,
    Join,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Verb::Insert => "insert",
            Verb::Remove => "remove",
            Verb::Copy => "copy",
            Verb::Join => "join",
        }
    }
}

#[derive(Clone, Copy)]
enum Scope {
    Whole,
    Track(usize),
}

impl Scope {
    fn holds(self, track: usize) -> bool {
        match self {
            Scope::Whole => true,
            Scope::Track(at) => at == track,
        }
    }

    fn whole(self) -> bool {
        matches!(self, Scope::Whole)
    }
}

#[derive(Clone, Copy)]
struct Marks {
    playhead: i32,
    looped: Option<(i32, i32)>,
}

#[derive(Clone, Copy)]
struct Beat {
    said: f64,
    tick: i32,
}

pub(super) fn verb(operation: &str) -> Option<Verb> {
    match operation {
        "insert" => Some(Verb::Insert),
        "remove" => Some(Verb::Remove),
        "copy" => Some(Verb::Copy),
        "join" => Some(Verb::Join),
        _ => None,
    }
}

pub(super) fn arranged(verb: Verb, args: &Json, document: &Json, steps: &[String], host: &dyn tools::Host, bounces: &mut tools::Bounces) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let scope = scoped(verb.name(), steps, project.tracks.len())?;
    let length = length_arg(args, verb.name())?;
    let from = beat_arg(args, "fromBeat", &format!("fromBeat is needed: the beat {} starts at, from 0", verb.name()), "fromBeat is a beat from 0", &project)?;
    let before = marks_of(document);
    let (did, after) = match verb {
        Verb::Insert => inserted(&mut project, scope, from, length, before)?,
        Verb::Remove => removed(&mut project, scope, from, length, before),
        Verb::Copy => {
            let to = beat_arg(args, "toBeat", "toBeat is needed: the beat the first copy lands on", "toBeat is a beat from 0", &project)?;
            (copied(&mut project, scope, from, length, to, copies_arg(args)?)?, before)
        }
        Verb::Join => (consolidated(&mut project, scope, from, length, host, bounces)?, before),
    };
    edits(&project, document, scope, before, after, &across(document, scope, did))
}

fn across(document: &Json, scope: Scope, mut did: Did) -> Did {
    match scope {
        Scope::Whole => did.lead.push_str(" on every track"),
        Scope::Track(index) => did.on = Some(spoken(document, &[String::from("tracks"), index.to_string()])),
    }
    did
}

pub(super) fn spoken(document: &Json, steps: &[String]) -> String {
    let name = match steps {
        [tracks, _] if tracks == "tracks" => path::locate(document, steps).and_then(|track| track.get("name")).and_then(Json::as_str).map(str::trim).filter(|name| !name.is_empty()),
        _ => None,
    };
    name.map_or_else(|| path::joined(steps), |name| format!("{} {name}", path::joined(steps)))
}

pub(super) fn cut(given: Option<&Json>, document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let scope = scoped("cut", steps, project.tracks.len())?;
    let shape = "cut is a song beat above 0, or a list of them";
    let said: Vec<f64> = match given {
        Some(Json::Array(beats)) if !beats.is_empty() => beats.iter().map(|beat| beat.as_f64().ok_or(shape)).collect::<Result<_, _>>()?,
        Some(beat) => vec![beat.as_f64().ok_or(shape)?],
        None => return Err(String::from(shape)),
    };
    if said.len() > MOST_LAID {
        return Err(format!("cut takes {MOST_LAID} beats at most, and this list holds {}", said.len()));
    }
    let mut at = Vec::with_capacity(said.len());
    for beat in said {
        if !(beat.is_finite() && beat > 0.0) {
            return Err(String::from(shape));
        }
        at.push(inside("cut", beat, ticks(beat), &project)?);
    }
    let bpm = project.bpm;
    let (mut split, mut whole, mut taken) = (0, Vec::new(), Vec::new());
    for beat in &at {
        let (before, mut held) = (split, false);
        for track in tracks_in(&mut project, scope) {
            if track.cut(beat.tick, bpm) {
                split += 1;
            } else {
                held |= track.clips.iter().any(|clip| clip.start < beat.tick && beat.tick < clip.end());
            }
        }
        if held {
            taken.push(beat.said.to_string());
        } else if split == before {
            whole.push(beat.said.to_string());
        }
    }
    let landed = at.iter().map(|beat| beat.tick);
    let (first, last) = (landed.clone().min().unwrap_or(0), landed.max().unwrap_or(0));
    let wide = if let [one] = at.as_slice() { format!("beat {}", one.said) } else { format!("{} beats", at.len()) };
    let few = |beats: &[String]| format!("{}{}", beats[..beats.len().min(MOST_BARS)].join(", "), if beats.len() > MOST_BARS { format!(" and {} more", beats.len() - MOST_BARS) } else { String::new() });
    let mut spared = if whole.is_empty() { String::new() } else { format!("; no clip to split at {}", few(&whole)) };
    if !taken.is_empty() {
        spared.push_str(&format!("; at {} the clip spanning it stays whole, as another clip starts there and a track keeps one clip a start", few(&taken)));
    }
    let did = Did { lead: format!("Cut at {wide}"), on: None, rest: format!(", {}: {}{spared}", bars(&[(first, last + 1)]), tally(split, "clip", " split in two").unwrap_or_else(|| String::from("nothing split"))) };
    let marks = marks_of(document);
    edits(&project, document, scope, marks, marks, &across(document, scope, did))
}

fn scoped(verb: &str, steps: &[String], tracks: usize) -> Result<Scope, String> {
    let index = match steps {
        [] => return Ok(Scope::Whole),
        [list, index] if list == "tracks" => index.parse::<usize>().ok(),
        _ => None,
    };
    let Some(index) = index else {
        return Err(format!("{verb} takes tracks/N, or no path for the whole song; {} is neither", path::joined(steps)));
    };
    if index >= tracks {
        return Err(format!("{} is past the end: the project has {}, the last tracks/{}", path::joined(steps), counted(tracks, "track"), tracks.saturating_sub(1)));
    }
    Ok(Scope::Track(index))
}

fn length_arg(args: &Json, name: &str) -> Result<Beat, String> {
    let said = args.get(name).and_then(Json::as_f64).filter(|length| length.is_finite() && *length > 0.0).ok_or_else(|| format!("{name} is a number of beats above 0"))?;
    let tick = ticks(said);
    if tick < 1 {
        return Err(format!("{name} {said} rounds to no tick, 960 to a beat"));
    }
    within(name, said, tick)
}

fn beat_arg(args: &Json, key: &str, needed: &str, wrong: &str, project: &Project) -> Result<Beat, String> {
    let said = args.get(key).ok_or(needed)?.as_f64().filter(|beat| beat.is_finite() && *beat >= 0.0).ok_or(wrong)?;
    inside(key, said, ticks(said), project)
}

fn within(key: &str, said: f64, tick: i32) -> Result<Beat, String> {
    if tick > LONGEST_TICKS {
        return Err(format!("{key} {} is past beat {}, the song's limit", tidy(said), beats(LONGEST_TICKS)));
    }
    Ok(Beat { said: tidy(said), tick })
}

fn inside(key: &str, said: f64, tick: i32, project: &Project) -> Result<Beat, String> {
    if tick > project.limit() {
        return Err(format!("{key} {} is past {}", tidy(said), end_said(project.firm_end)));
    }
    Ok(Beat { said: tidy(said), tick })
}

pub(crate) fn song_end(tick: i32) -> String {
    format!("the song end, firmEndBeat {}", tidy(beats(tick)))
}

fn end_said(firm: Option<i32>) -> String {
    firm.map_or_else(|| format!("beat {}, the song's limit", beats(LONGEST_TICKS)), song_end)
}

pub(super) fn no_room(firm: Option<i32>) -> String {
    match firm {
        Some(end) => format!("{}: no room; write firmEndBeat later first, or 0 for no song end", song_end(end)),
        None => end_said(firm),
    }
}

fn copies_arg(args: &Json) -> Result<i32, String> {
    match args.get("copies") {
        None | Some(Json::Null) => Ok(1),
        Some(value) => {
            let copies = value.as_f64().filter(|copies| copies.fract() == 0.0 && *copies >= 1.0).ok_or("copies is a whole number from 1")?;
            if copies > f64::from(MOST_COPIES) {
                return Err(format!("copies is at most {MOST_COPIES}; copy the copies for more"));
            }
            Ok(copies as i32)
        }
    }
}

fn marks_of(document: &Json) -> Marks {
    let tick = |key: &str| document.get(key).and_then(Json::as_f64).map(|beat| ticks(beat).min(LONGEST_TICKS));
    let looped = match (tick("loopStartBeat"), tick("loopEndBeat")) {
        (Some(start), Some(end)) if start >= 0 && end > start => Some((start, end)),
        _ => None,
    };
    Marks { playhead: tick("playheadBeat").unwrap_or(0).max(0), looped }
}

fn tracks_in(project: &mut Project, scope: Scope) -> impl Iterator<Item = &mut Track> {
    project.tracks.iter_mut().enumerate().filter(move |(index, _)| scope.holds(*index)).map(|(_, track)| track)
}

fn clips_in(project: &Project, scope: Scope) -> impl Iterator<Item = &Clip> {
    project.tracks.iter().enumerate().filter(move |(index, _)| scope.holds(*index)).flat_map(|(_, track)| &track.clips)
}

fn lanes_in(project: &Project, scope: Scope) -> impl Iterator<Item = &Automation> {
    let tracks = project.tracks.iter().enumerate().filter(move |(index, _)| scope.holds(*index)).map(|(_, track)| &track.automation);
    tracks.chain(project.returns().filter(move |_| scope.whole()).map(|ret| &ret.automation))
}

fn each_lane(project: &mut Project, scope: Scope, mut work: impl FnMut(&mut Automation)) {
    for track in tracks_in(project, scope) {
        work(&mut track.automation);
    }
    if scope.whole() {
        for ret in project.returns_mut() {
            work(&mut ret.automation);
        }
    }
}

fn node_ticks(lane: &Automation) -> impl Iterator<Item = i32> {
    lane.curves.iter().flat_map(|curve| &curve.nodes).map(|node| node.tick)
}

fn inserted(project: &mut Project, scope: Scope, from: Beat, length: Beat, before: Marks) -> Result<(Did, Marks), String> {
    let (at, by) = (from.tick, length.tick);
    let moved = clips_in(project, scope).filter(|clip| clip.start >= at).count();
    let held = clips_in(project, scope).count();
    let nodes = lanes_in(project, scope).flat_map(node_ticks).filter(|tick| *tick >= at).count();
    let reach = clips_in(project, scope).map(Clip::end).filter(|end| *end > at).chain(lanes_in(project, scope).flat_map(node_ticks).filter(|tick| *tick >= at)).max();
    let limit = project.limit();
    if reach.is_some_and(|reach| i64::from(reach) + i64::from(by) > i64::from(limit)) {
        return Err(format!("insert {} at beat {} would run past {}", length.said, from.said, no_room(project.firm_end)));
    }
    match scope {
        Scope::Whole => project.insert_time(at, by),
        Scope::Track(index) => {
            let bpm = project.bpm;
            project.tracks[index].insert(at, by, bpm);
        }
    }
    let split = clips_in(project, scope).count() - held;
    let later = |mark: i32| if mark >= at { (mark + by).min(limit) } else { mark };
    let marks = if scope.whole() { Marks { playhead: later(before.playhead), looped: before.looped.map(|(start, end)| (later(start), later(end))).filter(|(start, end)| end > start) } } else { before };
    let said = listed([tally(moved, "clip", " moved"), (split > 0).then(|| format!("{split} split")), tally(nodes, "node", " moved")].into_iter().chain(marked(before, marks)), "nothing lay past it");
    Ok((Did { lead: format!("Inserted {} at beat {}", beats_said(length.said), from.said), on: None, rest: format!(", {}: {said}", bars(&[(at, at + by)])) }, marks))
}

fn removed(project: &mut Project, scope: Scope, from: Beat, length: Beat, before: Marks) -> (Did, Marks) {
    let (start, by) = (from.tick, length.tick);
    let end = start + by;
    let bpm = project.bpm;
    let (mut cut, mut split, mut trimmed, mut moved, mut nodes_cut, mut nodes_moved) = (0, 0, 0, 0, 0, 0);
    for track in tracks_in(project, scope) {
        let spans = |clip: &&Clip| clip.start < start && end < clip.end();
        cut += track.clips.iter().filter(|clip| start <= clip.start && clip.end() <= end).count();
        split += track.clips.iter().filter(spans).count();
        trimmed += track.clips.iter().filter(|clip| !spans(clip) && ((clip.start < start && start < clip.end()) || (clip.start < end && end < clip.end()))).count();
        track.take_between(start, end, bpm);
        for clip in track.clips.iter_mut().filter(|clip| clip.start >= end) {
            clip.start -= by;
            moved += 1;
        }
    }
    each_lane(project, scope, |lane| {
        nodes_cut += node_ticks(lane).filter(|tick| (start..end).contains(tick)).count();
        nodes_moved += node_ticks(lane).filter(|tick| *tick >= end).count();
        lane.close(start, end);
    });
    let earlier = |mark: i32| if mark >= end { mark - by } else { mark.min(start) };
    let marks = if scope.whole() { Marks { playhead: earlier(before.playhead), looped: before.looped.map(|(from, until)| (earlier(from), earlier(until))).filter(|(from, until)| until > from) } } else { before };
    let said = listed([tally(cut, "clip", " cut"), (trimmed > 0).then(|| format!("{trimmed} trimmed")), tally(split, "clip", " across them split in two"), tally(moved, "clip", " moved"), tally(nodes_cut, "node", " cut"), tally(nodes_moved, "node", " moved")].into_iter().chain(marked(before, marks)), "nothing lay there or after it");
    (Did { lead: format!("Removed beats {} to {}", from.said, tidy(from.said + length.said)), on: None, rest: format!(", {}: {said}", bars(&[(start, end)])) }, marks)
}

fn copied(project: &mut Project, scope: Scope, from: Beat, length: Beat, to: Beat, copies: i32) -> Result<Did, String> {
    let (start, by) = (from.tick, length.tick);
    let end = start + by;
    if i64::from(to.tick) + i64::from(copies) * i64::from(by) > i64::from(project.limit()) {
        return Err(format!("copy {} to beat {} with {} would run past {}", length.said, to.said, copies_said(copies), no_room(project.firm_end)));
    }
    let (bpm, carry) = (project.bpm, !project.lock);
    let parts_of: Vec<(usize, Vec<Clip>)> = project.tracks.iter().enumerate().filter(|(index, _)| scope.holds(*index)).map(|(index, track)| (index, track.clone().take_between(start, end, bpm))).collect();
    let laying = parts_of.iter().map(|(_, parts)| parts.len()).sum::<usize>() * copies as usize;
    if laying > MOST_LAID {
        return Err(format!("copy would lay {laying} clips, over {MOST_LAID}; copy less, then copy the copies"));
    }
    let shifts: Vec<i32> = (0..copies).map(|copy| to.tick - start + copy * by).collect();
    let (mut laid, mut replaced, mut carried, mut cleared) = (0, 0, 0, 0);
    for (index, parts) in parts_of {
        let track = &mut project.tracks[index];
        let landed = |clip: &Clip| shifts.iter().any(|shift| clip.start < end + shift && start + shift < clip.end());
        replaced += track.clips.iter().filter(|clip| landed(clip)).count();
        for &shift in &shifts {
            track.take_between(start + shift, end + shift, bpm);
            for part in &parts {
                track.place(Clip { start: part.start + shift, ..part.clone() }, bpm);
                laid += 1;
            }
        }
    }
    let locked = !carry && lanes_in(project, scope).any(|lane| !lane.curves.is_empty());
    if carry {
        each_lane(project, scope, |lane| {
            let (curves, edges) = lane.between(start, end);
            let nodes: usize = curves.iter().map(|curve| curve.nodes.len()).sum();
            cleared += node_ticks(lane).filter(|tick| (to.tick..to.tick + copies * by).contains(tick)).count();
            for copy in 0..copies {
                lane.replace(to.tick + copy * by, to.tick + (copy + 1) * by, &edges, &curves);
                carried += nodes;
            }
        });
    }
    let spans: Vec<(i32, i32)> = std::iter::once((start, end)).chain(shifts.iter().map(|shift| (start + shift, end + shift))).collect();
    let clips = match (tally(laid, "clip", " laid"), replaced) {
        (None, 0) => String::from("no clips there"),
        (None, replaced) => format!("no clips to lay, {} there cleared", counted(replaced, "clip")),
        (Some(said), 0) => said,
        (Some(said), replaced) => format!("{said} over {replaced}"),
    };
    let nodes = match (carried, cleared) {
        (0, 0) => None,
        (0, cleared) => Some(format!("{} there cleared", counted(cleared, "node"))),
        (carried, 0) => Some(format!("{} carried", counted(carried, "node"))),
        (carried, cleared) => Some(format!("{} carried, {cleared} there cleared", counted(carried, "node"))),
    };
    let automation = if locked { Some(String::from(LOCKED)) } else { nodes.map(|nodes| format!("automation repeats with each copy: {nodes}")) };
    let total = format!("1 original + {} = {} total, {}", copies_said(copies), copies + 1, bars(&spans));
    Ok(Did { lead: format!("Copied beats {} to {} to beat {}", from.said, tidy(from.said + length.said), to.said), on: None, rest: format!(": {total}; {clips}{}", automation.map(|said| format!("; {said}")).unwrap_or_default()) })
}

fn consolidated(project: &mut Project, scope: Scope, from: Beat, length: Beat, host: &dyn tools::Host, bounces: &mut tools::Bounces) -> Result<Did, String> {
    let (start, end) = (from.tick, from.tick + length.tick);
    if end > project.limit() {
        return Err(format!("join {} at beat {} would run past {}", length.said, from.said, no_room(project.firm_end)));
    }
    let bpm = project.bpm;
    let (mut tracks, mut clips, mut cut, mut empty, mut notes, mut silent, mut bounced) = (0, 0, 0, 0, 0, 0, Vec::new());
    for (index, track) in project.tracks.iter_mut().enumerate().filter(|(index, _)| scope.holds(*index)) {
        let past = track.clips.iter().any(|clip| (clip.start < start && start < clip.end()) || (clip.start < end && end < clip.end()));
        let parts = track
            .join(start, end, bpm, |parts, span| {
                let file = host.bounce_join(parts, span, bpm, bounces)?;
                bounced.push(if bounces.render { format!("tracks/{index}'s audio bounced into the new wave {}", file.name) } else { format!("tracks/{index}'s audio would bounce into the new wave {}, which a preview does not render", file.name) });
                Ok(file)
            })
            .map_err(|why: String| format!("tracks/{index}: {why}"))?;
        if parts.is_empty() {
            empty += 1;
            continue;
        }
        if past && matches!(parts.as_slice(), [part] if part.start == start && part.end() == end) {
            cut += 1;
        } else {
            clips += parts.len();
        }
        silent += silent_in(&parts);
        (tracks, notes) = (tracks + 1, notes + merged_at(track, start).1);
    }
    let held = if scope.whole() { " laid where a track held nothing" } else { " laid where the track held nothing" };
    let said: Vec<String> = [tally(tracks, "track", " joined").filter(|_| scope.whole()), tally(clips, "clip", " merged"), tally(cut, "clip", " running past them split at their edges"), tally(notes, "note", " kept"), tally(silent, "silent note", " lying beyond a clip's end dropped rather than sounded"), tally(empty, "empty clip", held)].into_iter().chain(bounced.into_iter().map(Some)).flatten().collect();
    Ok(Did { lead: format!("Joined beats {} to {}", from.said, tidy(from.said + length.said)), on: None, rest: format!(", {}: {}", bars(&[(start, end)]), said.join(", ")) })
}

pub(super) fn stacked_clips(list: &[Json], document: &Json, steps: &[String], host: &dyn tools::Host, bounces: &mut tools::Bounces) -> Result<Vec<Edit>, String> {
    if !steps.is_empty() {
        return Err(format!("join with a list of clips takes no path; {} was given", path::joined(steps)));
    }
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let mut picked: Vec<(usize, usize, Clip)> = Vec::new();
    for item in list {
        let at = item.as_str().map(str::trim).ok_or(STACKS)?;
        let found = match path::steps(at).as_slice() {
            [tracks, track, clips, index] if tracks == "tracks" && clips == "clips" => track.parse::<usize>().ok().zip(index.parse::<usize>().ok()),
            _ => None,
        };
        let (track, index) = found.ok_or_else(|| format!("{at} is not a clip path like tracks/0/clips/2"))?;
        let owner = project.tracks.get(track).ok_or_else(|| format!("No track at tracks/{track}: the project has {}", counted(project.tracks.len(), "track")))?;
        let clip = sorted_slot(document, track, index).and_then(|slot| owner.clips.get(slot)).ok_or_else(|| no_clip(document, track, &index.to_string(), owner.clips.len()))?;
        if !picked.iter().any(|(known, written, _)| (*known, *written) == (track, index)) {
            picked.push((track, index, clip.clone()));
        }
    }
    if picked.is_empty() {
        return Err(String::from(STACKS));
    }
    picked.sort_by_key(|(track, _, clip)| (*track, clip.start));
    let bpm = project.bpm;
    let named = |track: usize, index: usize| format!("tracks/{track}/clips/{index}");
    let mut tracks: Vec<usize> = picked.iter().map(|(track, ..)| *track).collect();
    tracks.dedup();
    let (mut lines, mut along, mut singles) = (Vec::new(), false, Vec::new());
    for track in tracks {
        let mine: Vec<&(usize, usize, Clip)> = picked.iter().filter(|(owner, ..)| *owner == track).collect();
        if let [(_, index, clip)] = mine.as_slice() {
            let at = named(track, *index);
            if clip.file.is_none() {
                if project.tracks[track].audio {
                    lines.push(format!("{at} holds no wave, so it stays as it was"));
                } else {
                    singles.push((track, *index, clip.clone()));
                }
                continue;
            }
            let mut cut = None;
            project.tracks[track]
                .consolidate(clip.start, |clip, _| {
                    let file = host.bounce_clip(clip, bpm, bounces)?;
                    cut = file.as_ref().map(|file| file.name.clone());
                    Ok(file)
                })
                .map_err(|why: String| format!("{at}: {why}"))?;
            lines.push(match cut {
                Some(name) => format!("{at} {}", bounced_into(&name, bounces.render)),
                None => format!("{at} already plays its whole wave, so it stays as it was"),
            });
            continue;
        }
        let starts: Vec<i32> = mine.iter().map(|(.., clip)| clip.start).collect();
        let start = mine[0].2.start;
        let end = mine.iter().map(|(.., clip)| clip.end()).max().unwrap_or(start);
        let owner = &mut project.tracks[track];
        let others: Vec<&Clip> = owner.clips.iter().filter(|other| !starts.contains(&other.start)).collect();
        let replaced = others.iter().filter(|other| other.start >= start && other.end() <= end).count();
        let trimmed = others.iter().filter(|other| other.start < end && other.end() > start).count().saturating_sub(replaced);
        let mut wave = None;
        let joined = owner
            .join_clips(&starts, bpm, |parts, span| {
                let file = host.bounce_join(parts, span, bpm, bounces)?;
                wave = Some(format!("its audio {}", bounced_into(&file.name, bounces.render)));
                Ok(file)
            })
            .map_err(|why: String| format!("tracks/{track}: {why}"))?;
        let Some(parts) = joined else {
            continue;
        };
        let wave = wave.or_else(|| parts.iter().any(|part| part.file.is_some()).then(|| String::from("its audio playing on from one wave, so nothing bounced")));
        let (landed, notes) = merged_at(owner, start);
        let from: Vec<String> = mine.iter().map(|(_, index, _)| named(track, *index)).collect();
        let said = listed([tally(notes, "note", " kept"), tally(silent_in(&parts), "silent note", " lying beyond a clip's end dropped rather than sounded"), tally(replaced, "other clip", " there replaced"), tally(trimmed, "other clip", " there trimmed"), wave], "no notes");
        lines.push(format!("{} joined into tracks/{track}/clips/{landed}, beats {} to {}: {said}", from.join(", "), tidy(beats(start)), tidy(beats(end))));
        along = true;
    }
    let left: Vec<String> = singles.iter().map(|(track, index, _)| named(*track, *index)).collect();
    let stays = |why: &str| format!("{} stayed as {}, {why}", left.join(", "), if left.len() == 1 { "it was" } else { "they were" });
    match (along, singles.len()) {
        (_, 0) => {}
        (true, _) => lines.push(stays("as ⌘J stacks clips only when no track holds two of them")),
        (false, _) => lines.push(stacked_singles(&mut project, &singles, &left).unwrap_or_else(|| stays("as a stack takes MIDI clips on two tracks or more"))),
    }
    let did = format!("Joined clips as ⌘J does: {}", lines.join("; "));
    let marks = marks_of(document);
    edits(&project, document, Scope::Whole, marks, marks, &Did::plain(did))
}

fn bounced_into(name: &str, render: bool) -> String {
    if render { format!("bounced into the new wave {name}") } else { format!("would bounce into the new wave {name}, which a preview does not render") }
}

fn stacked_singles(project: &mut Project, picked: &[(usize, usize, Clip)], from: &[String]) -> Option<String> {
    let lined: Vec<(usize, Clip)> = picked.iter().map(|(track, _, clip)| (*track, clip.clone())).collect();
    let ((start, end), parts) = project.stack(&lined)?;
    let top = lined[0].0;
    let beside = parts.len().saturating_sub(lined.len());
    let sounding: usize = parts.iter().map(|clip| clip.notes.iter().filter(|note| note.start < clip.beats()).count()).sum();
    let (landed, kept) = merged_at(&project.tracks[top], start);
    let said = listed([tally(kept, "note", " kept"), tally(sounding.saturating_sub(kept), "double", " dropped"), tally(beside, "other clip", &format!(" of tracks/{top} there taken in"))], "no notes");
    Some(format!("{} stacked into tracks/{top}/clips/{landed}, beats {} to {}, {}: {said}; the lower clips stay", from.join(", "), tidy(beats(start)), tidy(beats(end)), bars(&[(start, end)])))
}

fn merged_at(track: &Track, start: i32) -> (usize, usize) {
    let landed = track.clips.iter().position(|clip| clip.start == start).unwrap_or_default();
    (landed, track.clips.get(landed).map_or(0, |clip| clip.notes.len()))
}

fn silent_in(parts: &[Clip]) -> usize {
    parts.iter().map(|part| part.notes.iter().filter(|note| note.start >= part.beats()).count()).sum()
}

pub(super) fn regrouped(given: &Json, document: &Json, steps: &[String]) -> Result<Option<Vec<Edit>>, String> {
    match (steps, given) {
        ([tracks, index], Json::Null) if tracks == "tracks" => dropped(document, index).map(Some),
        ([tracks, index, key], Json::Bool(false) | Json::Null) if tracks == "tracks" && key == "inGroup" => Ok(left_group(document, index)),
        ([.., rack, _], Json::Null) if rack == "rack" => unracked(document, steps),
        (_, Json::Null) if bands::band_path(steps).is_some() => bands::unbanded(document, steps),
        _ => bands::reheaded(given, document, steps),
    }
}

pub(super) fn rack_of<'a>(project: &Project, steps: &'a [String]) -> Option<(Host, &'a [String])> {
    rack_at(steps.split_last()?.1).filter(|(host, _)| project.hosts_here(*host))
}

fn rack_at(steps: &[String]) -> Option<(Host, &[String])> {
    match steps {
        [tracks, track, rack] if tracks == "tracks" && rack == "rack" => Some((Host::Track(track.parse().ok()?), &steps[..2])),
        [returns, send, rack] if returns == "returns" && rack == "rack" => Some((Host::Send(send.parse().ok().filter(|send| *send < SEND_COUNT)?), &steps[..2])),
        [master, rack] if master == "master" && rack == "rack" => Some((Host::Master, &steps[..1])),
        _ => None,
    }
}

pub(super) fn owned(project: &Project, owner: &[String], did: String, said: Option<Json>) -> Result<Vec<Edit>, String> {
    let sent = path::locate(&project.to_json(), owner).cloned().ok_or("The project came back without the rack's owner")?;
    Ok(vec![Edit { steps: owner.to_vec(), sent, did: Some(Did::plain(did)), arranged: true, reread: true, said, shifts: Vec::new(), kept: Vec::new(), banded: Vec::new() }])
}

fn unracked(document: &Json, steps: &[String]) -> Result<Option<Vec<Edit>>, String> {
    let Some(mut project) = Project::from_json(document) else {
        return Ok(None);
    };
    let Some((host, owner)) = rack_of(&project, steps) else {
        return Ok(None);
    };
    let at = path::joined(steps);
    let list_steps = &steps[..steps.len() - 1];
    let entries = path::locate(document, list_steps).and_then(Json::as_array).unwrap_or(&[]);
    let Some(written) = steps.last().and_then(|row| row.parse::<usize>().ok()) else {
        return Ok(None);
    };
    if written >= entries.len() {
        return Err(format!("No row at {at}: the rack has {}", counted(entries.len(), "row")));
    }
    let Some(index) = presets::settled(&project, host, entries, written) else {
        return Ok(None);
    };
    let rack = project.rack(host).clone();
    if index == 0 && rack[index].is_midi() {
        return Err(format!("{at} is the midi row, which a MIDI track keeps at row 0"));
    }
    let core = rack[index].is_core();
    if core && project.cores(host) == Cores::Required && rack.iter().filter(|row| row.is_core()).count() <= 1 {
        return Err(format!("{at} is the track's only Core, and a MIDI track keeps one"));
    }
    let (list, lanes, numbered, named) = (path::joined(list_steps), project.automation(host).clone(), bands::Written::of(&project, host, entries), bands::Lanes::of(document, owner, &project, host));
    let what = match chained(&rack, index) {
        Some((head, band)) => format!("{} at {at} from {list}/{}/bands/{band}", bands::named(&rack, index), numbered.row(head)),
        None => format!("{} at {at}", bands::named(&rack, index)),
    };
    let mut map = project.remove_row(host, index);
    let rows = project.rack(host).len();
    project.tidy_rack(host);
    let tidied = (project.rack(host).len() < rows).then(|| map.iter().position(|to| *to == Some(rows - 1))).flatten();
    if let Some(last) = tidied {
        map[last] = None;
    }
    if let (true, Host::Track(track)) = (core, host) {
        project.tracks[track].forget_sound();
    }
    let bus = tidied.map(|last| format!("the bus row at {list}/{}, left last with no row below it to split off, removed with it", numbered.row(last)));
    let [gone, renumbered] = bands::lanes_moved(&lanes, &map);
    let said = listed([bands::moved_by(&map, &[], " below"), bus, gone, renumbered], "nothing else moved");
    let shifts = numbered.shifts(&map, project.rack(host).len());
    owned(&project, owner, format!("Removed {what}: {said}"), None).map(|edits| Some(named.handed(renumbering(edits, list_steps, shifts), &lanes, &[], &map)))
}

pub(super) fn relocated(given: &Json, document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    if let ([.., rack, _], Json::String(band)) = (steps, given)
        && rack == "rack"
    {
        let target = path::steps(band);
        if rack_at(&target).is_some() {
            return handed_row(document, steps, &target);
        }
        return moved_row(document, steps, To::Band(target));
    }
    let to = given.as_f64().filter(|to| *to >= 0.0 && to.fract() == 0.0).map(|to| to as usize).ok_or("move is the index to move to, a whole number from 0, or at a rack row a band of its rack, like tracks/0/rack/1/bands/0, or another rack, like tracks/1/rack")?;
    match steps {
        [tracks, index] if tracks == "tracks" => moved_track(document, index, to),
        [.., rack, _] if rack == "rack" => moved_row(document, steps, To::Row(to)),
        _ => Err(format!("move takes tracks/N or a rack row like tracks/N/rack/R; {} is neither", path::joined(steps))),
    }
}

enum To {
    Row(usize),
    Band(Vec<String>),
}

fn moved_track(document: &Json, index: &str, to: usize) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let count = project.tracks.len();
    let at = index.parse::<usize>().ok().filter(|at| *at < count).ok_or_else(|| format!("No track at tracks/{index}: the project has {}", counted(count, "track")))?;
    let moving: Vec<usize> = std::iter::once(at).chain(project.members_of(at)).collect();
    let others: Vec<usize> = (0..count).filter(|track| !moving.contains(track)).collect();
    if to > others.len() {
        return Err(format!("tracks/{at} can move to tracks/0 through tracks/{}; {to} is past that", others.len()));
    }
    let name = format!(" {}", project.tracks[at].name);
    let marks = marks_of(document);
    if to == at {
        return edits(&project, document, Scope::Whole, marks, marks, &Did::plain(format!("{} already sits at tracks/{at}: nothing moved", name.trim_start())));
    }
    let before = others.get(to).copied().unwrap_or(count);
    let group = project.tracks[at].group;
    let under = to.checked_sub(1).map(|above| &project.tracks[others[above]]).is_some_and(|above| above.group || above.inside);
    if group && under && project.tracks.get(before).is_some_and(|below| below.inside) {
        return Err(among(to, (to..=others.len()).find(|&below| others.get(below).is_none_or(|&track| !project.tracks[track].inside)).unwrap_or(others.len())));
    }
    let inside = under && !group;
    let mut order = others.clone();
    order.splice(to..to, moving.iter().copied());
    let renumbered = sources(&project).into_iter().filter(|source| order.get(*source) != Some(source)).count();
    let passed = order.iter().enumerate().filter(|&(new, &old)| new != old && !moving.contains(&old)).count();
    let left = project.group_of(at).and_then(|group| order.iter().position(|&old| old == group));
    let members: Vec<bool> = moving.iter().map(|&track| project.group_of(track).is_some_and(|group| moving.contains(&group))).collect();
    let above = moving.iter().filter(|&&track| track < before).count();
    let sunk = moving[..above].iter().enumerate().map(|(sunk, &track)| Shift::Move(track - sunk, before - 1));
    let shifts: Vec<Shift> = sunk.chain(moving[above..].iter().enumerate().map(|(risen, &track)| Shift::Move(track, before + risen))).collect();
    for shift in &shifts {
        if let Shift::Move(from, to) = *shift {
            project.move_track(from, to);
        }
    }
    for (offset, member) in members.into_iter().enumerate() {
        let track = &mut project.tracks[before - above + offset];
        if !track.group {
            track.inside = member || inside;
        }
    }
    let named = |group: usize| format!("the group {} at tracks/{group}", project.tracks[group].name);
    let grouping = match (left, project.group_of(to)) {
        (left, joined) if group || left == joined => None,
        (None, Some(joined)) => Some(format!("joined {}", named(joined))),
        (Some(left), None) => Some(format!("left {}", named(left))),
        (Some(left), Some(joined)) => Some(format!("left {} and joined {}", named(left), named(joined))),
        (None, None) => None,
    };
    let by = if moving.len() == 1 { String::from("one") } else { moving.len().to_string() };
    let shifted = tally(passed, "track", &format!(" between moved {} {by}", if to < at { "down" } else { "up" }));
    let said = listed([tally(moving.len() - 1, "member", " with it"), shifted, grouping, tally(renumbered, "track reference", " renumbered, sourceTrack and follows")], "nothing else changed");
    edits(&project, document, Scope::Whole, marks, marks, &Did::plain(format!("Moved{name} from tracks/{at} to tracks/{to}: {said}"))).map(|edits| shifting(edits, shifts))
}

fn among(to: usize, below: usize) -> String {
    format!("tracks/{to} lies among the members of another group, and a group lands outside other groups; tracks/{below} is just below them")
}

fn moved_row(document: &Json, steps: &[String], to: To) -> Result<Vec<Edit>, String> {
    let at = path::joined(steps);
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let (host, owner) = rack_of(&project, steps).ok_or_else(|| format!("{at} is not a rack row"))?;
    let list_steps = &steps[..steps.len() - 1];
    let list = path::joined(list_steps);
    let entries = path::locate(document, list_steps).and_then(Json::as_array).unwrap_or(&[]);
    let numbered = bands::Written::of(&project, host, entries);
    let from = steps.last().and_then(|row| row.parse::<usize>().ok()).and_then(|written| numbered.at(written)).ok_or_else(|| format!("No row at {at}: the rack has {}", counted(entries.len(), "row")))?;
    let (rack, lanes) = (project.rack(host).clone(), project.automation(host).clone());
    let midi = |row: usize| row == 0 && rack[0].is_midi();
    if midi(from) {
        return Err(format!("row 0 of {} is the midi row, which stays there", path::joined(owner)));
    }
    let moving: Vec<usize> = group(&rack, from).collect();
    let (what, was) = (bands::named(&rack, from), numbered.spot(&rack, &list, from));
    let kind = presets::kind_of(&rack[from]).unwrap_or_default();
    let unmoved = |project: &Project| {
        let shifts = numbered.shifts(&(0..rack.len()).map(Some).collect::<Vec<_>>(), rack.len());
        owned(project, owner, format!("{} already sits at {was}: nothing moved", capitalized(&what)), None).map(|edits| renumbering(edits, list_steps, shifts))
    };
    let map = match to {
        To::Band(band_steps) => {
            let target = path::joined(&band_steps);
            let Some((row_at, band)) = bands::band_path(&band_steps).filter(|(row_at, _)| row_at[..row_at.len() - 1] == *list_steps) else {
                return Err(format!("move takes a band of the same rack, like {list}/1/bands/0, or another rack, like tracks/1/rack; {target} is neither"));
            };
            let head = row_at.last().and_then(|row| row.parse::<usize>().ok()).and_then(|written| numbered.at(written)).ok_or_else(|| format!("No row at {}: the rack has {}", path::joined(row_at), counted(entries.len(), "row")))?;
            bands::banding(&rack, head, band, &path::joined(row_at))?;
            if !rack[from].chainable() {
                return Err(format!("{target} takes no {kind} row: {}", bands::IN_BANDS));
            }
            project.move_into_band(host, from, head, band, usize::MAX)
        }
        To::Row(to) => {
            let others: Vec<usize> = (0..numbered.len()).filter(|written| numbered.at(*written).is_none_or(|row| !moving.contains(&row))).collect();
            let most = others.len();
            if to > most {
                return Err(format!("{at} can move to row 0 through {most}; {to} is past that"));
            }
            let before = others[to..].iter().find_map(|written| numbered.at(*written)).unwrap_or(rack.len());
            if midi(before) {
                return Err(format!("row 0 of {} is the midi row, which stays there", path::joined(owner)));
            }
            match chained(&rack, before) {
                Some((head, band)) if !rack[from].chainable() => return Err(format!("{list}/{to} would sit inside {list}/{}/bands/{band}, and {}; move {what} to that parallel row's index or past the rows its bands run", numbered.row(head), bands::IN_BANDS)),
                Some((head, band)) => project.move_into_band(host, from, head, band, bands::into_band(&rack, head, band, before, Some(from))),
                None => project.move_before(host, from, before),
            }
        }
    };
    let after = project.rack(host).clone();
    let landed = map.get(from).copied().flatten().unwrap_or(from);
    if map.iter().enumerate().all(|(row, to)| *to == Some(row)) && after == rack {
        return unmoved(&project);
    }
    let chain = (moving.len() > 1).then(|| format!("its chain now {list}/{} to {list}/{}", landed + 1, landed + moving.len() - 1));
    let [_, renumbered] = bands::lanes_moved(&lanes, &map);
    let said = listed([chain, bands::moved_by(&map, &moving, " between"), renumbered], "nothing else moved");
    let shifts = numbered.shifts(&map, after.len());
    owned(&project, owner, format!("Moved {what} from {was} to {}: {said}", bands::spot(&after, &list, landed)), None).map(|edits| renumbering(edits, list_steps, shifts))
}

fn handed_row(document: &Json, steps: &[String], target_steps: &[String]) -> Result<Vec<Edit>, String> {
    let (at, target) = (path::joined(steps), path::joined(target_steps));
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let (host, owner) = rack_of(&project, steps).ok_or_else(|| format!("{at} is not a rack row"))?;
    let (to, to_owner) = rack_at(target_steps).ok_or_else(|| format!("{target} is not a rack"))?;
    if !project.hosts_here(to) {
        return Err(format!("No track at {}: the project has {}", path::joined(to_owner), counted(project.tracks.len(), "track")));
    }
    let list_steps = &steps[..steps.len() - 1];
    let list = path::joined(list_steps);
    let entries = path::locate(document, list_steps).and_then(Json::as_array).unwrap_or(&[]);
    let numbered = bands::Written::of(&project, host, entries);
    let from = steps.last().and_then(|row| row.parse::<usize>().ok()).and_then(|written| numbered.at(written)).ok_or_else(|| format!("No row at {at}: the rack has {}", counted(entries.len(), "row")))?;
    let (rack, lanes) = (project.rack(host).clone(), project.automation(host).clone());
    let moving: Vec<usize> = group(&rack, from).collect();
    let (what, was) = (bands::named(&rack, from), numbered.spot(&rack, &list, from));
    if to == host {
        let shifts = numbered.shifts(&(0..rack.len()).map(Some).collect::<Vec<_>>(), rack.len());
        return owned(&project, owner, format!("{} already sits in {target}: nothing moved; a whole number as move takes it to that row of its own rack", capitalized(&what)), None).map(|edits| renumbering(edits, list_steps, shifts));
    }
    if !rack[from].is_effect() {
        return Err(format!("{at} is a {} row, and only an effect row moves to another rack, as only effect rows copy there", presets::kind_of(&rack[from]).unwrap_or_default()));
    }
    let short = (taken(project.rack(to)) + taken(&rack[group(&rack, from)])).saturating_sub(RACK_ROWS);
    if short > 0 {
        return Err(format!("{target} has no room for {what}: it would be {}", crowding(short)));
    }
    let to_entries = path::locate(document, target_steps).and_then(Json::as_array).unwrap_or(&[]);
    let (to_numbered, to_lanes) = (bands::Written::of(&project, to, to_entries), project.automation(to).clone());
    let (named, to_named) = (bands::Lanes::of(document, owner, &project, host), bands::Lanes::of(document, to_owner, &project, to));
    let id = rack[from].id();
    let handed = project.hand_row(host, from, to).ok_or_else(|| format!("{target} takes no {} row", presets::kind_of(&rack[from]).unwrap_or_default()))?;
    let after = project.rack(to).clone();
    let start = handed.landed.start;
    let chain = (moving.len() > 1).then(|| format!("its chain with it, now {target}/{} to {target}/{}", start + 1, start + moving.len() - 1));
    let bus = (0..handed.left.len()).find(|row| handed.left[*row].is_none() && !moving.contains(row)).map(|bus| format!("the bus row at {list}/{}, left last with no row below it to split off, removed", numbered.row(bus)));
    let carried = lanes_said(handed.lanes.curves.len(), handed.lanes.lfos.len()).map(|lanes| if handed.carried { format!("{lanes} on it moved with it") } else { format!("{lanes} on it dropped, as automationLock is on") });
    let [_, renumbered] = bands::lanes_moved(&lanes, &handed.left);
    let unwired = tally(handed.unwired, "sourceTrack", &format!(" cleared, as {} would take its own signal or loop back", path::joined(to_owner)));
    let said = listed([chain, Some(format!("its id {} kept", id.as_str())), bands::moved_by(&handed.left, &moving, &format!(" of {list}")), bus, bands::moved_by(&handed.joined, &[], &format!(" of {target}")), carried, renumbered, unwired], "nothing else moved");
    let landing = if handed.landed.end < after.len() { "above its bus row" } else { "last in that rack" };
    let did = format!("Moved {what} from {was} to {target}/{start}, {landing}: {said}");
    let shifts = numbered.shifts(&handed.left, project.rack(host).len());
    let left = owned(&project, owner, did.clone(), None).map(|edits| named.handed(renumbering(edits, list_steps, shifts), &lanes, &[], &handed.left))?;
    let to_shifts = to_numbered.shifts(&handed.joined, after.len());
    let joined = owned(&project, to_owner, did, None).map(|edits| to_named.handed(renumbering(edits, target_steps, to_shifts), &to_lanes, &[], &handed.joined))?;
    Ok(left.into_iter().chain(joined).collect())
}

pub(super) fn rows_copied(given: &Json, document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    let target = path::joined(steps);
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let (to, to_owner) = rack_at(steps).ok_or_else(|| format!("copy with a row path takes a rack as path, as tracks/1/rack, returns/0/rack or master/rack, and {target} is none; a copy of beats takes a number"))?;
    if !project.hosts_here(to) {
        return Err(format!("No track at {}: the project has {}", path::joined(to_owner), counted(project.tracks.len(), "track")));
    }
    let named: Vec<Vec<String>> = match given {
        Json::String(row) => vec![path::steps(row)],
        Json::Array(rows) if !rows.is_empty() => rows.iter().map(|row| row.as_str().map(path::steps).ok_or(COPY_ROWS)).collect::<Result<_, _>>()?,
        _ => return Err(String::from(COPY_ROWS)),
    };
    let first = &named[0];
    let (from, _) = rack_of(&project, first).ok_or_else(|| format!("{COPY_ROWS}; {} is no rack row", path::joined(first)))?;
    let list_steps = &first[..first.len() - 1];
    let list = path::joined(list_steps);
    if let Some(other) = named.iter().find(|row| row.split_last().is_none_or(|(_, rack)| rack != list_steps)) {
        return Err(format!("copy takes rows of one rack, as rows are picked in one rack in the app; {} is no row of {list}", path::joined(other)));
    }
    let entries = path::locate(document, list_steps).and_then(Json::as_array).unwrap_or(&[]);
    let numbered = bands::Written::of(&project, from, entries);
    let rows = named.iter().map(|row| row.last().and_then(|at| at.parse::<usize>().ok()).and_then(|written| numbered.at(written)).ok_or_else(|| format!("No row at {}: the rack has {}", path::joined(row), counted(entries.len(), "row")))).collect::<Result<Vec<usize>, String>>()?;
    if from == to {
        return Err(format!("{target} is the rack those rows sit in, and copy takes rows to another rack, as dragging a row's grip onto its own track shows no mark; insert a row read there to add one beside it"));
    }
    let rack = project.rack(from).clone();
    let mut effects = project.effect_rows(from, &rows);
    effects.sort_unstable();
    effects.dedup();
    let mut left: Vec<usize> = rows.iter().copied().filter(|row| !effects.contains(row)).collect();
    left.sort_unstable();
    left.dedup();
    let spoken = |rows: &[usize]| bands::and_joined(&rows.iter().map(|&row| format!("the {} row at {}", presets::kind_of(&rack[row]).unwrap_or_default(), numbered.spot(&rack, &list, row))).collect::<Vec<String>>());
    if effects.is_empty() {
        return Err(format!("{} {}, and only effect rows copy to another rack, as dragging a row's grip onto a track does in the app", spoken(&left), if left.len() == 1 { "is no effect row" } else { "are no effect rows" }));
    }
    let tops: Vec<usize> = effects.iter().copied().filter(|&row| !effects.iter().any(|&head| head != row && group(&rack, head).contains(&row))).collect();
    let what = bands::and_joined(&tops.iter().map(|&row| format!("{} at {}", bands::named(&rack, row), numbered.spot(&rack, &list, row))).collect::<Vec<String>>());
    let need: usize = project.copied_rows(from, &effects).iter().map(|copied| copied.row.times()).sum();
    let short = (taken(project.rack(to)) + need).saturating_sub(RACK_ROWS);
    if short > 0 {
        return Err(format!("{target} has no room for {what}: it would be {}", crowding(short)));
    }
    let to_entries = path::locate(document, steps).and_then(Json::as_array).unwrap_or(&[]);
    let (to_numbered, to_lanes, to_named) = (bands::Written::of(&project, to, to_entries), project.automation(to).clone(), bands::Lanes::of(document, to_owner, &project, to));
    let copied = project.copy_rows(from, &rows, to).ok_or_else(|| format!("{target} takes none of {what}"))?;
    let after = project.rack(to).clone();
    let (start, end) = (copied.landed.start, copied.landed.end);
    let spot = if end - start == 1 { format!("{target}/{start}") } else { format!("{target}/{start} to {target}/{}", end - 1) };
    let landing = if end < after.len() { "above its bus row" } else { "last in that rack" };
    let them = if copied.rows.len() == 1 { "it" } else { "them" };
    let ids: Vec<String> = after[copied.landed.clone()].iter().map(|row| String::from(row.id().as_str())).collect();
    let fresh = Some(format!("{} {}", if ids.len() == 1 { "a fresh id" } else { "fresh ids" }, ids.join(", ")));
    let banded = tops.iter().any(|&row| chained(&rack, row).is_some()).then(|| String::from("a row from a band landing outside every band"));
    let lanes = lanes_said(copied.lanes.curves.len(), copied.lanes.lfos.len()).map(|lanes| if copied.carried { format!("{lanes} on {them} copied with {them}") } else { format!("{lanes} on {them} left behind, as automationLock is on") });
    let unwired = tally(copied.unwired, "sourceTrack", &format!(" cleared, as {} would take its own signal or loop back", path::joined(to_owner)));
    let skipped = (!left.is_empty()).then(|| format!("{} left out, as only effect rows copy to another rack", spoken(&left)));
    let said = listed([skipped, fresh, banded, lanes, unwired, bands::moved_by(&copied.joined, &[], &format!(" of {target}")), Some(format!("{list} unchanged"))], "nothing else changed");
    let did = format!("Copied {what} to {spot}, {landing}: {said}");
    let to_shifts = to_numbered.shifts(&copied.joined, after.len());
    owned(&project, to_owner, did, None).map(|edits| to_named.handed(renumbering(edits, steps, to_shifts), &to_lanes, &[], &copied.joined))
}

fn capitalized(said: &str) -> String {
    let mut letters = said.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn yielded(row: &Json, project: &Project, host: Host, index: usize) -> Json {
    let mut row = row.clone();
    if let Some(landed) = project.rack(host).get(index).map(Row::id)
        && let Some(id) = row.get_mut("id")
    {
        *id = Json::String(String::from(landed.as_str()));
    }
    row
}

pub(super) fn racked(row: &Json, asked: &Json, chain: Vec<Row>, kept: Vec<Placed>, document: &Json, steps: &[String], preset: &dyn Fn(&str) -> Option<Rc<Json>>) -> Result<Vec<Edit>, String> {
    let at = path::joined(steps);
    let banded = bands::band_path(steps);
    let row_at = banded.map_or(steps, |(row_at, _)| row_at);
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let (host, owner) = rack_of(&project, row_at).ok_or_else(|| format!("insert with a row takes a rack row like tracks/N/rack/R, or a band like tracks/N/rack/R/bands/B; {at} is neither"))?;
    let list_steps = &row_at[..row_at.len() - 1];
    let list = path::joined(list_steps);
    let entries = path::locate(document, list_steps).and_then(Json::as_array).unwrap_or(&[]);
    let index = row_at.last().and_then(|row| row.parse::<usize>().ok()).filter(|index| *index <= entries.len()).ok_or_else(|| format!("{list} holds {}; a row goes in at 0 through {}", counted(entries.len(), "row"), entries.len()))?;
    let file = row.get("preset").and_then(Json::as_str);
    let rows: Vec<Row> = match file {
        Some(file) => match preset(file).as_ref().and_then(|fetched| fetched.get("document")).and_then(Preset::from_json) {
            Some(Preset::Row(head, chain, _)) => std::iter::once(head).chain(chain).collect(),
            _ => return Ok(vec![Edit { steps: row_at.to_vec(), sent: row.clone(), did: None, arranged: false, reread: false, said: None, shifts: Vec::new(), kept: Vec::new(), banded: Vec::new() }]),
        },
        None => Row::from_json(row).map(|head| std::iter::once(head).chain(chain).collect()).unwrap_or_default(),
    };
    let Some(&head) = rows.first() else {
        return Err(format!("{at} takes no {} row there: the row would not read; manual at tracks/1/rack gives each kind's keys", row.get("kind").and_then(Json::as_str).unwrap_or("such")));
    };
    let kind = presets::kind_of(&head).unwrap_or_default();
    let short = (taken(project.rack(host)) + taken(&rows)).saturating_sub(RACK_ROWS);
    if short > 0 {
        return Err(format!("{list} has no room for the row: it would be {}", crowding(short)));
    }
    let (rack, numbered) = (project.rack(host).clone(), bands::Written::of(&project, host, entries));
    let spot = (index..numbered.len()).find_map(|written| numbered.at(written)).unwrap_or(rack.len());
    let band = match banded {
        Some((_, band)) => {
            let head = numbered.at(index).ok_or_else(|| format!("No row at {}: the rack has {}", path::joined(row_at), counted(entries.len(), "row")))?;
            bands::banding(&rack, head, band, &path::joined(row_at))?;
            Some((head, band, usize::MAX))
        }
        None => chained(&rack, spot).map(|(head, band)| (head, band, bands::into_band(&rack, head, band, spot, None))),
    };
    if band.is_some() && !rows.iter().all(Row::chainable) {
        return Err(format!("{at} takes no {kind} row: {}", bands::IN_BANDS));
    }
    if band.is_none() && index == 0 && project.cores(host) == Cores::Required {
        return Err(format!("{at} is the midi row's place; a MIDI track's other rows go in from row 1"));
    }
    let (mut whole, lanes) = (project.clone(), project.automation(host).clone());
    let lay = |project: &mut Project, rows: Vec<Row>| match band {
        Some((head, band, position)) => project.insert_in_band(host, head, band, position, rows),
        None => project.insert_rows(host, spot, rows),
    };
    let (map, landed) = lay(&mut whole, rows.clone());
    let mut stand = head;
    stand.set_chains([0; CHAINS]);
    let (_, own) = lay(&mut project, if file.is_some() { vec![stand] } else { rows.clone() });
    let mut sent = path::locate(&project.to_json(), owner).cloned().ok_or("The project came back without the rack's owner")?;
    path::place(&mut sent, &[String::from("rack"), own.start.to_string()], yielded(row, &project, host, own.start))?;
    if file.is_none() {
        let mut probe = document.clone();
        path::place(&mut probe, owner, sent.clone())?;
        if !Project::from_json(&probe).is_some_and(|probe| probe.rack(host).len() == project.rack(host).len()) {
            let why = if head.takes_notes() && project.cores(host) == Cores::Refused {
                "only a MIDI track's rack holds midi, Core and bus rows"
            } else if head.is_bus() && rack.iter().any(Row::is_bus) {
                "a rack holds one bus row, and this one has its own"
            } else {
                "the app would not keep it"
            };
            return Err(format!("{at} takes no {kind} row there: {why}"));
        }
    }
    let after = whole.rack(host);
    let what = match file {
        Some(file) => format!("{file}, {}", bands::named(after, landed.start)),
        None => bands::named(after, landed.start),
    };
    let [_, renumbered] = bands::lanes_moved(&lanes, &map);
    let said = listed([bands::moved_by(&map, &[], " below"), renumbered], "nothing else moved");
    let typed = Json::Object(vec![(String::from("rack"), Json::Array((0..=own.start).map(|slot| if slot == own.start { asked.clone() } else { Json::Null }).collect()))]);
    let did = format!("Inserted {what} at {}: {said}", bands::spot(after, &list, landed.start));
    let edits = vec![Edit { steps: owner.to_vec(), sent, did: Some(Did::plain(did)), arranged: true, reread: true, said: Some(typed), shifts: Vec::new(), kept, banded: Vec::new() }];
    Ok(renumbering(edits, list_steps, numbered.shifts(&map, after.len())))
}

pub(super) struct Seat {
    at: Vec<String>,
    cores: Cores,
    was: Option<Row>,
    midi: bool,
    only: bool,
    settled: (usize, bool, bool),
}

fn parsed(document: &Json, at: &[String]) -> Vec<Option<Row>> {
    path::locate(document, &at[..at.len() - 1]).and_then(Json::as_array).map_or_else(Vec::new, |entries| entries.iter().map(Row::from_json).collect())
}

fn landed_at(cores: Cores, rows: &[Option<Row>], index: usize) -> Option<usize> {
    let kept: Vec<Row> = rows.iter().flatten().copied().collect();
    rows.get(index).copied().flatten().and_then(|_| settled_index(cores, &kept, rows[..index].iter().flatten().count()))
}

pub(super) fn seat(document: &Json, steps: &[String]) -> Option<Seat> {
    let depth = (3..=4).find(|depth| steps.get(..*depth).and_then(presets::host_of).is_some())?;
    let at = steps[..depth].to_vec();
    let kind = path::locate(document, &at[..2]).and_then(|owner| owner.get("kind")).and_then(Json::as_str);
    let cores = if at[0] == "tracks" && !matches!(kind, Some("audio" | "group")) { Cores::Required } else { Cores::Refused };
    let index = at[depth - 1].parse::<usize>().ok()?;
    let rows = parsed(document, &at);
    let was = match rows.get(index) {
        Some(entry) => Some((*entry)?),
        None if index == rows.len() => None,
        None => return None,
    };
    let landed = match was {
        Some(_) => Some(landed_at(cores, &rows, index)?),
        None => None,
    };
    let kept: Vec<Row> = rows.into_iter().flatten().collect();
    let generates = cores == Cores::Required;
    let only = generates && was.is_some_and(|was| was.is_core()) && kept.iter().filter(|row| row.is_core()).count() == 1;
    let midi = generates && landed == Some(0) && was.is_some_and(|was| was.is_midi());
    Some(Seat { at, cores, was, midi, only, settled: settling(cores, &kept) })
}

pub(super) fn seated(document: &Json, seat: Option<Seat>, steps: &[String]) -> Result<(), String> {
    let Some(seat) = seat else {
        return Ok(());
    };
    let depth = seat.at.len();
    let at = steps.get(..depth).filter(|at| at[..depth - 1] == seat.at[..depth - 1]).unwrap_or(&seat.at);
    let index = at[depth - 1].parse::<usize>().unwrap_or_default();
    let rows = parsed(document, at);
    let kept: Vec<Row> = rows.iter().flatten().copied().collect();
    let (count, midiless, coreless) = settling(seat.cores, &kept);
    let (held, was_midiless, was_coreless) = seat.settled;
    let (gained_midi, gained_core) = (midiless && !was_midiless, coreless && !was_coreless);
    let whole = count >= held + usize::from(seat.was.is_none());
    if wanted(seat.cores, &kept) > RACK_ROWS || (landed_at(seat.cores, &rows, index).is_some() && !gained_midi && !gained_core && whole) {
        return Ok(());
    }
    let (place, list) = (path::joined(at), path::joined(&at[..depth - 1]));
    let key = seat.was.map_or("", |was| if was.is_midi() { "arp/on" } else { was.mix_key() });
    let like = if key.is_empty() { String::new() } else { format!(", like {place}/{key}") };
    let Some(now) = rows.get(index).copied().flatten() else {
        return Err(match seat.was {
            Some(_) if seat.midi => format!("{place} is the midi row's place, so a row written there is a midi row, kind midi; write one of its keys at its own path{like}"),
            Some(was) => format!("{place} holds a {} row, and what is written there is no row, so the row would go; write a row whole, with its kind, or one of its keys at its own path{like}", presets::kind_of(&was).unwrap_or_default()),
            None => format!("{place} takes no row there: what is written is no row; a row is written whole, with its kind"),
        });
    };
    let kind = presets::kind_of(&now).unwrap_or_default();
    let bus = rows.iter().enumerate().find(|(row, entry)| *row != index && entry.is_some_and(|entry| entry.is_bus())).map(|(row, _)| row);
    Err(if gained_midi {
        format!("{place} is the midi row's place; a MIDI track's other rows go in from row 1, so insert the {kind} row at {list}/1")
    } else if gained_core && seat.only {
        format!("{place} is the track's only Core, and a MIDI track keeps one; insert the {kind} row beside it")
    } else if seat.cores == Cores::Refused && now.takes_notes() {
        format!("{place} takes no {kind} row there: {} takes effects alone", path::joined(&at[..depth - 2]))
    } else if let (true, Some(bus)) = (now.is_bus(), bus) {
        format!("{place} takes no bus row there: a rack holds one bus row at most, and {list}/{bus} is one")
    } else if now.is_bus() {
        format!("{place} takes no bus row there: a bus row last at its default levels splits off nothing, so it goes")
    } else {
        format!("{place} takes no {kind} row there")
    })
}

pub(super) fn kept_midi(document: &Json, steps: &[String], sent: &mut Json, preset_kind: &dyn Fn(&str) -> Option<String>) -> Option<Json> {
    let whole = match steps {
        [tracks, _, rack] if tracks == "tracks" && rack == "rack" => false,
        [tracks, _] if tracks == "tracks" => true,
        _ => return None,
    };
    let owner = path::locate(document, &steps[..2])?;
    let effects = |track: &Json| matches!(track.get("kind").and_then(Json::as_str), Some("audio" | "group"));
    let rack = match (whole, &*sent) {
        (false, rack) => Some(rack),
        (true, track @ Json::Object(_)) if track.get("preset").is_none() && !effects(track) => track.get("rack"),
        (true, _) => return None,
    };
    let written: Vec<Json> = match rack {
        Some(Json::Array(rows)) => rows.clone(),
        None | Some(Json::Null) => Vec::new(),
        Some(_) => return None,
    };
    let midi = |entry: &Json| match (entry.get("kind").and_then(Json::as_str), entry.get("preset").and_then(Json::as_str)) {
        (Some(kind), _) => kind == MidiRow::KIND,
        (None, Some(file)) => preset_kind(file).as_deref() == Some(MidiRow::KIND),
        (None, None) => false,
    };
    let own = owner.get("rack").and_then(Json::as_array).and_then(|rows| rows.iter().find(|entry| Row::from_json(entry).is_some())).filter(|entry| Row::from_json(entry).is_some_and(|row| row.is_midi()));
    let own = own.filter(|_| !effects(owner) && !written.iter().any(midi)).cloned()?;
    let unkept = Json::Array(std::iter::once(Json::Null).chain(written.iter().cloned()).collect());
    let rows = Json::Array(std::iter::once(own).chain(written).collect());
    if !whole {
        *sent = rows;
        return Some(unkept);
    }
    let mut said = sent.clone();
    path::place(&mut said, &[String::from("rack")], unkept).ok()?;
    for key in ["curves", "lfos"] {
        let lanes = |track: &Json| track.get(key).and_then(Json::as_array).map(<[Json]>::to_vec).unwrap_or_default();
        let on_midi = lanes(owner).into_iter().filter(|lane| lane.get("row").and_then(|row| row.as_index(RACK_ROWS)) == Some(0));
        let moved: Vec<Json> = lanes(sent).iter().map(|lane| rerowed(lane, &|row| row + 1)).chain(on_midi).collect();
        if !moved.is_empty() {
            path::place(sent, &[String::from(key)], Json::Array(moved)).ok()?;
        }
    }
    path::place(sent, &[String::from("rack")], rows).ok().map(|_| said)
}

pub(super) fn added(document: &Json, steps: &[String]) -> bool {
    let Some((row, list)) = steps.split_last().filter(|(_, list)| list.last().is_some_and(|step| step == "rack")) else {
        return false;
    };
    row.parse::<usize>().ok() == Some(path::locate(document, list).and_then(Json::as_array).map_or(0, <[Json]>::len))
}

pub(super) fn fresh(app: &dyn tools::Host, row: &Json, place: &[String], kept: &mut Vec<Placed>) -> (Json, Vec<Row>) {
    let rows = match (row, row.get("preset"), row.get("kind").and_then(Json::as_str)) {
        (Json::Object(_), None, Some(kind)) => app.fresh_rows(kind),
        _ => Vec::new(),
    };
    let (Json::Object(written), Some(mut merged @ Json::Object(_))) = (row, rows.first().map(Row::to_json)) else {
        return (row.clone(), Vec::new());
    };
    for (key, value) in written {
        merged.set(key, value.clone());
    }
    let Some(count) = Row::from_json(&merged).and_then(|head| head.parallel().map(|parallel| parallel.count())) else {
        return (merged, Vec::new());
    };
    let (default, spans) = (rows[0].chains().unwrap_or([0; CHAINS]), band_rows(&rows, 0));
    let chains: [usize; CHAINS] = std::array::from_fn(|band| if band < count { default[band] } else { 0 });
    let chain = spans.into_iter().take(count).flat_map(|band| rows[band].to_vec()).collect();
    (bands::row_with_rows(&merged, chains, place, kept), chain)
}

pub(super) fn rerowed(lane: &Json, later: &impl Fn(usize) -> usize) -> Json {
    let Json::Object(fields) = lane else {
        return lane.clone();
    };
    let moved = fields.iter().map(|(key, value)| match value.as_index(RACK_ROWS) {
        Some(row) if key == "row" => (key.clone(), Json::Number(later(row) as f64)),
        _ => (key.clone(), value.clone()),
    });
    Json::Object(moved.collect())
}

pub(super) fn aimed(lanes: &Automation, on: impl Fn(usize) -> bool) -> Option<String> {
    let held = |row: Option<usize>| row.is_some_and(&on);
    lanes_said(lanes.curves.iter().filter(|curve| held(curve.aim.row())).count(), lanes.lfos.iter().filter(|lfo| held(lfo.aim.row())).count())
}

fn lanes_said(curves: usize, lfos: usize) -> Option<String> {
    let said: Vec<String> = [(curves, "curve"), (lfos, "LFO lane")].into_iter().filter(|(count, _)| *count > 0).map(|(count, noun)| counted(count, noun)).collect();
    (!said.is_empty()).then(|| said.join(", "))
}

pub(super) fn crowding(short: usize) -> String {
    format!("{} more than the {RACK_ROWS} a rack holds, a row counting once for each of its times", counted(short, "row"))
}

pub(super) fn crowded(document: &Json) -> Option<String> {
    let (host, short) = Project::crowded(document)?;
    let rack = match host {
        Host::Track(track) => format!("tracks/{track}/rack"),
        Host::Send(send) => format!("returns/{send}/rack"),
        Host::Master => String::from("master/rack"),
    };
    Some(format!("{rack} would be {}", crowding(short)))
}

pub(super) fn orphan(document: &Json) -> Option<usize> {
    let mut grouped = false;
    for (index, track) in document.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
        let group = track.get("kind").and_then(Json::as_str) == Some("group");
        let inside = !group && track.get("inGroup").and_then(Json::as_bool).unwrap_or(false);
        if inside && !grouped {
            return Some(index);
        }
        if !inside {
            grouped = group;
        }
    }
    None
}

pub(super) fn stranding(document: &Json, orphan: usize, shifts: &[Shift]) -> Option<String> {
    let tracks = document.get("tracks").and_then(Json::as_array)?;
    let group = |track: &Json| track.get("kind").and_then(Json::as_str) == Some("group");
    let inside = |track: &Json| !group(track) && track.get("inGroup").and_then(Json::as_bool).unwrap_or(false);
    let placed = orphan.checked_sub(1)?;
    let head = (0..placed).rev().find(|&above| !inside(&tracks[above])).filter(|&above| group(&tracks[above]))?;
    let last = (orphan..tracks.len()).take_while(|&below| inside(&tracks[below])).last()?;
    let (at, below) = shifts.iter().enumerate().rev().find_map(|(order, shift)| {
        let then = |index: usize| shifts[order + 1..].iter().rev().try_fold(index, |index, later| unshifted(index, *later));
        match *shift {
            Shift::Insert(new) if then(placed) == Some(new) => then(last).map(|below| (new, below)),
            _ => None,
        }
    })?;
    let name = tracks[head].get("name").and_then(Json::as_str).map(str::trim).filter(|name| !name.is_empty()).map_or_else(String::new, |name| format!(" {name}"));
    Some(format!("the track inserted at tracks/{at} with inGroup false would sit among the members of the group{name}, stranding the {} below it; insert at tracks/{below} to place it below the group", counted(last + 1 - orphan, "member")))
}

fn unshifted(index: usize, shift: Shift) -> Option<usize> {
    match shift {
        Shift::Insert(new) => (index != new).then(|| index - usize::from(index > new)),
        Shift::Remove(gone) => Some(index + usize::from(index >= gone)),
        Shift::Move(from, to) => Some(crate::project::moved_index(index, to, from)),
    }
}

fn dropped(document: &Json, index: &str) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let count = project.tracks.len();
    let at = index.parse::<usize>().ok().filter(|at| *at < count).ok_or_else(|| format!("No track at tracks/{index}: the project has {}", counted(count, "track")))?;
    let name = format!(" {}", project.tracks[at].name);
    let members = project.members_of(at).len();
    let others: Vec<usize> = project.tracks.iter().enumerate().filter(|(index, _)| *index != at).flat_map(|(_, track)| sources_of(track)).chain(project.returns().flat_map(|ret| wired(&ret.rack))).collect();
    let (cut, renumbered) = (others.iter().filter(|source| **source == at).count(), others.iter().filter(|source| **source > at).count());
    if !project.remove_track(at) {
        return Err(String::from("The project keeps one track at least"));
    }
    let said = listed([tally(members, "member", " left ungrouped"), tally(count - 1 - at, "track", " below moved up one"), tally(renumbered, "track reference", " renumbered, sourceTrack and follows"), tally(cut, "reference", " to it dropped")], "nothing else moved");
    let marks = marks_of(document);
    edits(&project, document, Scope::Whole, marks, marks, &Did::plain(format!("Removed{name} at tracks/{at}: {said}"))).map(|edits| shifting(edits, vec![Shift::Remove(at)]))
}

fn left_group(document: &Json, index: &str) -> Option<Vec<Edit>> {
    let mut project = Project::from_json(document)?;
    let at = index.parse::<usize>().ok()?;
    let last = project.members_of(project.group_of(at)?).last().copied().filter(|last| *last != at)?;
    let name = format!(" {}", project.tracks[at].name);
    let renumbered = sources(&project).into_iter().filter(|source| (at..=last).contains(source)).count();
    project.move_track(at, last);
    project.tracks[last].inside = false;
    let said = listed([tally(last - at, "member", " moved up one"), tally(renumbered, "track reference", " renumbered, sourceTrack and follows")], "nothing else moved");
    let marks = marks_of(document);
    edits(&project, document, Scope::Whole, marks, marks, &Did::plain(format!("Ungrouped{name}, moved from tracks/{at} to tracks/{last}, below its group: {said}"))).ok().map(|edits| shifting(edits, vec![Shift::Move(at, last)]))
}

pub(super) fn tracked(track: &Json, document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    let tracks = document.get("tracks").and_then(Json::as_array).unwrap_or(&[]);
    let at = match steps {
        [list, index] if list == "tracks" => index.parse::<usize>().ok().filter(|at| *at <= tracks.len()),
        _ => None,
    };
    let Some(at) = at else {
        return Err(format!("insert with a track takes tracks/0 to tracks/{} or tracks/end; {} is not one", tracks.len(), path::joined(steps)));
    };
    if tracks.len() >= TRACKS {
        return Err(format!("The project holds {TRACKS} tracks, its most"));
    }
    let mut appended = document.clone();
    path::place(&mut appended, &[String::from("tracks"), tracks.len().to_string()], track.clone())?;
    let mut project = Project::from_json(&appended).ok_or("The document would not read as a project")?;
    let placed = project.tracks.pop().ok_or("The document would not read as a project")?;
    let under = at.checked_sub(1).is_some_and(|above| project.tracks[above].group || project.tracks[above].inside);
    if placed.group && under && project.tracks.get(at).is_some_and(|below| below.inside) {
        return Err(among(at, (at..=project.tracks.len()).find(|&below| project.tracks.get(below).is_none_or(|track| !track.inside)).unwrap_or(project.tracks.len())));
    }
    let rows = track.get("rack").and_then(Json::as_array).map_or(&[][..], |rows| rows);
    let renumbered = sources(&project).into_iter().chain(placed.follows).chain(rows.iter().filter_map(raw_source)).filter(|source| *source >= at).count();
    project.add_track(at, placed);
    let chosen = track.get("inGroup").and_then(Json::as_bool);
    if let Some(inside) = chosen {
        project.tracks[at].inside = inside && !project.tracks[at].group;
    }
    let joined = project.group_of(at).filter(|_| chosen.is_none()).map_or(String::new(), |group| {
        let among = project.tracks.get(at + 1).is_some_and(|below| below.inside);
        let leaving = if among { format!(", among its members: false written at tracks/{at}/inGroup moves it below them") } else { format!(": inGroup false in the inserted object keeps it out, and false written at tracks/{at}/inGroup takes it out now") };
        format!("; without inGroup it joined the group {} at tracks/{group}{leaving}", project.tracks[group].name)
    });
    let name = track.get("name").and_then(Json::as_str).map(str::trim).filter(|name| !name.is_empty()).map_or(String::new(), |name| format!(" {name}"));
    let said = listed([tally(tracks.len() - at, "track", " below it moved down one"), tally(renumbered, "track reference", " renumbered, sourceTrack and follows")], "nothing else moved");
    let marks = marks_of(document);
    let mut out = edits(&project, document, Scope::Whole, marks, marks, &Did::plain(format!("Inserted{name} at tracks/{at}: {said}{joined}")))?;
    let later = |source: usize| if source >= at { source + 1 } else { source };
    if let (Json::Object(fields), Some(edit)) = (track, out.first_mut())
        && let Json::Array(list) = &mut edit.sent
        && let Some(Json::Object(landed)) = list.get(at)
    {
        let carried = |(key, value): &(String, Json)| match value {
            Json::Array(rows) if key == "rack" => (key.clone(), Json::Array(rows.iter().map(|row| rewired(row, &later)).collect())),
            _ => moved(key, value, &later),
        };
        let grouped = |key: &str| key == "inGroup";
        list[at] = Json::Object(fields.iter().filter(|(key, _)| !grouped(key)).map(carried).chain(landed.iter().filter(|(key, _)| grouped(key)).cloned()).collect());
        edit.said = Some(Json::Array((0..list.len()).map(|index| if index == at { track.clone() } else { Json::Null }).collect()));
    }
    Ok(shifting(out, vec![Shift::Insert(at)]))
}

pub(super) fn numbered(document: &mut Json) -> Vec<String> {
    let nameless = |track: &Json| matches!(track, Json::Object(_)) && track.get("name").and_then(Json::as_str).is_none_or(|name| name.trim().is_empty());
    let found: Vec<usize> = document.get("tracks").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate().filter(|(_, track)| nameless(track)).map(|(index, _)| index).collect();
    let Some(mut project) = Project::from_json(document).filter(|_| !found.is_empty()) else {
        return Vec::new();
    };
    let (count, mut lines) = (project.tracks.len(), Vec::new());
    for index in found.into_iter().filter(|index| *index < count) {
        let mut track = project.tracks.remove(index);
        track.name.clear();
        project.add_track_outside(index, track);
        let name = project.tracks[index].name.clone();
        if path::place(document, &[String::from("tracks"), index.to_string(), String::from("name")], Json::String(name.clone())).is_ok() {
            lines.push(format!("tracks/{index}: {name}"));
        }
    }
    lines
}

fn moved(key: &str, value: &Json, later: &impl Fn(usize) -> usize) -> (String, Json) {
    match value.as_index(TRACKS) {
        Some(source) if key == "sourceTrack" || key == "follows" => (String::from(key), Json::Number(later(source) as f64)),
        _ => (String::from(key), value.clone()),
    }
}

fn raw_source(row: &Json) -> Option<usize> {
    let wires = match Row::from_json(row) {
        Some(parsed) => parsed.effect().is_some_and(|slot| slot.wiring().is_some()),
        None => true,
    };
    row.get("sourceTrack").and_then(|source| source.as_index(TRACKS)).filter(|_| wires)
}

fn rewired(row: &Json, later: &impl Fn(usize) -> usize) -> Json {
    let Json::Object(fields) = row else {
        return row.clone();
    };
    Json::Object(fields.iter().map(|(key, value)| moved(key, value, later)).collect())
}

pub(super) fn duplicated(document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    match steps {
        [tracks, index] if tracks == "tracks" => duplicated_track(document, index),
        [tracks, index, clips, at] if tracks == "tracks" && clips == "clips" => reclipped(document, |document| duplicated_clip(document, index, at)),
        _ => Err(format!("duplicate takes tracks/N, a track with its members, or tracks/N/clips/K, a clip after itself; {} is neither", path::joined(steps))),
    }
}

fn duplicated_track(document: &Json, index: &str) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let count = project.tracks.len();
    let at = index.parse::<usize>().ok().filter(|at| *at < count).ok_or_else(|| format!("No track at tracks/{index}: the project has {}", counted(count, "track")))?;
    let chosen: Vec<usize> = std::iter::once(at).chain(project.members_of(at)).collect();
    let last = chosen[chosen.len() - 1];
    if count + chosen.len() > TRACKS {
        return Err(format!("The project holds {}; {} more would pass {TRACKS}", counted(count, "track"), chosen.len()));
    }
    let renumbered = sources(&project).into_iter().chain(chosen.iter().flat_map(|&track| sources_of(&project.tracks[track]))).filter(|source| *source > last).count();
    let held: usize = chosen.iter().map(|&track| wired(&project.tracks[track].rack).count()).sum();
    let added = project.duplicate_tracks(&chosen);
    let kept: usize = (last + 1..last + 1 + added).map(|copy| wired(&project.tracks[copy].rack).count()).sum();
    let name = format!(" {}", project.tracks[at].name);
    let landed = if added > 1 { format!("tracks/{} to {}", last + 1, last + added) } else { format!("tracks/{}", last + 1) };
    let said = listed([tally(added - 1, "member", " with it"), tally(count - 1 - last, "track", " below moved down"), tally(renumbered, "track reference", " renumbered, sourceTrack and follows"), tally(held.saturating_sub(kept), "sourceTrack", " left off the copy, where it would loop back")], "nothing else moved");
    let marks = marks_of(document);
    edits(&project, document, Scope::Whole, marks, marks, &Did::plain(format!("Duplicated{name} as {landed}: {said}"))).map(|edits| shifting(edits, (0..added).map(|copy| Shift::Insert(last + 1 + copy)).collect()))
}

fn duplicated_clip(document: &Json, track: &str, at: &str) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let index = track.parse::<usize>().ok().filter(|index| *index < project.tracks.len()).ok_or_else(|| format!("No track at tracks/{track}: the project has {}", counted(project.tracks.len(), "track")))?;
    let clip = at.parse::<usize>().ok().and_then(|at| sorted_slot(document, index, at)).and_then(|at| project.tracks[index].clips.get(at)).cloned().ok_or_else(|| no_clip(document, index, at, project.tracks[index].clips.len()))?;
    let length = clip.length;
    let (start, end) = (clip.end(), clip.end() + length);
    if end > project.limit() {
        return Err(format!("A copy would run past {}", no_room(project.firm_end)));
    }
    let (bpm, carry, limit) = (project.bpm, !project.lock, project.limit());
    let owner = &project.tracks[index];
    let covered = |other: &Clip| start <= other.start && other.end() <= end;
    let replaced = owner.clips.iter().filter(|other| covered(other)).count();
    let trimmed = owner.clips.iter().filter(|other| other.start < end && start < other.end() && !covered(other)).count();
    let cleared = if carry { node_ticks(&owner.automation).filter(|tick| (start..owner.reach(end)).contains(tick)).count() } else { 0 };
    let locked = !carry && !owner.automation.curves.is_empty();
    let piece = owner.piece(clip, carry).shifted(length);
    let carried: usize = piece.curves.iter().map(|curve| curve.nodes.len()).sum();
    project.tracks[index].lay_within(piece, carry, bpm, limit);
    let clips = listed([tally(replaced, "clip", " there replaced"), tally(trimmed, "clip", " there trimmed")], "no clip lay there");
    let automation = match (carried, cleared) {
        _ if locked => Some(String::from(LOCKED)),
        (0, 0) => None,
        (0, cleared) => Some(format!("{} there cleared", counted(cleared, "node"))),
        (carried, 0) => Some(format!("automation carried, {}", counted(carried, "node"))),
        (carried, cleared) => Some(format!("automation carried, {}, {cleared} there cleared", counted(carried, "node"))),
    };
    let marks = marks_of(document);
    let did = format!("Duplicated tracks/{index}/clips/{at} at beat {}, {}: {clips}{}", tidy(beats(start)), bars(&[(start, end)]), automation.map(|said| format!("; {said}")).unwrap_or_default());
    edits(&project, document, Scope::Track(index), marks, marks, &Did::plain(did))
}

pub(super) fn matched(app: &dyn tools::Host, document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    match steps {
        [tracks, track, clips, at] if tracks == "tracks" && clips == "clips" => matched_clips(app, document, track, at),
        [.., rack, _] if rack == "rack" => matched_rows(document, steps),
        _ => Err(format!("match takes an audio clip like tracks/N/clips/K or a sidechain row like tracks/N/rack/R; {} is neither", path::joined(steps))),
    }
}

fn matched_clips(app: &dyn tools::Host, document: &Json, track: &str, at: &str) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let index = track.parse::<usize>().ok().filter(|index| *index < project.tracks.len()).ok_or_else(|| format!("No track at tracks/{track}: the project has {}", counted(project.tracks.len(), "track")))?;
    let owner = &mut project.tracks[index];
    let like = at.parse::<usize>().ok().and_then(|at| sorted_slot(document, index, at)).filter(|like| *like < owner.clips.len()).ok_or_else(|| no_clip(document, index, at, owner.clips.len()))?;
    if owner.clips[like].file.is_none() {
        return Err(format!("tracks/{index}/clips/{at} holds notes; match takes an audio clip or a sidechain row"));
    }
    let alike = app.alike(&owner.clips, like);
    for &other in &alike {
        owner.clips[other].file = owner.clips[other].matched(&owner.clips[like], |clip| app.heard_until(clip));
    }
    let places: Vec<String> = alike.iter().map(|other| format!("clips/{other}")).collect();
    let did = if alike.is_empty() { format!("Matched nothing to tracks/{index}/clips/{at}: no other clip on its track sounds like it") } else { format!("Matched {} of tracks/{index} to clips/{at}, its fadeIn, fadeOut, level spans, ceilings, semitones and cents: {}", counted(alike.len(), "clip"), named(&places)) };
    let marks = marks_of(document);
    edits(&project, document, Scope::Track(index), marks, marks, &Did::plain(did))
}

fn matched_rows(document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    let at = path::joined(steps);
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let (host, _) = rack_of(&project, steps).ok_or_else(|| format!("{at} is not a rack row"))?;
    let entries = path::locate(document, &steps[..steps.len() - 1]).and_then(Json::as_array).unwrap_or(&[]);
    let settled = |written: usize| (written < entries.len()).then(|| presets::settled(&project, host, entries, written)).flatten();
    let row = steps.last().and_then(|row| row.parse::<usize>().ok()).and_then(settled).ok_or_else(|| format!("No row at {at}: the rack has {}", counted(entries.len(), "row")))?;
    let source = project.rack(host)[row].effect().and_then(|slot| slot.source());
    let Some(others) = project.match_sidechains(host, row) else {
        return Err(format!("{at} is a {} row; match takes a sidechain row or an audio clip", presets::kind_of(&project.rack(host)[row]).unwrap_or_default()));
    };
    let places: Vec<String> = others.iter().map(|(owner, index)| match owner {
        Host::Track(track) => format!("tracks/{track}/rack/{index}"),
        Host::Send(send) => format!("returns/{send}/rack/{index}"),
        Host::Master => format!("master/rack/{index}"),
    }).collect();
    let signal = source.map_or_else(|| String::from("without a sourceTrack"), |(track, _)| format!("taking the signal from tracks/{track}"));
    let did = if places.is_empty() { format!("Matched nothing to {at}: no other sidechain row is {signal}") } else { format!("Matched {} {signal} to {at}: {}", counted(places.len(), "sidechain row"), named(&places)) };
    let marks = marks_of(document);
    edits(&project, document, Scope::Whole, marks, marks, &Did::plain(did))
}

pub(super) fn rolled(operation: &str, given: &Json, document: &Json, steps: &[String], filter: &Filter) -> Result<Vec<Edit>, String> {
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    if operation == "quantize" {
        return quantized(given, document, &mut project, steps, filter);
    }
    let at = path::joined(steps);
    if filter.any() {
        return Err(format!("fromBeat, untilBeat, above, below and picked choose notes for transpose, scale, fit or quantize; {operation} takes the whole clip"));
    }
    let found = match steps {
        [tracks, track, clips, slot] if tracks == "tracks" && clips == "clips" => track.parse::<usize>().ok().filter(|track| *track < project.tracks.len()).zip(slot.parse::<usize>().ok()),
        _ => None,
    };
    let (index, slot) = found.and_then(|(index, slot)| Some((index, sorted_slot(document, index, slot)?))).filter(|(index, slot)| *slot < project.tracks[*index].clips.len()).ok_or_else(|| format!("{operation} takes a MIDI clip like tracks/N/clips/K; nothing is at {at}"))?;
    let (limit, firm) = (project.limit(), project.firm_end);
    let owner = &mut project.tracks[index];
    if owner.audio || owner.clips[slot].file.is_some() {
        let instead = if operation == "reverse" { "; the reverse tool turns a wave back to front, as REV in the wave view" } else { "" };
        return Err(format!("{at} plays a wave; {operation} takes a MIDI clip{instead}"));
    }
    let next = owner.clips.get(slot + 1).map(|next| next.start);
    let clip = &mut owner.clips[slot];
    let (room, count) = (next.unwrap_or(limit) - clip.end(), counted(clip.notes.len(), "note"));
    let spanned = |clip: &Clip| format!("{}, {}", beats_said(tidy(beats(clip.length))), bars(&[(clip.start, clip.end())]));
    let did = match operation {
        "double" => {
            let whole = 2 * clip.length;
            roll::double(clip, room);
            let stop = match (next, firm) {
                (Some(_), _) => String::from("where the next clip begins"),
                (None, Some(end)) => format!("at {}", song_end(end)),
                (None, None) => String::from("at the song's limit"),
            };
            let cut = if clip.length < whole { format!(", ending {stop} with {} left", counted(clip.notes.len(), "note")) } else { String::new() };
            format!("Doubled {at} to {}: {count} stretched with it{cut}", spanned(clip))
        }
        "halve" => {
            roll::halve(clip);
            format!("Halved {at} to {}: {count} shrunk with it", spanned(clip))
        }
        "reverse" => {
            roll::reverse(clip);
            format!("Reversed {at}: {} turned back to front in time", counted(clip.notes.len(), "note"))
        }
        _ => {
            let chords = roll::chordify(clip);
            let mut starts: Vec<i32> = chords.iter().map(|note| ticks(f64::from(note.start))).collect();
            starts.dedup();
            format!("Turned {at} into chords: {count} gathered into {} of {}", counted(starts.len(), "chord"), counted(chords.len(), "note"))
        }
    };
    noted(&project, index, did)
}

fn quantized(given: &Json, document: &Json, project: &mut Project, steps: &[String], filter: &Filter) -> Result<Vec<Edit>, String> {
    let grid = given.as_f64().filter(|grid| grid.is_finite() && ticks(*grid) >= 1 && ticks(*grid) <= TICKS_PER_BAR * 4).ok_or("quantize is a grid in beats, as 0.25 for sixteenths, from one tick to sixteen beats")?;
    let at = if steps.is_empty() { String::from("the song") } else { spoken(document, steps) };
    let count = project.tracks.len();
    let track_at = |track: &String| track.parse::<usize>().ok().filter(|track| *track < count);
    let scope: Vec<(usize, Option<usize>)> = match steps {
        [] => (0..count).map(|track| (track, None)).collect(),
        [tracks, track] if tracks == "tracks" => track_at(track).map(|track| (track, None)).into_iter().collect(),
        [tracks, track, clips, slot] if tracks == "tracks" && clips == "clips" => track_at(track).zip(slot.parse::<usize>().ok()).and_then(|(track, slot)| Some((track, Some(sorted_slot(document, track, slot)?)))).into_iter().collect(),
        _ => Vec::new(),
    };
    if scope.is_empty() {
        return Err(format!("quantize takes a MIDI clip, a track or, with no path, the whole song; nothing to quantize is at {at}"));
    }
    let (mut chosen, mut moved, mut replaced, mut changed) = (0, 0, 0, Vec::new());
    for (index, only) in scope {
        let owner = &mut project.tracks[index];
        if owner.audio {
            continue;
        }
        let mut touched = false;
        for (_, clip) in owner.clips.iter_mut().enumerate().filter(|(slot, clip)| clip.file.is_none() && only.is_none_or(|only| only == *slot)) {
            let (start, length, held) = (beats(clip.start), clip.beats(), clip.notes.clone());
            let takes = |place: usize, note: &Note| roll::shown(note, length) && filter.holds(place, f64::from(note.pitch), start + f64::from(note.start));
            let picked: Vec<Note> = held.iter().enumerate().filter(|(place, note)| takes(*place, note)).map(|(_, note)| *note).collect();
            chosen += picked.len();
            if let Some(snapped) = roll::quantize(clip, grid as f32, takes) {
                touched = true;
                moved += picked.iter().zip(&snapped).filter(|(was, now)| was != now).count();
                replaced += held.len().saturating_sub(clip.notes.len());
            }
        }
        if touched {
            changed.push(index);
        }
    }
    if chosen == 0 {
        return Err(format!("{at} has no notes{} to quantize", filter.said()));
    }
    let grid = beats_said(tidy(grid));
    if changed.is_empty() {
        let index = match steps {
            [_, track, ..] => track.parse::<usize>().unwrap_or(0),
            _ => 0,
        };
        return noted(project, index, format!("Quantized {at} to {grid}: every note{} sits on the grid already", filter.said()));
    }
    let gave = if replaced > 0 { format!(", and {} gave way where a moved note landed on its pitch", counted(replaced, "note")) } else { String::new() };
    let did = format!("Quantized {at} to {grid}: {moved} of {}{} moved onto the grid{gave}", counted(chosen, "note"), filter.said());
    let mut out = Vec::new();
    for index in changed {
        out.extend(noted(project, index, did.clone())?);
    }
    Ok(out)
}

fn noted(project: &Project, index: usize, did: String) -> Result<Vec<Edit>, String> {
    let sent = project.to_json().get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.get(index)).cloned().ok_or_else(|| format!("The project came back without tracks/{index}"))?;
    Ok(vec![Edit { steps: vec![String::from("tracks"), index.to_string()], sent, did: Some(Did::plain(did)), arranged: false, reread: true, said: None, shifts: Vec::new(), kept: Vec::new(), banded: Vec::new() }])
}

pub(super) fn flattened(app: &dyn tools::Host, document: &Json, steps: &[String]) -> Result<Vec<Edit>, String> {
    let at = path::joined(steps);
    let mut project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let (host, _) = rack_of(&project, steps).ok_or_else(|| {
        let track = if matches!(steps, [tracks, _] if tracks == "tracks") { "; the flatten tool turns a track into audio" } else { "" };
        format!("flatten takes a midi row like tracks/N/rack/R; {at} is not a rack row{track}")
    })?;
    let entries = path::locate(document, &steps[..steps.len() - 1]).and_then(Json::as_array).unwrap_or(&[]);
    let settled = |written: usize| (written < entries.len()).then(|| presets::settled(&project, host, entries, written)).flatten();
    let row = steps.last().and_then(|row| row.parse::<usize>().ok()).and_then(settled).ok_or_else(|| format!("No row at {at}: the rack has {}", counted(entries.len(), "row")))?;
    let kind = presets::kind_of(&project.rack(host)[row]).unwrap_or_default();
    let ducks = if kind == "sidechain" { "; the duck tool prints a sidechain row's duck, as its FLATTEN" } else { "" };
    let Host::Track(index) = host else {
        return Err(format!("{at} is a {kind} row; flatten takes a track's midi row{ducks}"));
    };
    if !project.rack(host)[row].is_midi() {
        return Err(format!("{at} is a {kind} row; flatten takes a midi row{ducks}"));
    }
    let marks = marks_of(document);
    let printed = |project: &Project, track: usize| {
        let clips = &project.tracks[track].clips;
        format!("{} printed over {}", counted(clips.iter().map(|clip| clip.notes.len()).sum(), "note"), counted(clips.len(), "clip"))
    };
    if let Some(reason) = flatten::refusal(&project, index, row) {
        let whole = if reason == flatten::CORES { "; the flatten tool still turns a whole track into audio, as FLATTEN in the app's header" } else { "" };
        return Err(format!("{at} can't be flattened: {reason}{whole}"));
    }
    let sent = app.sent(&project);
    let was = project.tracks[index].clone();
    match flatten::row(&mut project, index, row, &sent) {
        Flattened::Nothing => Err(format!("{at} has nothing to flatten")),
        Flattened::Printed => {
            let now = &project.tracks[index];
            let fed = (0..row).filter(|&above| was.rack[above] != now.rack[above]).count();
            let above = tally(fed, "midi row", " feeding it").map_or_else(String::new, |rows| format!(", and so are the {rows}, their forceKey off too"));
            let clips = if was.clips.len() == now.clips.len() { String::new() } else { format!(", {} before", was.clips.len()) };
            let mut did = format!("Flattened {at}: {}{clips}, its arp off, velocity 127 and transposeSemitones 0{above}", printed(&project, index));
            if let Some(lanes) = lanes_said(was.automation.curves.len() - now.automation.curves.len(), was.automation.lfos.len() - now.automation.lfos.len()) {
                did.push_str(&format!("; {lanes} on the midi rows printed dropped, the print holding what they did"));
            }
            if let Some(source) = was.follows {
                did.push_str(&format!("; follows {source} dropped, the print holding the notes it gave"));
            }
            edits(&project, document, Scope::Track(index), marks, marks, &Did::plain(did))
        }
        Flattened::Split { removed, copied, muted } => {
            let landed = index + 1;
            let mut did = format!("Flattened {at} onto a new track, tracks/{landed} {}: {}, {} moved there off tracks/{index}", project.tracks[landed].name, printed(&project, landed), counted(removed.count_ones() as usize, "row"));
            if muted {
                did.push_str("; no Core played this row, so the new track is muted and holds a stock Core");
            }
            if copied {
                did.push_str("; the effects below it are copied there");
            }
            if let Some(lanes) = aimed(&was.automation, |aim| aim == row) {
                did.push_str(&format!("; {lanes} on {at} dropped, the print holding what they did"));
            }
            let followers = project.tracks.iter().filter(|track| track.follows == Some(landed)).count();
            if let Some(tracks) = tally(followers, "track", &format!(" following tracks/{index} now follow tracks/{landed}, which sends the notes they followed")) {
                did.push_str(&format!("; {tracks}"));
            }
            edits(&project, document, Scope::Whole, marks, marks, &Did::plain(did)).map(|edits| shifting(edits, vec![Shift::Insert(landed)]))
        }
    }
}

fn named(places: &[String]) -> String {
    let more = if places.len() > MOST_MATCHED { format!(" and {} more", places.len() - MOST_MATCHED) } else { String::new() };
    format!("{}{more}", places[..places.len().min(MOST_MATCHED)].join(", "))
}

fn sorted_slot(document: &Json, track: usize, written: usize) -> Option<usize> {
    sorted_slots(document, track).get(written).copied().flatten()
}

fn clips_written(document: &Json, track: usize) -> &[Json] {
    document.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.get(track)).and_then(|owner| owner.get("clips")).and_then(Json::as_array).unwrap_or(&[])
}

fn clip_starts(entries: &[Json]) -> Vec<Option<i32>> {
    entries.iter().map(|entry| clip_from_json(entry).map(|clip| clip.start)).collect()
}

pub(super) fn first_at_start(entries: &[Json], written: usize) -> Option<(usize, i32)> {
    let starts = clip_starts(entries);
    let start = starts.get(written).copied().flatten()?;
    starts[..written].iter().position(|earlier| *earlier == Some(start)).map(|first| (first, start))
}

fn no_clip(document: &Json, track: usize, at: &str, held: usize) -> String {
    let doubled = at.parse::<usize>().ok().and_then(|written| first_at_start(clips_written(document, track), written));
    match doubled {
        Some((first, start)) => format!("No clip at tracks/{track}/clips/{at}: clip {first} holds beat {} first, and a track keeps one clip a start", tidy(beats(start))),
        None => format!("No clip at tracks/{track}/clips/{at}: the track has {}", counted(held, "clip")),
    }
}

pub(super) fn sorted_slots(document: &Json, track: usize) -> Vec<Option<usize>> {
    let starts = clip_starts(clips_written(document, track));
    let mut order: Vec<usize> = (0..starts.len()).filter(|index| starts[*index].is_some()).collect();
    order.sort_by_key(|index| starts[*index]);
    order.dedup_by_key(|index| starts[*index]);
    let mut slots = vec![None; starts.len()];
    for (slot, index) in order.into_iter().enumerate() {
        slots[index] = Some(slot);
    }
    slots
}

fn shifting(edits: Vec<Edit>, shifts: Vec<Shift>) -> Vec<Edit> {
    renumbering(edits, &[String::from("tracks")], shifts)
}

pub(super) fn reclipped(document: &Json, operation: impl FnOnce(&Json) -> Result<Vec<Edit>, String>) -> Result<Vec<Edit>, String> {
    let mut tagged = document.clone();
    if let Some(Json::Array(tracks)) = tagged.get_mut("tracks") {
        for (track, owner) in tracks.iter_mut().enumerate() {
            if let Some(clips) = owner.get_mut("clips").and_then(Json::as_array_mut) {
                clips.iter_mut().enumerate().for_each(|(index, clip)| tag(clip, track, index));
            }
        }
    }
    let mut edits = operation(&tagged)?;
    let held = document.get("tracks").and_then(Json::as_array).map_or(0, <[Json]>::len);
    let mut shifts = Vec::new();
    for edit in &mut edits {
        let moved: Vec<Shift> = edit.shifts.iter().filter(|shifted| shifted.list == ["tracks"]).map(|shifted| shifted.shift).collect();
        let owners: Vec<(Option<usize>, &mut Json)> = match (edit.steps.as_slice(), &mut edit.sent) {
            ([list], Json::Array(tracks)) if list == "tracks" => {
                let was = placed(held, &moved);
                tracks.iter_mut().enumerate().map(|(at, owner)| (was.get(at).copied().flatten(), owner)).collect()
            }
            ([list, track], owner) if list == "tracks" => track.parse().ok().map(|track| (Some(track), owner)).into_iter().collect(),
            _ => Vec::new(),
        };
        for (track, owner) in owners {
            let Some(clips) = owner.get_mut("clips").and_then(Json::as_array_mut) else {
                continue;
            };
            let tags: Vec<Option<(usize, usize)>> = clips.iter_mut().map(untag).collect();
            let Some(track) = track else {
                continue;
            };
            let before = clip_starts(clips_written(document, track));
            let mut own: Vec<Option<usize>> = tags.iter().map(|tag| tag.filter(|(from, _)| *from == track).map(|(_, index)| index)).collect();
            let starts: Vec<Option<i32>> = clips.iter().map(|clip| clip.get("startBeat").and_then(Json::as_f64).map(ticks)).collect();
            for (at, tag) in tags.iter().enumerate() {
                if tag.is_some_and(|(from, _)| from != track)
                    && let Some(old) = (0..before.len()).find(|&old| before[old].is_some() && before[old] == starts[at] && !own.contains(&Some(old)))
                {
                    own[at] = Some(old);
                }
            }
            let list = vec![String::from("tracks"), track.to_string(), String::from("clips")];
            shifts.extend(reshuffled(&origins(&own, &starts, &before), before.len()).into_iter().map(|shift| Shifted { list: list.clone(), shift }));
        }
    }
    if let Some(first) = edits.first_mut() {
        first.shifts.splice(0..0, shifts);
    }
    Ok(edits)
}

fn placed(held: usize, moved: &[Shift]) -> Vec<Option<usize>> {
    let mut order: Vec<Option<usize>> = (0..held).map(Some).collect();
    for shift in moved {
        match *shift {
            Shift::Insert(at) => order.insert(at.min(order.len()), None),
            Shift::Remove(gone) if gone < order.len() => {
                order.remove(gone);
            }
            Shift::Move(from, to) if from < order.len() => {
                let track = order.remove(from);
                order.insert(to.min(order.len()), track);
            }
            Shift::Remove(_) | Shift::Move(..) => {}
        }
    }
    order
}

fn tag(clip: &mut Json, track: usize, index: usize) {
    let own = clip.get("name").and_then(Json::as_str).unwrap_or_default();
    let tagged = Json::String(format!("{CLIP_TAG}{track}:{index}{CLIP_TAG}{own}"));
    clip.set("name", tagged);
}

fn untag(clip: &mut Json) -> Option<(usize, usize)> {
    let Json::Object(fields) = clip else {
        return None;
    };
    let at = fields.iter().position(|(key, _)| key == "name")?;
    let (tagged, own) = fields[at].1.as_str()?.strip_prefix(CLIP_TAG)?.split_once(CLIP_TAG)?;
    let (track, index) = tagged.split_once(':')?;
    let (track, index, own) = (track.parse().ok()?, index.parse().ok()?, String::from(own));
    if own.is_empty() {
        fields.remove(at);
    } else {
        fields[at].1 = Json::String(own);
    }
    Some((track, index))
}

fn origins(tags: &[Option<usize>], starts: &[Option<i32>], before: &[Option<i32>]) -> Vec<Option<usize>> {
    let mut pieces: Vec<Vec<usize>> = vec![Vec::new(); before.len()];
    for (at, old) in tags.iter().enumerate() {
        if let Some(pieces) = old.and_then(|old| pieces.get_mut(old)) {
            pieces.push(at);
        }
    }
    let mut origins = vec![None; tags.len()];
    for (old, found) in pieces.iter().enumerate() {
        let kept = found.iter().copied().find(|&at| before[old].is_some() && starts[at] == before[old]).or(found.first().copied());
        if let Some(at) = kept {
            origins[at] = Some(old);
        }
    }
    origins
}

pub(super) fn reshuffled(origins: &[Option<usize>], before: usize) -> Vec<Shift> {
    let mut stays = vec![false; before];
    for old in origins.iter().flatten() {
        stays[*old] = true;
    }
    let mut held: Vec<Option<usize>> = (0..before).map(Some).collect();
    let mut shifts = Vec::new();
    for gone in (0..before).rev().filter(|old| !stays[*old]) {
        held.remove(gone);
        shifts.push(Shift::Remove(gone));
    }
    for (at, origin) in origins.iter().enumerate() {
        if origin.is_none() {
            held.insert(at, None);
            shifts.push(Shift::Insert(at));
        } else if held.get(at) != Some(origin)
            && let Some(from) = held.iter().position(|kept| kept == origin)
        {
            let moved = held.remove(from);
            held.insert(at, moved);
            shifts.push(Shift::Move(from, at));
        }
    }
    shifts
}

pub(super) fn renumbering(mut edits: Vec<Edit>, list: &[String], shifts: Vec<Shift>) -> Vec<Edit> {
    if let Some(first) = edits.first_mut() {
        first.shifts = shifts.into_iter().map(|shift| Shifted { list: list.to_vec(), shift }).collect();
    }
    edits
}

fn sources_of(track: &Track) -> Vec<usize> {
    track.follows.into_iter().chain(wired(&track.rack)).collect()
}

fn wired(rack: &[Row]) -> impl Iterator<Item = usize> + '_ {
    rack.iter().filter_map(Row::effect).filter_map(|slot| slot.source()).map(|(track, _)| track)
}

fn sources(project: &Project) -> Vec<usize> {
    project.tracks.iter().flat_map(sources_of).chain(project.returns().flat_map(|ret| wired(&ret.rack))).collect()
}

fn edits(project: &Project, document: &Json, scope: Scope, before: Marks, after: Marks, did: &Did) -> Result<Vec<Edit>, String> {
    let json = project.to_json();
    let tracks = json.get("tracks").and_then(Json::as_array).ok_or("The project came back without its tracks")?;
    let mut out = Vec::new();
    match scope {
        Scope::Track(index) => out.push(edit(&["tracks", index.to_string().as_str()], tracks.get(index).cloned().ok_or_else(|| format!("The project came back without tracks/{index}"))?, did)),
        Scope::Whole => {
            out.push(edit(&["tracks"], Json::Array(tracks.to_vec()), did));
            for key in ["returns", "master"] {
                if document.get(key) != json.get(key) {
                    out.push(edit(&[key], json.get(key).cloned().unwrap_or(Json::Null), did));
                }
            }
        }
    }
    if after.playhead != before.playhead {
        out.push(edit(&["playheadBeat"], Json::Number(beats(after.playhead)), did));
    }
    match (before.looped, after.looped) {
        (Some(_), None) => out.extend([edit(&["loopStartBeat"], Json::Null, did), edit(&["loopEndBeat"], Json::Null, did)]),
        (Some((start, end)), Some((moved_start, moved_end))) => {
            if moved_start != start {
                out.push(edit(&["loopStartBeat"], Json::Number(beats(moved_start)), did));
            }
            if moved_end != end {
                out.push(edit(&["loopEndBeat"], Json::Number(beats(moved_end)), did));
            }
        }
        _ => {}
    }
    Ok(out)
}

fn edit(steps: &[&str], sent: Json, did: &Did) -> Edit {
    Edit { steps: steps.iter().map(|step| String::from(*step)).collect(), sent, did: Some(did.clone()), arranged: true, reread: true, said: None, shifts: Vec::new(), kept: Vec::new(), banded: Vec::new() }
}

pub(crate) fn counted(count: usize, noun: &str) -> String {
    if count == 1 { format!("1 {noun}") } else { format!("{count} {noun}s") }
}

fn tally(count: usize, noun: &str, tail: &str) -> Option<String> {
    (count > 0).then(|| format!("{}{tail}", counted(count, noun)))
}

fn marked(before: Marks, after: Marks) -> [Option<String>; 2] {
    let playhead = (after.playhead != before.playhead).then(|| String::from("the playhead moved"));
    let looped = (after.looped != before.looped).then(|| String::from(if after.looped.is_some() { "the loop moved" } else { "the loop removed" }));
    [playhead, looped]
}

pub(super) fn listed(parts: impl IntoIterator<Item = Option<String>>, none: &str) -> String {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    if parts.is_empty() { String::from(none) } else { parts.join(", ") }
}

fn beats_said(length: f64) -> String {
    if length == 1.0 { String::from("1 beat") } else { format!("{length} beats") }
}

fn copies_said(copies: i32) -> String {
    if copies == 1 { String::from("1 copy") } else { format!("{copies} copies") }
}

pub(super) fn bars(spans: &[(i32, i32)]) -> String {
    let ranges: Vec<(i32, i32)> = spans.iter().map(|&(start, end)| (start / TICKS_PER_BAR + 1, (end - 1) / TICKS_PER_BAR + 1)).collect();
    let said: Vec<String> = ranges.iter().map(|&(first, last)| if first == last { first.to_string() } else { format!("{first}–{last}") }).collect();
    let noun = if matches!(ranges.as_slice(), [(first, last)] if first == last) { "bar" } else { "bars" };
    match said.split_last() {
        Some((last, rest)) if rest.len() >= MOST_BARS => format!("{noun} {}, … and {last}", rest[..MOST_BARS - 1].join(", ")),
        Some((last, [])) => format!("{noun} {last}"),
        Some((last, rest)) => format!("{noun} {} and {last}", rest.join(", ")),
        None => String::from(noun),
    }
}
