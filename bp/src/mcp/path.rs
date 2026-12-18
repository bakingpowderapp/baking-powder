use super::{MOST_REPLY_BYTES, counted, picks};
use crate::project::{Row, TRACKS, is_track_id};
use crate::theory::pitch_class_name;
use sdk::json::{self, Json, tidy};
use sdk::schema::{EMPTY, TEXT};
use std::borrow::Cow;
use std::rc::Rc;

const FOLDED: &str = "folded ";
const AT: &str = " at ";
const IN: &str = " in ";
const MOST_DIFFERENCES: usize = 12;
const KEPT_WITHIN: f64 = 1e-4;
const SHORT: usize = 48;
const PASSING: [&str; 19] = ["waves", "projectPath", "projectName", "folders", "folderPrompt", "playing", "fuse", "endBeat", "latency", "selectedTrack", "selectedClips", "selectionStartBeat", "selectionEndBeat", "selectedTracks", "openRow", "openClip", "pickedNotes", "shownPitches", "shownBeats"];
pub(super) const MOVING: [&str; 3] = ["playheadBeat", "loopStartBeat", "loopEndBeat"];
const READ_ONLY: &str = "read only";
const STANDS_IN: &str = "in place of";
const END: &str = "end";
const FOLDS: [&str; 6] = ["notes", "clips", "rack", "curves", "lfos", "palette"];
const TRACK_LIST: &str = "tracks";
const REFERENCES: [&str; 2] = ["follows", "sourceTrack"];
const RACK: &str = "rack";
const RETURNS: &str = "returns";
const MASTER: &str = "master";
const LANES: [&str; 2] = ["curves", "lfos"];
const ROW: &str = "row";
const NUMBERS: &str = "numbers";
const NAMES: &str = "names";

pub(super) fn steps(path: &str) -> Vec<String> {
    path.split(['/', '.', '[', ']']).filter(|step| !step.is_empty()).map(String::from).collect()
}

pub(super) fn joined(steps: &[String]) -> String {
    steps.join("/")
}

pub(super) fn track_index(document: &Json, id: &str) -> Result<usize, String> {
    let tracks = document.get("tracks").and_then(Json::as_array).unwrap_or(&[]);
    tracks.iter().position(|track| track.get("id").and_then(Json::as_str) == Some(id)).ok_or_else(|| format!("No track has the id {id}; read gives each track's id, and tracks/0 names the first track by its index"))
}

pub(super) fn pinned(steps: &mut [String], document: &Json) -> Result<bool, String> {
    let [tracks, track, ..] = steps else {
        return Ok(false);
    };
    if tracks != "tracks" || track == END || track.parse::<usize>().is_ok() {
        return Ok(false);
    }
    *track = track_index(document, track)?.to_string();
    Ok(true)
}

pub(super) fn track_named(document: &Json, value: &Json) -> Option<Result<usize, String>> {
    let Json::String(at) = value else {
        return value.as_index(usize::MAX).map(Ok);
    };
    let mut steps = steps(at.trim());
    if let [id] = steps.as_slice()
        && id.parse::<usize>().is_err()
    {
        steps.insert(0, String::from("tracks"));
    }
    match pinned(&mut steps, document) {
        Err(why) => Some(Err(why)),
        Ok(_) => match steps.as_slice() {
            [tracks, track] if tracks == "tracks" => track.parse().ok().map(Ok),
            _ => None,
        },
    }
}

pub(super) fn ended(steps: &mut [String], document: &Json) {
    let mut here = Some(document);
    for step in steps.iter_mut() {
        if step == END && !matches!(here, Some(Json::Object(_))) {
            *step = here.and_then(Json::as_array).map_or(0, <[Json]>::len).to_string();
        }
        here = here.and_then(|json| locate(json, std::slice::from_ref(step)));
    }
}

pub(super) fn locate<'a>(json: &'a Json, steps: &[String]) -> Option<&'a Json> {
    steps.iter().try_fold(json, |here, step| match here {
        Json::Object(_) => here.get(step),
        Json::Array(items) => items.get(step.parse::<usize>().ok()?),
        _ => None,
    })
}

pub(super) fn locate_mut<'a>(json: &'a mut Json, steps: &[String]) -> Option<&'a mut Json> {
    steps.iter().try_fold(json, |here, step| match here {
        Json::Object(_) => here.get_mut(step),
        Json::Array(items) => items.get_mut(step.parse::<usize>().ok()?),
        _ => None,
    })
}

type Visit<'a> = dyn FnMut(&Json, Option<&str>, &[String]) -> bool + 'a;
type VisitMut<'a> = dyn FnMut(&mut Json, Option<&str>, &[String]) -> bool + 'a;

pub(super) fn walk(json: &Json, at: &mut Vec<String>, visit: &mut Visit) {
    walk_from(json, None, at, visit);
}

fn walk_from(json: &Json, key: Option<&str>, at: &mut Vec<String>, visit: &mut Visit) {
    if !visit(json, key, at) {
        return;
    }
    match json {
        Json::Object(fields) => {
            for (key, value) in fields {
                at.push(key.clone());
                walk_from(value, Some(key), at, visit);
                at.pop();
            }
        }
        Json::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                at.push(index.to_string());
                walk_from(item, None, at, visit);
                at.pop();
            }
        }
        _ => {}
    }
}

pub(super) fn walk_mut(json: &mut Json, at: &mut Vec<String>, visit: &mut VisitMut) {
    walk_mut_from(json, None, at, visit);
}

fn walk_mut_from(json: &mut Json, key: Option<&str>, at: &mut Vec<String>, visit: &mut VisitMut) {
    if !visit(json, key, at) {
        return;
    }
    match json {
        Json::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                at.push(key.clone());
                walk_mut_from(value, Some(key), at, visit);
                at.pop();
            }
        }
        Json::Array(items) => {
            for (index, item) in items.iter_mut().enumerate() {
                at.push(index.to_string());
                walk_mut_from(item, None, at, visit);
                at.pop();
            }
        }
        _ => {}
    }
}

pub(super) fn place(json: &mut Json, steps: &[String], value: Json) -> Result<(), String> {
    let mut walked: Vec<String> = Vec::new();
    place_from(json, steps, value, &mut walked)
}

fn place_from(json: &mut Json, steps: &[String], value: Json, walked: &mut Vec<String>) -> Result<(), String> {
    let Some((head, rest)) = steps.split_first() else {
        *json = value;
        return Ok(());
    };
    let here = || if walked.is_empty() { String::from("the document") } else { joined(walked) };
    match json {
        Json::Object(fields) => {
            let at = fields.iter().position(|(key, _)| key == head);
            if rest.is_empty() {
                match (at, value) {
                    (Some(at), Json::Null) => {
                        fields.remove(at);
                    }
                    (Some(at), value) => fields[at].1 = value,
                    (None, Json::Null) => {}
                    (None, value) => fields.push((head.clone(), value)),
                }
                return Ok(());
            }
            let at = at.ok_or_else(|| format!("{} has no {head}; its keys are {}", here(), keys(fields)))?;
            walked.push(head.clone());
            place_from(&mut fields[at].1, rest, value, walked)
        }
        Json::Array(items) => {
            let index = head.parse::<usize>().map_err(|_| format!("{} is a list of {}; use an index, not {head}", here(), items.len()))?;
            if rest.is_empty() {
                match value {
                    Json::Null if index < items.len() => {
                        items.remove(index);
                    }
                    Json::Null => {}
                    value if index < items.len() => items[index] = value,
                    value if index == items.len() => items.push(value),
                    _ => return Err(format!("{} holds {}; {} appends", here(), counted(items.len(), "item"), items.len())),
                }
                return Ok(());
            }
            let count = items.len();
            let item = items.get_mut(index).ok_or_else(|| format!("{} holds {}, none at {index}", here(), counted(count, "item")))?;
            walked.push(head.clone());
            place_from(item, rest, value, walked)
        }
        _ => Err(format!("{} is a value, not an object or a list", here())),
    }
}

pub(super) fn opened(document: &mut Json, steps: &[String], removing: bool, manual: &Json) -> Result<(), String> {
    for index in 0..steps.len().saturating_sub(1) {
        let (parent, key, next) = (&steps[..index], &steps[index], &steps[index + 1]);
        let absent = matches!(locate(document, parent), Some(Json::Object(fields)) if !fields.iter().any(|(known, _)| known == key));
        if absent && matches!(manual_at(manual, document, &steps[..=index]), Some(Some(_))) {
            let empty = if next.parse::<usize>().is_ok() { Json::Array(Vec::new()) } else { Json::Object(Vec::new()) };
            if place(document, &steps[..=index], empty).is_err() {
                return Ok(());
            }
        }
        if let Ok(at) = next.parse::<usize>() {
            filled(document, &steps[..=index], at, removing && index + 2 == steps.len(), manual)?;
        }
    }
    Ok(())
}

fn filled(document: &mut Json, list: &[String], at: usize, removing: bool, manual: &Json) -> Result<(), String> {
    let Some(Some(entry)) = manual_at(manual, document, list) else {
        return Ok(());
    };
    let Some(length) = list_length(entry) else {
        return Ok(());
    };
    let here = joined(list);
    let held = format!("{here} holds a set {}", counted(length, "item"));
    if at >= length {
        return Err(format!("{held}, {here}/0 to {here}/{}; none at {at}", length - 1));
    }
    let defaults = list_defaults(entry).unwrap_or_default();
    if removing {
        let instead = defaults.get(at).map_or_else(String::new, |item| format!("; write {} there to reset it", item.write_at(0)));
        return Err(format!("{held}, so null at {here}/{at} takes none away{instead}"));
    }
    if let Some(Json::Array(items)) = locate_mut(document, list) {
        let kept = items.len();
        items.extend(defaults.into_iter().skip(kept).take((at + 1).saturating_sub(kept)));
    }
    Ok(())
}

pub(super) fn defaulted<'a>(document: &'a Json, steps: &[String], manual: &Json) -> Cow<'a, Json> {
    if locate(document, steps).is_some() {
        return Cow::Borrowed(document);
    }
    let mut defaulted = document.clone();
    match opened(&mut defaulted, steps, false, manual) {
        Ok(()) => Cow::Owned(defaulted),
        Err(_) => Cow::Borrowed(document),
    }
}

fn list_length(entry: &Json) -> Option<usize> {
    match entry {
        Json::Array(shapes) => set_count(shapes.first()?.as_str()?),
        Json::String(line) => set_length(line),
        _ => None,
    }
}

fn list_defaults(entry: &Json) -> Option<Vec<Json>> {
    match entry {
        Json::Array(_) => list_length(entry).map(|length| vec![Json::Object(Vec::new()); length]),
        Json::String(line) => set_defaults(line),
        _ => None,
    }
}

fn set_count(about: &str) -> Option<usize> {
    let mut words = about.split_whitespace();
    let count = words.next()?.parse().ok()?;
    words.next().filter(|word| *word != "to").map(|_| count)
}

fn set_length(line: &str) -> Option<usize> {
    line.split_whitespace().nth(1).filter(|word| [NUMBERS, NAMES].contains(word)).and_then(|_| set_count(line))
}

pub(super) fn set_defaults(line: &str) -> Option<Vec<Json>> {
    let count = set_length(line)?;
    let named = line.split_whitespace().nth(1) == Some(NAMES);
    let said = line.split_once("default ")?.1.split([':', ';']).next()?;
    let item = |word: &str| if named { Some(Json::from(word.trim())) } else { word.trim().parse::<f64>().ok().map(Json::Number) };
    let defaults = said.split(',').map(item).collect::<Option<Vec<Json>>>()?;
    match defaults.as_slice() {
        [one] => Some(vec![one.clone(); count]),
        _ => (defaults.len() == count).then_some(defaults),
    }
}

fn keys(fields: &[(String, Json)]) -> String {
    fields.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>().join(", ")
}

pub(super) fn missing(json: &Json, steps: &[String]) -> String {
    let mut here = json;
    let mut walked = 0;
    while let Some(next) = steps.get(walked).and_then(|step| locate(here, std::slice::from_ref(step))) {
        here = next;
        walked += 1;
    }
    let at = if walked == 0 { String::from("the document") } else { joined(&steps[..walked]) };
    let what = match here {
        Json::Object(fields) => format!("its keys are {}", keys(fields)),
        Json::Array(items) => format!("it is a list of {}", items.len()),
        _ => String::from("it is a value"),
    };
    match steps.get(walked) {
        Some(step) => format!("{at} has nothing at {step}; {what}"),
        None => format!("{at} is there; {what}"),
    }
}

pub(super) fn fold(json: &mut Json, at: &str, source: Option<&str>, notes: bool, outline: bool) {
    walk_mut(json, &mut steps(at), &mut |value, key, at| match key.and_then(|key| folded(key, value, at, source, notes, outline)) {
        Some(line) => {
            *value = Json::String(line);
            false
        }
        None => true,
    });
}

pub(super) fn shown(json: Json, steps: &[String], source: Option<&str>, notes: bool, outline: bool) -> (Json, Option<usize>) {
    let at = joined(steps);
    let mut found = taken(json, steps);
    if outline || !notes {
        fold(&mut found, &at, source, !notes, outline);
    }
    if outline || notes {
        return (found, None);
    }
    let whole = found.write().len();
    if whole <= MOST_REPLY_BYTES {
        return (found, None);
    }
    fold(&mut found, &at, source, true, true);
    (found, Some(whole))
}

fn taken(json: Json, steps: &[String]) -> Json {
    steps.iter().fold(json, |here, step| match here {
        Json::Object(fields) => fields.into_iter().find(|(key, _)| key == step).map_or(Json::Null, |(_, value)| value),
        Json::Array(items) => step.parse::<usize>().ok().and_then(|index| items.into_iter().nth(index)).unwrap_or(Json::Null),
        _ => Json::Null,
    })
}

fn folded(key: &str, value: &Json, at: &[String], source: Option<&str>, notes: bool, outline: bool) -> Option<String> {
    let items = value.as_array().filter(|items| !items.is_empty())?;
    let (noun, detail) = match key {
        "notes" if notes => ("note", range_of(items)),
        "clips" if outline && notes => ("clip", span_of(items)),
        "rack" if outline => ("row", grouped(items)),
        "curves" if outline => ("curve", named(items, "param")),
        "lfos" if outline => ("lfo", named(items, "param")),
        "palette" if outline => ("column", String::new()),
        _ => return None,
    };
    let from = source.map_or_else(String::new, |file| format!("{IN}{file}"));
    Some(format!("{FOLDED}{}{detail}{AT}{}{from}", counted(items.len(), noun), joined(at)))
}

fn range_of(notes: &[Json]) -> String {
    let pitches = notes.iter().filter_map(|note| note.get("pitch")).filter_map(Json::as_i64);
    let (low, high) = pitches.fold((i64::MAX, i64::MIN), |(low, high), pitch| (low.min(pitch), high.max(pitch)));
    if low <= high { format!(", {} to {}", pitch_name(low), pitch_name(high)) } else { String::new() }
}

fn span_of(clips: &[Json]) -> String {
    let at = |clip: &Json, key: &str| clip.get(key).and_then(Json::as_f64);
    let (from, until) = clips.iter().filter_map(|clip| Some((at(clip, "startBeat")?, at(clip, "lengthBeats")?))).fold((f64::INFINITY, f64::NEG_INFINITY), |(from, until), (start, length)| (from.min(start), until.max(start + length)));
    if from <= until { format!(", beats {} to {}", tidy(from), tidy(until)) } else { String::new() }
}

fn grouped(items: &[Json]) -> String {
    let kind = |item: &Json| item.get("kind").and_then(Json::as_str).map(String::from);
    let mut names = Vec::new();
    let mut row = 0;
    while let Some(item) = items.get(row) {
        row += 1;
        let Some((chains, count)) = Row::from_json(item).and_then(|head| Some((head.chains()?, head.parallel()?.count()))) else {
            names.extend(kind(item));
            continue;
        };
        let bands: Vec<String> = chains.into_iter().take(count).enumerate().map(|(band, rows)| {
            let held: Vec<String> = items[row.min(items.len())..(row + rows).min(items.len())].iter().filter_map(kind).collect();
            row += rows;
            if held.is_empty() { format!("bands/{band} empty") } else { format!("bands/{band} {}", held.join(", ")) }
        }).collect();
        names.push(format!("{} ({})", kind(item).unwrap_or_default(), bands.join("; ")));
    }
    if names.is_empty() { String::new() } else { format!(", {}", names.join(", ")) }
}

fn named(items: &[Json], key: &str) -> String {
    let names: Vec<&str> = items.iter().filter_map(|item| item.get(key)).filter_map(Json::as_str).collect();
    if names.is_empty() { String::new() } else { format!(", {}", names.join(", ")) }
}

pub(super) fn fold_shapes(json: &mut Json) {
    match json {
        Json::Array(shapes) if shapes.len() > 2 && shapes[1..].iter().all(|shape| shape.get("kind").is_some()) => {
            let kinds: Vec<&str> = shapes[1..].iter().filter_map(|shape| shape.get("kind")).filter_map(Json::as_str).collect();
            let line = format!("{FOLDED}{} row shapes, {}; manual with row or a row's path gives one whole", kinds.len(), kinds.join(", "));
            shapes.truncate(1);
            shapes.push(Json::String(line));
        }
        Json::Array(items) => items.iter_mut().for_each(fold_shapes),
        Json::Object(fields) => fields.iter_mut().for_each(|(_, value)| fold_shapes(value)),
        _ => {}
    }
}

pub(super) fn unfold(json: &mut Json, key: Option<&str>, current: &Json, library: &dyn Fn(&str) -> Option<Rc<Json>>) -> Result<(), String> {
    let whole = match (&*json, key) {
        (Json::String(line), Some(key)) if line.starts_with(FOLDED) && FOLDS.contains(&key) => Some(unfolded(key, line, current, library)?),
        _ => None,
    };
    match (whole, json) {
        (Some(whole), json) => *json = whole,
        (None, Json::Object(fields)) => fields.iter_mut().try_for_each(|(key, value)| unfold(value, Some(key), current, library))?,
        (None, Json::Array(items)) => items.iter_mut().try_for_each(|item| unfold(item, None, current, library))?,
        (None, _) => {}
    }
    Ok(())
}

fn folded_path(line: &str) -> (&str, Option<&str>) {
    let path = line.split_once(AT).map_or("", |(_, path)| path);
    match path.split_once(IN) {
        Some((at, file)) => (at, Some(file)),
        None => (path, None),
    }
}

fn unfolded(key: &str, line: &str, current: &Json, library: &dyn Fn(&str) -> Option<Rc<Json>>) -> Result<Json, String> {
    let (at, file) = folded_path(line);
    if steps(at).last().is_none_or(|own| own != key) {
        return Err(format!("Folded line at {at} is not {key}; write it at its own key, or send the value itself"));
    }
    let fetched;
    let source = match file {
        Some(file) => {
            fetched = library(file).ok_or_else(|| format!("Folded line at {at}: {file} would not read; check it with library"))?;
            &*fetched
        }
        None => current,
    };
    let root = source.get("document").unwrap_or(source);
    let found = locate(root, &steps(at)).filter(|found| found.as_array().is_some()).ok_or_else(|| format!("Folded line at {at}: nothing is there now; read again"))?;
    let said = |line: &str| line.trim_start_matches(FOLDED).split(AT).next().unwrap_or_default().to_string();
    match folded(key, found, &steps(at), file, true, true) {
        Some(now) if now == line => Ok(found.clone()),
        Some(now) => Err(format!("Folded line at {at} was {}, now {}; read again or send the value", said(line), said(&now))),
        None => Err(format!("Folded line at {at} was {}, now nothing; send the value itself", said(line))),
    }
}

pub(super) fn manual_for<'a>(manual: &'a Json, document: &Json, steps: &[String]) -> Option<&'a Json> {
    let mut entry = manual;
    for (index, step) in steps.iter().enumerate() {
        entry = match entry {
            Json::Object(_) => entry.get(step)?,
            Json::Array(shapes) => {
                step.parse::<usize>().ok()?;
                locate(document, &steps[..=index]).and_then(|item| shape(entry, item)).or_else(|| shapes.get(1).filter(|_| shapes.len() == 2))?
            }
            _ => return None,
        };
    }
    Some(entry)
}

pub(super) fn pitch_name(pitch: i64) -> String {
    format!("{}{}", pitch_class_name(pitch.rem_euclid(12) as i32, false), pitch.div_euclid(12) - 1)
}

pub(super) fn differences<'a>(sent: &Json, kept: Option<&Json>, manual: Option<&Json>, at: &str, own: &dyn Fn(&str) -> Option<&'a Json>, out: &mut Vec<String>) {
    if out.len() >= MOST_DIFFERENCES {
        return;
    }
    let here = if at.is_empty() { "the document" } else { at };
    let said = || match own(at) {
        Some(Json::Object(_) | Json::Array(_)) => format!("sent {}", short(sent)),
        Some(own) => format!("sent {}", short(own)),
        None => format!("written {}", short(sent)),
    };
    let listed = |items: &[Json]| format!("{} {}", counted(items.len(), "item"), if own(at).is_some() { "sent" } else { "written" });
    let worded = || {
        let line = manual.and_then(Json::as_str);
        if let Some(offered) = line.and_then(|line| picks::refused(line, sent)) {
            return format!("; send one of {offered}");
        }
        match (sent, line) {
            (Json::Number(number), Some(line)) if line.starts_with(TEXT) => format!("; it is text, so send \"{}\"", json::number(*number)),
            _ => String::new(),
        }
    };
    match (sent, kept) {
        (Json::Null, _) => {}
        (Json::Object(fields), Some(Json::Object(_)) | None) if kept.is_some() || matches!(manual, Some(Json::Object(_))) => {
            for (key, value) in fields {
                let inner = if at.is_empty() { key.clone() } else { format!("{at}/{key}") };
                let line = manual.filter(|manual| matches!(manual, Json::Object(_))).map(|manual| manual.get(key));
                let about = line.flatten().and_then(Json::as_str);
                if about.is_some_and(|line| line.contains(READ_ONLY)) || (about.is_some_and(|line| line.contains(STANDS_IN)) && kept.is_some_and(|kept| kept.get(key).is_none())) {
                    continue;
                }
                match (kept.and_then(|kept| kept.get(key)), line) {
                    (None, Some(None)) => out.push(format!("{inner}: not a key here, so it does nothing")),
                    (landed, line) => differences(value, landed, line.flatten(), &inner, own, out),
                }
            }
        }
        (Json::Array(items), None) => match manual.and_then(Json::as_str).and_then(set_defaults) {
            Some(defaults) => differences(sent, Some(&Json::Array(defaults)), manual, at, own, out),
            None => {
                let mut inner = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    differences(item, None, item_manual(manual, item), &format!("{at}/{index}"), own, &mut inner);
                }
                if !inner.is_empty() {
                    out.push(format!("{here}: {}, none kept", listed(items)));
                }
            }
        },
        (Json::Array(items), Some(Json::Array(others))) => {
            if items.len() != others.len() {
                out.push(format!("{here}: {}, {} kept", listed(items), others.len()));
            }
            for (index, (item, other)) in items.iter().zip(others).enumerate() {
                differences(item, Some(other), item_manual(manual, other), &format!("{at}/{index}"), own, out);
            }
        }
        (_, None) => match manual.and_then(Json::as_str).map(default_of) {
            Some(Some(default)) if at_default(sent, default) => {}
            Some(Some(default)) => out.push(format!("{here}: {}, kept the default {default}{}", said(), worded())),
            Some(None) => out.push(format!("{here}: {}, not kept, so it takes its default", said())),
            None => out.push(format!("{here} not kept: unknown here, or its default")),
        },
        (Json::Number(a), Some(Json::Number(b))) if (a - b).abs() <= KEPT_WITHIN * a.abs().max(b.abs()).max(1.0) => {}
        (a, Some(b)) if a == b => {}
        (_, Some(b)) => out.push(format!("{here}: {}, kept {}{}", said(), short(b), worded())),
    }
}

pub(super) fn manual_at<'a>(manual: &'a Json, document: &Json, steps: &[String]) -> Option<Option<&'a Json>> {
    let mut entry = manual;
    for (index, step) in steps.iter().enumerate() {
        entry = match entry {
            Json::Object(_) => match entry.get(step) {
                Some(next) => next,
                None => return (index + 1 == steps.len()).then_some(None),
            },
            Json::Array(_) => shape(entry, locate(document, &steps[..=index])?)?,
            _ => return None,
        };
    }
    Some(Some(entry))
}

fn item_manual<'a>(manual: Option<&'a Json>, item: &Json) -> Option<&'a Json> {
    match manual? {
        list @ Json::Array(_) => shape(list, item),
        line @ Json::String(_) => Some(line),
        _ => None,
    }
}

pub(super) fn shape<'a>(list: &'a Json, item: &Json) -> Option<&'a Json> {
    let shapes = list.as_array()?.get(1..)?;
    if let [only] = shapes {
        return Some(only);
    }
    let kind = item.get("kind").and_then(Json::as_str)?;
    shapes.iter().find(|shape| shape.get("kind").and_then(Json::as_str) == Some(kind))
}

pub(super) fn default_of(line: &str) -> Option<&str> {
    line.split_once("default ").and_then(|(_, rest)| rest.split([':', ';', ',']).next()).map(str::trim)
}

fn at_default(sent: &Json, default: &str) -> bool {
    match sent {
        Json::Number(number) => default.parse::<f64>().is_ok_and(|default| (number - default).abs() <= 1e-9 * number.abs().max(default.abs()).max(1.0)),
        Json::Bool(flag) => flag.to_string() == default,
        Json::String(name) => name.eq_ignore_ascii_case(default) || (name.is_empty() && default == EMPTY),
        _ => false,
    }
}

pub(super) fn reached(changes: &[Change], at: &[String]) -> bool {
    changes.iter().any(|change| change.at.starts_with(at) || at.starts_with(&change.at))
}

pub(super) fn before<'a>(changes: &'a [Change], at: &[String]) -> Option<&'a Json> {
    changes.iter().find(|change| change.at == at).and_then(|change| change.before.as_ref())
}

pub(super) fn arps(json: &Json, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    walk(json, at, &mut |_, _, at| {
        let Some(index) = at.iter().position(|step| step == "arp").filter(|index| index.checked_sub(2).is_some_and(|rack| at[rack] == "rack")) else {
            return true;
        };
        if !out.iter().any(|known| known[..] == at[..=index]) {
            out.push(at[..=index].to_vec());
        }
        false
    });
}

pub(super) fn short(json: &Json) -> String {
    match json {
        Json::Object(fields) => format!("an object of {}", counted(fields.len(), "key")),
        Json::Array(items) => format!("a list of {}", items.len()),
        scalar => {
            let text = scalar.write_at(0);
            if text.chars().count() > SHORT { format!("{}…", text.chars().take(SHORT).collect::<String>()) } else { text }
        }
    }
}

pub(super) struct Change {
    pub(super) at: Vec<String>,
    pub(super) before: Option<Json>,
}

pub(super) fn changes(before: &Json, after: &Json) -> Vec<Change> {
    let mut out = Vec::new();
    changed(Some(before), Some(after), &mut Vec::new(), &mut out);
    out
}

pub(super) enum Was {
    Held(Option<Json>),
    Moved(String),
    Removed(String),
}

pub(super) struct Changed {
    pub(super) at: Vec<String>,
    pub(super) was: Was,
}

impl Changed {
    fn held(change: Change) -> Changed {
        Changed { at: change.at, was: Was::Held(change.before) }
    }

    pub(super) fn reaches(&self, at: &[String]) -> bool {
        match self.was {
            Was::Moved(_) => at.len() < self.at.len() && self.at.starts_with(at),
            Was::Held(_) | Was::Removed(_) => self.at.starts_with(at) || at.starts_with(&self.at),
        }
    }
}

pub(super) struct Compared {
    pub(super) changes: Vec<Changed>,
    places: Vec<Option<usize>>,
    racks: Vec<Racked>,
}

struct Racked {
    host: Vec<String>,
    then: Vec<String>,
    places: Vec<Option<usize>>,
}

impl Compared {
    fn moved_from(&self, track: usize) -> Option<usize> {
        self.places.get(track).copied().flatten().filter(|place| *place != track)
    }

    pub(super) fn aligned(&self, then: &Json) -> Json {
        aligned(then, &self.places)
    }

    pub(super) fn values(self) -> Vec<Change> {
        self.changes.into_iter().filter_map(|change| match change.was {
            Was::Held(before) => Some(Change { at: change.at, before }),
            Was::Moved(_) | Was::Removed(_) => None,
        }).collect()
    }

    pub(super) fn shifted(&self, steps: &[String]) -> Vec<Changed> {
        let mut out = Vec::new();
        if let [list, index, ..] = steps
            && let Some(place) = index.parse::<usize>().ok().filter(|_| list == TRACK_LIST).and_then(|track| self.moved_from(track))
        {
            out.push(Changed { at: steps[..2].to_vec(), was: Was::Moved(format!("{TRACK_LIST}/{place}")) });
        }
        for racked in &self.racks {
            let Some([rack, row, ..]) = steps.strip_prefix(&racked.host[..]) else {
                continue;
            };
            if let Some(place) = row.parse::<usize>().ok().filter(|_| rack == RACK).and_then(|row| racked.places.get(row).copied().flatten().filter(|place| *place != row)) {
                out.push(Changed { at: steps[..racked.host.len() + 2].to_vec(), was: Was::Moved(joined(&step(&step(&racked.then, RACK), place))) });
            }
        }
        out.retain(|shifted| !self.changes.iter().any(|change| change.at == shifted.at));
        out
    }

    pub(super) fn occupant(&self, at: &[String], next: &Json, current: &Json) -> Option<String> {
        let [list, track, ..] = at else {
            return None;
        };
        let (track, place) = self.held_then(track.parse().ok().filter(|_| list == TRACK_LIST)?, next, current)?;
        Some(moved_here(track, place.filter(|place| *place != track)?))
    }

    pub(super) fn pointed(&self, track: usize, next: &Json, current: &Json) -> Option<String> {
        match self.held_then(track, next, current)? {
            (track, None) => Some(format!("{TRACK_LIST}/{track}")),
            (track, Some(place)) if place != track => Some(moved_here(track, place)),
            _ => None,
        }
    }

    pub(super) fn seated(&self, at: &[String], next: &Json, current: &Json) -> Option<String> {
        let host = match at {
            [list, _, rack, _, ..] if (list == TRACK_LIST || list == RETURNS) && rack == RACK => 2,
            [master, rack, _, ..] if master == MASTER && rack == RACK => 1,
            _ => return None,
        };
        let row = at[host + 1].parse::<usize>().ok()?;
        let owner = locate(next, &at[..host])?;
        let id = rows_of(owner).get(row).and_then(id_of)?;
        let held = match at {
            [list, ..] if list == TRACK_LIST => vec![list.clone(), track_index(current, id_of(owner)?).ok()?.to_string()],
            _ => at[..host].to_vec(),
        };
        let racked = self.racks.iter().find(|racked| racked.host == held)?;
        let index = rows_of(locate(current, &held)?).iter().position(|kept| id_of(kept) == Some(id))?;
        let here = joined(&at[..host + 2]);
        match racked.places.get(index).copied().flatten() {
            None => Some(here),
            Some(place) if place != index => Some(format!("{here} (the row at {}/{RACK}/{place} then)", joined(&racked.then))),
            Some(_) => None,
        }
    }

    fn held_then(&self, track: usize, next: &Json, current: &Json) -> Option<(usize, Option<usize>)> {
        let id = tracks_of(next).get(track).and_then(id_of)?;
        let track = track_index(current, id).ok()?;
        Some((track, self.places.get(track).copied().flatten()))
    }
}

fn moved_here(track: usize, place: usize) -> String {
    format!("{TRACK_LIST}/{track} (the track at {TRACK_LIST}/{place} then)")
}

pub(super) fn folded_sources(json: &Json, key: Option<&str>, out: &mut Vec<Vec<String>>) {
    match json {
        Json::String(line) if line.starts_with(FOLDED) && key.is_some_and(|key| FOLDS.contains(&key)) => {
            if let (at, None) = folded_path(line) {
                out.push(steps(at));
            }
        }
        Json::Object(fields) => fields.iter().for_each(|(key, value)| folded_sources(value, Some(key), out)),
        Json::Array(items) => items.iter().for_each(|item| folded_sources(item, None, out)),
        _ => {}
    }
}

fn tracks_of(document: &Json) -> &[Json] {
    document.get(TRACK_LIST).and_then(Json::as_array).unwrap_or(&[])
}

fn id_of(item: &Json) -> Option<&str> {
    item.get("id").and_then(Json::as_str).filter(|id| is_track_id(id))
}

fn rows_of(host: &Json) -> &[Json] {
    host.get(RACK).and_then(Json::as_array).unwrap_or(&[])
}

fn step(at: &[String], next: impl ToString) -> Vec<String> {
    let mut stepped = at.to_vec();
    stepped.push(next.to_string());
    stepped
}

fn placed(old: &[Json], new: &[Json]) -> Vec<Option<usize>> {
    let mut places: Vec<Option<usize>> = Vec::with_capacity(new.len());
    for item in new {
        let place = id_of(item).and_then(|id| old.iter().position(|was| id_of(was) == Some(id))).filter(|place| !places.contains(&Some(*place)));
        places.push(place);
    }
    places
}

fn aligned(then: &Json, places: &[Option<usize>]) -> Json {
    let old = tracks_of(then);
    let tracks = places.iter().map(|place| place.and_then(|place| old.get(place)).cloned().unwrap_or(Json::Null)).collect();
    let mut aligned = then.clone();
    if let Some(list) = aligned.get_mut(TRACK_LIST) {
        *list = Json::Array(tracks);
    }
    aligned
}

pub(super) fn revised(then: &Json, now: &Json) -> Compared {
    let mut revised = compared(then, now);
    revised.changes.retain(|change| change.at.first().is_none_or(|step| !MOVING.contains(&step.as_str())));
    revised
}

pub(super) fn compared(then: &Json, now: &Json) -> Compared {
    let (old, new) = (tracks_of(then), tracks_of(now));
    let places = placed(old, new);
    let mut racks = Vec::new();
    let (Json::Object(before), Json::Object(after)) = (then, now) else {
        return Compared { changes: changes(then, now).into_iter().map(Changed::held).collect(), places, racks };
    };
    let mut out = Vec::new();
    let added = after.iter().filter(|(key, _)| !before.iter().any(|(known, _)| known == key));
    for (key, _) in before.iter().chain(added).filter(|(key, _)| !PASSING.contains(&key.as_str())) {
        let at = [key.clone()];
        match (then.get(key), now.get(key)) {
            (Some(Json::Array(_)), Some(Json::Array(_))) if key == TRACK_LIST => paired(old, new, &places, &at, &at, &mut out, &mut |was, is, at, then, out| hosted(was, is, at, then, out, &mut racks)),
            (Some(Json::Array(was)), Some(Json::Array(is))) if key == RETURNS && was.len() == is.len() => {
                for (index, (was, is)) in was.iter().zip(is).enumerate() {
                    let at = step(&at, index);
                    hosted(was, is, &at, &at, &mut out, &mut racks);
                }
            }
            (Some(was), Some(is)) if key == MASTER => hosted(was, is, &at, &at, &mut out, &mut racks),
            (was, is) => held(was, is, &at, &mut out),
        }
    }
    Compared { changes: out, places, racks }
}

fn held(was: Option<&Json>, is: Option<&Json>, at: &[String], out: &mut Vec<Changed>) {
    let mut held = Vec::new();
    changed(was, is, &mut at.to_vec(), &mut held);
    out.extend(held.into_iter().map(Changed::held));
}

type Each<'a> = dyn FnMut(&Json, &Json, &[String], &[String], &mut Vec<Changed>) + 'a;

fn paired(old: &[Json], new: &[Json], places: &[Option<usize>], list: &[String], then: &[String], out: &mut Vec<Changed>, each: &mut Each) {
    let stayed = stayed(places);
    for (index, (item, place)) in new.iter().zip(places).enumerate() {
        let at = step(list, index);
        let Some(place) = *place else {
            out.push(Changed { at, was: Was::Held(None) });
            continue;
        };
        let was = step(then, place);
        if !stayed.contains(&index) {
            out.push(Changed { at: at.clone(), was: Was::Moved(joined(&was)) });
        }
        each(&old[place], item, &at, &was, out);
    }
    for (place, item) in old.iter().enumerate().filter(|(place, _)| !places.contains(&Some(*place))) {
        let named = id_of(item).map_or_else(|| place.to_string(), String::from);
        out.push(Changed { at: step(list, named), was: Was::Removed(joined(&step(then, place))) });
    }
}

fn hosted(was: &Json, is: &Json, at: &[String], then: &[String], out: &mut Vec<Changed>, racks: &mut Vec<Racked>) {
    let (Json::Object(before), Json::Object(after)) = (was, is) else {
        return held(Some(was), Some(is), at, out);
    };
    let (rows, kept) = (rows_of(was), rows_of(is));
    let places = placed(rows, kept);
    let added = after.iter().filter(|(key, _)| !before.iter().any(|(known, _)| known == key));
    for (key, _) in before.iter().chain(added) {
        let (here, there) = (step(at, key), step(then, key));
        match (was.get(key), is.get(key)) {
            (Some(Json::Array(_)), Some(Json::Array(_))) if key == RACK => paired(rows, kept, &places, &here, &there, out, &mut |was, is, at, _, out| held(Some(was), Some(is), at, out)),
            (Some(lanes), now) if LANES.contains(&key.as_str()) => held(Some(&renumbered(lanes, rows, kept)), now, &here, out),
            (old, new) => held(old, new, &here, out),
        }
    }
    racks.push(Racked { host: at.to_vec(), then: then.to_vec(), places });
}

fn renumbered(lanes: &Json, rows: &[Json], kept: &[Json]) -> Json {
    let mut lanes = lanes.clone();
    for lane in lanes_mut(&mut lanes) {
        if let Some(row) = lane.as_index(rows.len()).and_then(|row| id_of(&rows[row])).and_then(|id| kept.iter().position(|row| id_of(row) == Some(id))) {
            *lane = Json::Number(row as f64);
        }
    }
    lanes
}

fn lanes_mut(lanes: &mut Json) -> Vec<&mut Json> {
    let Json::Array(items) = lanes else {
        return Vec::new();
    };
    items.iter_mut().filter_map(|item| item.get_mut(ROW)).collect()
}

#[derive(Clone, Copy)]
struct Chain {
    length: usize,
    kept: usize,
    earlier: Option<usize>,
}

fn stayed(places: &[Option<usize>]) -> Vec<usize> {
    let mut chains: Vec<Option<Chain>> = Vec::with_capacity(places.len());
    for (index, place) in places.iter().enumerate() {
        let Some(place) = *place else {
            chains.push(None);
            continue;
        };
        let own = usize::from(place == index);
        let longest = (0..index).filter(|&earlier| places[earlier].is_some_and(|was| was < place)).filter_map(|earlier| chains[earlier].map(|chain| (chain.length, chain.kept, earlier))).max();
        chains.push(Some(match longest {
            Some((length, kept, earlier)) => Chain { length: length + 1, kept: kept + own, earlier: Some(earlier) },
            None => Chain { length: 1, kept: own, earlier: None },
        }));
    }
    let mut at = chains.iter().enumerate().filter_map(|(index, chain)| chain.map(|chain| (chain.length, chain.kept, index))).max().map(|(_, _, index)| index);
    let mut out = Vec::new();
    while let Some(index) = at {
        out.push(index);
        at = chains[index].and_then(|chain| chain.earlier);
    }
    out
}

fn changed(before: Option<&Json>, after: Option<&Json>, at: &mut Vec<String>, out: &mut Vec<Change>) {
    match (before, after) {
        (Some(Json::Object(old)), Some(Json::Object(new))) => {
            let root = at.is_empty();
            let added = new.iter().filter(|(key, _)| !old.iter().any(|(known, _)| known == key));
            for (key, _) in old.iter().chain(added).filter(|(key, _)| !(root && PASSING.contains(&key.as_str()))) {
                at.push(key.clone());
                changed(before.and_then(|json| json.get(key)), after.and_then(|json| json.get(key)), at, out);
                at.pop();
            }
        }
        (Some(Json::Array(old)), Some(Json::Array(new))) if old.len() == new.len() => {
            for (index, (old, new)) in old.iter().zip(new).enumerate() {
                at.push(index.to_string());
                changed(Some(old), Some(new), at, out);
                at.pop();
            }
        }
        (Some(Json::Number(old)), Some(Json::Number(new))) if tidy(*old) == tidy(*new) => {}
        (old, new) if old == new => {}
        (old, _) => out.push(Change { at: at.clone(), before: old.cloned() }),
    }
}

pub(super) fn lost(from: &Json, to: &Json, other: &Json, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    let held = |list: &[Json], item: &Json| list.iter().any(|known| alike(known, item));
    match (from, to) {
        _ if alike(from, to) => {}
        (Json::Object(_) | Json::Null, Json::Object(_) | Json::Null) => {
            let keys = |json: &Json| -> Vec<String> {
                match json {
                    Json::Object(fields) => fields.iter().map(|(key, _)| key.clone()).collect(),
                    _ => Vec::new(),
                }
            };
            let mut all = keys(from);
            all.extend(keys(to).into_iter().filter(|key| from.get(key).is_none()));
            for key in all {
                at.push(key.clone());
                lost(part(from, &key), part(to, &key), part(other, &key), at, out);
                at.pop();
            }
        }
        (Json::Array(_) | Json::Null, Json::Array(_) | Json::Null) => {
            let (old, new, kept) = (from.as_array().unwrap_or(&[]), to.as_array().unwrap_or(&[]), other.as_array().unwrap_or(&[]));
            let mut left: Vec<&Json> = new.iter().collect();
            let gone: Vec<usize> = (0..old.len()).filter(|&index| left.iter().position(|item| alike(&old[index], item)).map(|found| left.remove(found)).is_none()).collect();
            for index in gone {
                at.push(index.to_string());
                match left.iter().position(|item| kin(&old[index], item)) {
                    Some(found) => lost(&old[index], left.remove(found), kept.iter().find(|item| kin(item, &old[index])).or(kept.get(index)).unwrap_or(&Json::Null), at, out),
                    None if !held(kept, &old[index]) => out.push(at.clone()),
                    None => {}
                }
                at.pop();
            }
            if left.iter().any(|added| held(kept, added) && !held(old, added)) {
                out.push(at.clone());
            }
        }
        _ if !alike(from, other) => out.push(at.clone()),
        _ => {}
    }
}

fn part<'a>(json: &'a Json, key: &str) -> &'a Json {
    json.get(key).unwrap_or(&Json::Null)
}

fn kin(a: &Json, b: &Json) -> bool {
    let plain = |fields: &[(String, Json)]| Json::Object(fields.iter().filter(|(_, value)| !matches!(value, Json::Object(_) | Json::Array(_))).cloned().collect());
    matches!((a, b), (Json::Object(old), Json::Object(new)) if alike(&plain(old), &plain(new)))
}

fn alike(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Object(old), Json::Object(new)) => old.len() == new.len() && old.iter().all(|(key, value)| b.get(key).is_some_and(|other| alike(value, other))),
        (Json::Array(old), Json::Array(new)) => old.len() == new.len() && old.iter().zip(new).all(|(was, now)| alike(was, now)),
        (Json::Number(old), Json::Number(new)) => tidy(*old) == tidy(*new),
        _ => a == b,
    }
}

fn holder(at: &[String]) -> &[String] {
    if let [.., list, index] = at
        && (list == RACK || list == TRACK_LIST)
        && index.parse::<usize>().is_ok()
    {
        return at;
    }
    at[..at.len().saturating_sub(1)].iter().rposition(|step| step.parse::<usize>().is_ok()).map_or(at, |index| &at[..=index])
}

pub(super) fn reverted(current: &Json, after: &Json, recorded: &[Change]) -> Result<Json, String> {
    let mut before = after.clone();
    for change in recorded {
        place(&mut before, &change.at, change.before.clone().unwrap_or(Json::Null))?;
    }
    let (before, after, now) = (referenced(&before), referenced(after), referenced(current));
    let (old, new, held) = (tracks_of(&before), tracks_of(&after), tracks_of(&now));
    let then = racked(&aligned(&after, &placed(new, held)), &now);
    let mut next = now.clone();
    let (mut stale, mut gone_tracks, mut gone_rows) = (Vec::new(), Vec::new(), Vec::new());
    for change in changes(&racked(&aligned(&before, &placed(old, held)), &now), &then) {
        let kept = holder(&change.at);
        if locate(&now, kept) != locate(&then, kept) {
            stale.push(joined(kept));
            continue;
        }
        match change.at.as_slice() {
            [.., list, _] if (list == TRACK_LIST || list == RACK) && matches!(change.before, None | Some(Json::Null)) => {
                let gone = if list == TRACK_LIST { &mut gone_tracks } else { &mut gone_rows };
                gone.extend(locate(&then, &change.at).and_then(id_of).map(String::from));
            }
            _ => place(&mut next, &change.at, change.before.unwrap_or(Json::Null))?,
        }
    }
    let lost = |id: &str| !held.iter().any(|track| id_of(track) == Some(id));
    for (track, id) in old.iter().filter_map(|track| Some((track, id_of(track)?))).filter(|(_, id)| lost(id)) {
        if new.iter().find(|later| id_of(later) == Some(id)).is_some_and(|later| !alike(track, later)) {
            stale.push(format!("{TRACK_LIST}/{id} (removed)"));
        }
    }
    for (key, at, owner) in hosts(&now) {
        let (Some(was), Some(is)) = (host(&before, &key), host(&after, &key)) else {
            continue;
        };
        let (rows, kept) = (rows_of(was), rows_of(is));
        if !alike(&Json::Array(rows.to_vec()), &Json::Array(kept.to_vec())) && rows.iter().chain(kept).any(|row| id_of(row).is_none()) {
            stale.push(format!("{} (a row without an id)", joined(&step(&at, RACK))));
        }
        for (row, id) in rows.iter().filter_map(|row| Some((row, id_of(row)?))).filter(|(_, id)| !rows_of(owner).iter().any(|held| id_of(held) == Some(id))) {
            if kept.iter().find(|later| id_of(later) == Some(id)).is_some_and(|later| !alike(row, later)) {
                stale.push(format!("{}/{id} (removed)", joined(&step(&at, RACK))));
            }
        }
    }
    stale.dedup();
    if !stale.is_empty() {
        return Err(format!("{} changed since; read and write instead of undoing", stale.join(", ")));
    }
    each_host(&mut next, &mut |key, owner| {
        if let (Some(was), Some(is)) = (host(&before, key), host(&after, key))
            && let Some(Json::Array(rows)) = owner.get_mut(RACK)
        {
            *rows = restored(rows_of(was), rows_of(is), rows, &gone_rows);
        }
    });
    let tracks = restored(old, new, tracks_of(&next), &gone_tracks);
    if tracks.len() > TRACKS {
        let returning: Vec<String> = old.iter().filter_map(|track| Some((track, id_of(track)?))).filter(|(_, id)| new.iter().all(|later| id_of(later) != Some(id))).map(|(track, id)| named_track(id, track)).collect();
        return Err(format!("{} would return, making {} tracks, and a song holds {TRACKS} at most; remove a track first, or read and write instead of undoing", returning.join(", "), tracks.len()));
    }
    if let Some(list) = next.get_mut(TRACK_LIST) {
        *list = Json::Array(tracks);
    }
    let unmet = [unnamed(&next, &now), unaimed(&next, &now)].concat();
    if !unmet.is_empty() {
        return Err(format!("{} changed since; read and write instead of undoing", unmet.join(", ")));
    }
    indexed(&mut next);
    Ok(next)
}

fn restored(old: &[Json], new: &[Json], merged: &[Json], gone: &[String]) -> Vec<Json> {
    let places = placed(old, new);
    let stayed = stayed(&places);
    let moved: Vec<&str> = new.iter().enumerate().filter(|(index, _)| places[*index].is_some() && !stayed.contains(index)).filter_map(|(_, item)| id_of(item)).collect();
    let mut items: Vec<Json> = merged.iter().filter(|item| id_of(item).is_none_or(|id| !moved.contains(&id) && !gone.iter().any(|known| known == id))).cloned().collect();
    for (place, item) in old.iter().enumerate() {
        let Some(id) = id_of(item) else {
            continue;
        };
        let back = if moved.contains(&id) { merged.iter().find(|kept| id_of(kept) == Some(id)) } else { new.iter().all(|later| id_of(later) != Some(id)).then_some(item) };
        let Some(back) = back else {
            continue;
        };
        let at = |id: Option<&str>| items.iter().position(|kept| id.is_some() && id_of(kept) == id);
        let above = old[..place].iter().rev().find_map(|earlier| at(id_of(earlier))).map(|index| index + 1);
        let below = || old[place + 1..].iter().find_map(|later| at(id_of(later)));
        let index = above.or_else(below).unwrap_or(items.len());
        items.insert(index, back.clone());
    }
    items
}

fn unaimed(next: &Json, now: &Json) -> Vec<String> {
    let mut out = Vec::new();
    for (key, at, owner) in hosts(next) {
        let held = host(now, &key).map_or(&[][..], rows_of);
        for list in LANES {
            for (index, lane) in owner.get(list).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
                let Some(id) = lane.get(ROW).and_then(Json::as_str).filter(|id| !rows_of(owner).iter().any(|row| id_of(row) == Some(id))) else {
                    continue;
                };
                let at = held_at(&at, next, now);
                out.push(if held.iter().any(|row| id_of(row) == Some(id)) { joined(&step(&step(&at, list), index)) } else { format!("{}/{id} (removed)", joined(&step(&at, RACK))) });
            }
        }
    }
    out.dedup();
    out
}

fn unnamed(next: &Json, now: &Json) -> Vec<String> {
    let tracks: Vec<&str> = tracks_of(next).iter().filter_map(id_of).collect();
    let mut found = Vec::new();
    dangling(next, &|id| !tracks.contains(&id), &mut found);
    let mut out = Vec::new();
    for (at, id) in found {
        let named = if tracks_of(now).iter().any(|track| id_of(track) == Some(&id)) { joined(&held_at(&at, next, now)) } else { format!("{TRACK_LIST}/{id} (removed)") };
        if !out.contains(&named) {
            out.push(named);
        }
    }
    out
}

fn dangling(json: &Json, missing: &dyn Fn(&str) -> bool, out: &mut Vec<(Vec<String>, String)>) {
    walk(json, &mut Vec::new(), &mut |value, key, at| match value.as_str() {
        Some(id) if key.is_some_and(|key| REFERENCES.contains(&key)) => {
            if missing(id) {
                out.push((at.to_vec(), String::from(id)));
            }
            false
        }
        _ => true,
    });
}

fn held_at(at: &[String], next: &Json, now: &Json) -> Vec<String> {
    let mut held = at.to_vec();
    let hosted = match at {
        [tracks, index, ..] if tracks == TRACK_LIST => {
            let id = index.parse::<usize>().ok().and_then(|index| tracks_of(next).get(index)).and_then(id_of);
            if let Some(index) = id.and_then(|id| tracks_of(now).iter().position(|track| id_of(track) == Some(id))) {
                held[1] = index.to_string();
            }
            2
        }
        [returns, _, ..] if returns == RETURNS => 2,
        [master, ..] if master == MASTER => 1,
        _ => return held,
    };
    if let [rack, row, ..] = &at[hosted..]
        && rack == RACK
        && let (Some(was), Some(is)) = (locate(next, &at[..hosted]), locate(now, &held[..hosted]))
        && let Some(id) = row.parse::<usize>().ok().and_then(|row| rows_of(was).get(row)).and_then(id_of)
        && let Some(index) = rows_of(is).iter().position(|kept| id_of(kept) == Some(id))
    {
        held[hosted + 1] = index.to_string();
    }
    held
}

fn hosts(document: &Json) -> Vec<(String, Vec<String>, &Json)> {
    let mut out = Vec::new();
    for (index, track) in tracks_of(document).iter().enumerate() {
        if let Some(id) = id_of(track) {
            out.push((String::from(id), vec![String::from(TRACK_LIST), index.to_string()], track));
        }
    }
    for (index, owner) in document.get(RETURNS).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
        out.push((format!("{RETURNS}/{index}"), vec![String::from(RETURNS), index.to_string()], owner));
    }
    if let Some(master) = document.get(MASTER) {
        out.push((String::from(MASTER), vec![String::from(MASTER)], master));
    }
    out
}

fn each_host(document: &mut Json, each: &mut dyn FnMut(&str, &mut Json)) {
    let found: Vec<(String, Vec<String>)> = hosts(document).into_iter().map(|(key, at, _)| (key, at)).collect();
    for (key, at) in found {
        if let Some(owner) = locate_mut(document, &at) {
            each(&key, owner);
        }
    }
}

fn host<'a>(document: &'a Json, key: &str) -> Option<&'a Json> {
    hosts(document).into_iter().find(|(known, ..)| known == key).map(|(.., owner)| owner)
}

fn racked(document: &Json, now: &Json) -> Json {
    let order: Vec<(String, Vec<Option<String>>)> = hosts(now).into_iter().map(|(key, _, owner)| (key, ids_of(rows_of(owner)))).collect();
    let mut racked = document.clone();
    each_host(&mut racked, &mut |key, owner| {
        if let Some((_, ids)) = order.iter().find(|(known, _)| known == key)
            && let Some(Json::Array(rows)) = owner.get_mut(RACK)
        {
            let held = std::mem::take(rows);
            *rows = ids.iter().map(|id| id.as_deref().and_then(|id| held.iter().find(|row| id_of(row) == Some(id))).cloned().unwrap_or(Json::Null)).collect();
        }
    });
    racked
}

fn named_track(id: &str, track: &Json) -> String {
    match track.get("name").and_then(Json::as_str).map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => format!("{TRACK_LIST}/{id} {name}"),
        None => format!("{TRACK_LIST}/{id}"),
    }
}

type Label<'a> = dyn Fn(&Json, &[Option<String>]) -> Option<Json> + 'a;

fn referenced(document: &Json) -> Json {
    let id = |value: &Json, ids: &[Option<String>]| value.as_index(ids.len()).and_then(|index| ids[index].clone()).map(Json::String);
    let mut named = document.clone();
    relabelled(&mut named, &id, &id);
    named
}

fn indexed(document: &mut Json) {
    let index = |id: &str, ids: &[Option<String>]| ids.iter().position(|known| known.as_deref() == Some(id)).map(|index| Json::Number(index as f64));
    relabelled(document, &|value, ids| value.as_str().map(|id| index(id, ids).unwrap_or(Json::Null)), &|value, rows| value.as_str().and_then(|id| index(id, rows)));
}

fn relabelled(document: &mut Json, track: &Label, row: &Label) {
    let ids = ids_of(tracks_of(document));
    walk_mut(document, &mut Vec::new(), &mut |value, key, _| match key.filter(|key| REFERENCES.contains(key)).and_then(|_| track(value, &ids)) {
        Some(label) => {
            *value = label;
            false
        }
        None => true,
    });
    each_host(document, &mut |_, owner| {
        let rows = ids_of(rows_of(owner));
        for list in LANES {
            for lane in owner.get_mut(list).map_or_else(Vec::new, lanes_mut) {
                if let Some(label) = row(lane, &rows) {
                    *lane = label;
                }
            }
        }
    });
}

fn ids_of(items: &[Json]) -> Vec<Option<String>> {
    items.iter().map(|item| id_of(item).map(String::from)).collect()
}
