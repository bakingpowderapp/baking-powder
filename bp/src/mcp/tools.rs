use super::{BOUNCE, DUCK, EXPORT, FLATTEN_TOOL, HEADROOM, LIBRARY, LISTEN, MOST_REPLY_BYTES, PURGE, SWELL, Reply, Shelf, bands, catalogue, counted, harmony, hold, library, notes, object, path, write};
use super::catalogue::REVERSE_WAVE;
use super::duck::duck_row;
use crate::browser::{self, Kind};
use crate::flatten::Sent;
use sdk::json::{self, Json};
use sdk::schema::{EMPTY, TEXT};
use crate::project::{Clip, DEFAULT_BPM, File, Host as Owner, Keeping, Project, Rebanded, Row, SEND_COUNT, warp};
use crate::wav::Wave;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub struct Bounces {
    pub render: bool,
    pub waves: Vec<Arc<Wave>>,
    pub named: Vec<String>,
}

pub struct WaveRead {
    pub file: String,
    pub seconds: f64,
    pub wave: Wave,
}

pub trait Host {
    fn document(&self) -> Json;
    fn manual(&self) -> Json;
    fn adopt(&mut self, document: &Json) -> Result<(), String>;
    fn follow(&mut self, _shifts: &[write::Shift]) {}
    fn rebanded(&mut self, _moved: &[(Owner, usize, Rebanded)]) {}
    fn connected(&mut self, client: String);
    fn import(&mut self, path: &str) -> Result<Json, String>;
    fn import_upload(&mut self, handle: &str) -> Result<(String, Json), String>;
    fn read_import(&self, asked: &str, upload: bool) -> Result<WaveRead, String>;
    fn keep_import(&mut self, asked: &str, upload: bool, read: WaveRead) -> Json;
    fn upload_waiting(&self, handle: &str) -> Result<(), String>;
    fn base(&self) -> String;
    fn play_from(&mut self, beat: Option<f64>, until: Option<f64>) -> Result<String, String>;
    fn stop_playing(&mut self) -> String;
    fn step_back(&mut self) -> Option<String>;
    fn step_forward(&mut self) -> Option<String>;
    fn shelves(&self) -> Vec<Shelf>;
    fn relist(&mut self, folder: String);
    fn trash(&mut self, path: String);
    fn relocate(&mut self, from: String, to: String);
    fn hearts(&self) -> Vec<String>;
    fn heart(&mut self, path: String, on: bool) -> bool;
    fn revisions(&mut self) -> &mut write::Revisions;
    fn project_path(&self) -> Option<String>;
    fn save(&mut self, path: String) -> String;
    fn save_copy(&mut self, to: Sink) -> String;
    fn keep(&mut self, to: Sink, text: String) -> String;
    fn render(&mut self, to: Sink, mixdown: &Mixdown) -> Result<String, String>;
    fn swell(&mut self, clip: Option<(usize, usize)>) -> Result<String, String>;
    fn flatten(&mut self, tracks: Option<Vec<usize>>) -> Result<String, String>;
    fn purge(&mut self) -> Result<String, String>;
    fn bounce(&mut self) -> Result<String, String>;
    fn duck(&mut self, row: Option<(Owner, usize)>) -> Result<String, String>;
    fn reverse(&mut self, track: usize, clip: usize) -> Result<String, String>;
    fn export_midi(&mut self, parts: &[(String, Vec<Json>)], bpm: Option<f64>, span: Option<(f64, f64)>, to: Sink) -> Result<String, String>;
    fn ask_folder(&mut self, at: Option<String>) -> String;
    fn sampled(&self, steps: &[String], beats: &[f64]) -> Result<Vec<f64>, String>;
    fn sent(&self, project: &Project) -> Sent;
    fn fresh_rows(&self, kind: &str) -> Vec<Row>;
    fn bounce_join(&self, parts: &[Clip], span: (i32, i32), bpm: f64, bounces: &mut Bounces) -> Result<File, String>;
    fn bounce_clip(&self, clip: &Clip, bpm: f64, bounces: &mut Bounces) -> Result<Option<File>, String>;
    fn keep_wave(&mut self, wave: Arc<Wave>);
    fn waves(&self, names: &[String]) -> Vec<Json>;
    fn alike(&self, _clips: &[Clip], _like: usize) -> Vec<usize> {
        Vec::new()
    }
    fn heard_until(&self, _clip: &Clip) -> Option<f64> {
        None
    }
    fn export_clip(&mut self, track: usize, clip: usize, _span: Option<(f64, f64)>, _pcm: bool, _to: Sink) -> Result<String, String> {
        Err(format!("tracks/{track}/clips/{clip} cannot be written as a wave here"))
    }
}

const MOST_SPANS: usize = 64;
const MOST_CHANGES: usize = 64;
const MOST_HIDDEN: usize = 12;
const FINE_PER_BEAT: f64 = 256.0;
const MOST_FINE: f64 = 65536.0;
const SAMPLES: usize = 32;
const EXACT_BELOW: f64 = (1u64 << f64::MANTISSA_DIGITS) as f64;

pub(super) fn text_arg<'a>(args: &'a Json, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Json::as_str).map(str::trim).filter(|text| !text.is_empty())
}

pub(super) fn flag_arg(args: &Json, name: &str) -> bool {
    args.get(name).and_then(Json::as_bool).unwrap_or(false)
}

pub(super) fn revision_arg(args: &Json, name: &str) -> Result<Option<u64>, String> {
    match args.get(name).filter(|value| !matches!(value, Json::Null)) {
        None => Ok(None),
        Some(value) => value.as_f64().filter(|revision| (0.0..EXACT_BELOW).contains(revision) && revision.fract() == 0.0).map(|revision| Some(revision as u64)).ok_or_else(|| format!("{name} is a revision number, a whole number as a read gives it")),
    }
}

pub fn serve(host: &mut dyn Host, tool: &str, args: &Json) -> Reply {
    let mut aside = None;
    let answered = match tool {
        "initialize" => {
            host.connected(client_name(args));
            Ok(String::new())
        }
        "read" => read(host, args).map(|(text, beside)| {
            aside = beside;
            text
        }),
        "write" => write::written(host, args),
        "manual" => manual(host, args),
        "import" => imported(host, args),
        "play" => host.play_from(args.get("beat").and_then(Json::as_f64), args.get("untilBeat").and_then(Json::as_f64)),
        "stop" => Ok(host.stop_playing()),
        "undo" => undone(host, args),
        "redo" => host.step_forward().ok_or_else(|| String::from("Nothing to redo")),
        LIBRARY => {
            return match browsing(host, args) {
                Ok(walk) => walk(&AtomicBool::new(false)),
                Err(reply) => reply,
            };
        }
        "heart" => hearted(host, args),
        "rename" => renamed(host, args),
        "move" => relocated(host, args),
        "trash" => trashed(host, args),
        "save" => saved(host, args),
        EXPORT => exported(host, args),
        SWELL => swelled(host, args),
        FLATTEN_TOOL => flattened_tracks(host, args),
        PURGE => host.purge(),
        BOUNCE => host.bounce(),
        DUCK => ducked(host, args),
        REVERSE_WAVE => turned(host, args),
        LISTEN => Err(String::from("listen is answered by the app once its render ends")),
        HEADROOM => Err(String::from("headroom is answered by the app once its renders end")),
        _ => Err(format!("No tool named {tool}")),
    };
    match answered {
        Ok(text) => Reply { aside, ..Reply::ok(text) },
        Err(text) => Reply::refused(text),
    }
}

pub type Walk = Box<dyn FnOnce(&AtomicBool) -> Reply + Send>;

pub fn browsing(host: &mut dyn Host, args: &Json) -> Result<Walk, Reply> {
    if flag_arg(args, "add") {
        return Err(added(host, args).map_or_else(Reply::refused, Reply::ok));
    }
    let (shelves, hearts, args) = (host.shelves(), host.hearts(), args.clone());
    Ok(Box::new(move |stopped: &AtomicBool| library::browsed(&shelves, &hearts, &args, stopped).map_or_else(Reply::refused, |json| Reply::ok(json.write()))))
}

fn client_name(info: &Json) -> String {
    let name = text_arg(info, "name").unwrap_or("a client");
    match text_arg(info, "version") {
        Some(version) => format!("{name} {version}"),
        None => String::from(name),
    }
}

fn undone(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    match revision_arg(args, "revision")? {
        Some(revision) => write::reverted(host, revision),
        None => host.step_back().ok_or_else(|| String::from("Nothing to undo")),
    }
}

fn read(host: &mut dyn Host, args: &Json) -> Result<(String, Option<String>), String> {
    let mut steps = path::steps(text_arg(args, "path").unwrap_or(""));
    let (asked, after, span) = (revision_arg(args, "revision")?, revision_arg(args, "since")?, beats_arg(args, "fromBeat and untilBeat go together, untilBeat after fromBeat; or leave both out")?);
    if [asked.is_some(), after.is_some(), span.is_some()].into_iter().filter(|given| *given).count() > 1 {
        return Err(String::from("revision reads the song as it stood then, since lists what changed after a revision, and fromBeat with untilBeat samples the song as it is now; a read takes one of the three"));
    }
    if after.is_some() || span.is_some() {
        path::pinned(&mut steps, &host.document())?;
    }
    if let Some(revision) = after {
        return since(host, revision, &steps).map(|text| (text, None));
    }
    if let Some(span) = span {
        return sampled(host, &steps, span).map(|text| (text, None));
    }
    let (mut document, revision) = match asked {
        Some(revision) => (host.revisions().document_of(revision)?.clone(), revision),
        None => {
            let document = host.document();
            let revision = host.revisions().mark(&document);
            (document, revision)
        }
    };
    path::pinned(&mut steps, &document)?;
    if steps.first().is_none_or(|step| step == "tracks") {
        harmony::chorded(host, &mut document);
    }
    if steps.is_empty()
        && let Json::Object(fields) = &mut document
    {
        fields.insert(0, (String::from("revision"), Json::Number(revision as f64)));
    }
    let outline = flag_arg(args, "outline");
    let notes = flag_arg(args, "notes") || steps.iter().any(|step| step == "clips");
    let beside = (!steps.is_empty()).then(|| format!("revision {revision}"));
    let at = path::joined(&steps);
    if path::locate(&document, &steps).is_some() {
        let hidden = write::hidden_keys(&document, &steps);
        let (text, beside) = whole(document, &steps, beside, outline, notes);
        return Ok((text, marked(beside, &hidden)));
    }
    if past_list(&document, &steps) {
        return Err(path::missing(&document, &steps));
    }
    let manual = host.manual();
    let line = path::manual_for(&manual, &document, &steps).ok_or_else(|| path::missing(&document, &steps))?;
    let mut fields = vec![("path", Json::String(at.clone())), ("stored", Json::Bool(false)), ("revision", Json::Number(revision as f64))];
    match line {
        Json::String(line) => {
            if let Some(default) = default_in(line) {
                fields.push(("default", default));
            }
            fields.push(("about", Json::String(line.clone())));
        }
        _ => fields.push(("about", Json::String(format!("not written; manual at {at} gives its shape")))),
    }
    Ok((object(fields).write(), None))
}

fn whole(document: Json, steps: &[String], beside: Option<String>, outline: bool, notes: bool) -> (String, Option<String>) {
    let at = path::joined(steps);
    let mut found = taken(document, steps);
    if outline || !notes {
        path::fold(&mut found, &at, None, !notes, outline);
    }
    let written = found.write();
    if outline || notes || written.len() <= MOST_REPLY_BYTES {
        return (written, beside);
    }
    path::fold(&mut found, &at, None, true, true);
    let outlined = format!("{} bytes whole, past the {MOST_REPLY_BYTES} a reply holds; read a folded line's path for it whole", written.len());
    match (beside, &mut found) {
        (Some(beside), _) => (found.write(), Some(format!("{beside}; outlined, {outlined}"))),
        (None, Json::Object(fields)) => {
            fields.insert(0, (String::from("outlined"), Json::String(outlined)));
            (found.write(), None)
        }
        (None, _) => (found.write(), None),
    }
}

fn marked(beside: Option<String>, hidden: &[String]) -> Option<String> {
    if hidden.is_empty() {
        return beside;
    }
    let more = if hidden.len() > MOST_HIDDEN { format!(" and {} more", hidden.len() - MOST_HIDDEN) } else { String::new() };
    let line = format!("hidden by their rows' faces, so not heard as the rows stand: {}{more}", hidden[..hidden.len().min(MOST_HIDDEN)].join(", "));
    Some(beside.map_or_else(|| line.clone(), |beside| format!("{beside}; {line}")))
}

fn past_list(document: &Json, steps: &[String]) -> bool {
    let mut here = document;
    for step in steps {
        match path::locate(here, std::slice::from_ref(step)) {
            Some(next) => here = next,
            None => return matches!(here, Json::Array(_)),
        }
    }
    false
}

fn taken(json: Json, steps: &[String]) -> Json {
    steps.iter().fold(json, |here, step| match here {
        Json::Object(fields) => fields.into_iter().find(|(key, _)| key == step).map_or(Json::Null, |(_, value)| value),
        Json::Array(items) => step.parse::<usize>().ok().and_then(|index| items.into_iter().nth(index)).unwrap_or(Json::Null),
        _ => Json::Null,
    })
}

fn default_in(line: &str) -> Option<Json> {
    let (_, rest) = line.split_once("default ")?;
    let said = rest.split([':', ';']).next()?.trim();
    let one = match said {
        "" => return None,
        several if several.contains([',', '(']) => return None,
        "true" => Json::Bool(true),
        "false" => Json::Bool(false),
        EMPTY => Json::String(String::new()),
        word if line.starts_with(TEXT) => Json::String(String::from(word)),
        token => token.parse::<f64>().map_or_else(|_| Json::String(String::from(token)), Json::Number),
    };
    let mut words = line.split_whitespace();
    Some(match (words.next().and_then(|count| count.parse::<usize>().ok()), words.next()) {
        (Some(count), Some("numbers")) => Json::Array(vec![one; count]),
        _ => one,
    })
}

fn sampled(host: &dyn Host, steps: &[String], (from, until): (f64, f64)) -> Result<String, String> {
    let fine = ((until - from) * FINE_PER_BEAT).ceil().clamp(1.0, MOST_FINE) as usize;
    let beats: Vec<f64> = (0..=fine).map(|index| from + (until - from) * index as f64 / fine as f64).collect();
    let values = host.sampled(steps, &beats)?;
    let (min, max) = values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), &value| (min.min(value), max.max(value)));
    let shown = SAMPLES.min(fine);
    let samples = (0..=shown).map(|index| index * fine / shown).map(|index| Json::Array(vec![Json::Number(json::tidy(beats[index])), Json::Number(json::tidy(values[index]))]));
    let mut fields = vec![("path", Json::String(path::joined(steps))), ("fromBeat", Json::Number(from)), ("untilBeat", Json::Number(until)), ("min", Json::Number(json::tidy(min))), ("max", Json::Number(json::tidy(max)))];
    fields.extend(super::aim::sources(&host.document(), steps, (from, until))?);
    fields.push(("samples", Json::Array(samples.collect())));
    Ok(object(fields).write())
}

fn since(host: &mut dyn Host, revision: u64, steps: &[String]) -> Result<String, String> {
    let now = host.document();
    let then = host.revisions().document_of(revision)?.clone();
    let changed = path::song_changes(&then, &now);
    let marked = host.revisions().mark(&now);
    let changes: Vec<&path::Change> = changed.iter().filter(|change| change.at.starts_with(steps) || steps.starts_with(&change.at)).collect();
    let entries: Vec<(String, Json, Json)> = changes
        .iter()
        .take(MOST_CHANGES)
        .map(|change| {
            let at = path::joined(&change.at);
            let was = match &change.before {
                None => Json::String(String::from("nothing")),
                Some(scalar @ (Json::Number(_) | Json::Bool(_) | Json::String(_) | Json::Null)) => scalar.clone(),
                Some(other) => Json::String(path::short(other)),
            };
            let value = match path::locate(&now, &change.at).cloned() {
                Some(mut value) => {
                    path::fold(&mut value, &at, None, true, true);
                    value
                }
                None => Json::String(String::from("removed")),
            };
            (at, was, value)
        })
        .collect();
    let reply = |shortened: bool| {
        let listed = entries.iter().map(|(at, was, value)| object(vec![("path", Json::String(at.clone())), ("was", was.clone()), ("now", if shortened { Json::String(path::short(value)) } else { value.clone() })])).collect();
        let mut fields = vec![("since", Json::Number(revision as f64)), ("now", Json::Number(marked as f64)), ("count", Json::Number(changes.len() as f64))];
        if changes.len() > MOST_CHANGES {
            fields.push(("truncated", Json::String(format!("{MOST_CHANGES} of {} changes; pass path to narrow", changes.len()))));
        }
        if shortened {
            fields.push(("shortened", Json::String(format!("each now is told in short, the values whole being past the {MOST_REPLY_BYTES} bytes a reply holds; read a change's path for its value"))));
        }
        fields.push(("changes", Json::Array(listed)));
        object(fields).write()
    };
    let whole = reply(false);
    Ok(if whole.len() <= MOST_REPLY_BYTES { whole } else { reply(true) })
}

fn import(host: &mut dyn Host, path: &str) -> Result<Json, String> {
    let path = library::whole(&host.shelves(), path)?;
    library::wave_in(&host.shelves(), &path, &host.base(), library::BY_IMPORT)?;
    host.import(&path)
}

fn shelved(host: &dyn Host, args: &Json, name: &str) -> Result<Option<String>, String> {
    text_arg(args, name).map(|path| library::whole(&host.shelves(), path)).transpose()
}

fn imported(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let (path, wave) = match (text_arg(args, "path"), text_arg(args, "upload")) {
        (Some(_), Some(_)) => return Err(String::from("path names a .wav in a browser folder and upload a file sent to /upload; an import takes one of the two")),
        (Some(path), None) => (String::from(path), import(host, path)?),
        (None, Some(handle)) => host.import_upload(handle)?,
        (None, None) => return Err(String::from("path or upload is needed: a .wav in a folder library lists, or the handle a file sent to /upload returned")),
    };
    let bpm = host.document().get("bpm").and_then(Json::as_f64).unwrap_or(DEFAULT_BPM);
    let seconds = wave.get("seconds").and_then(Json::as_f64).unwrap_or(0.0);
    let stem = std::path::Path::new(&path).file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    let tempo = warp::tempo_of(stem, seconds, bpm);
    let length = json::tidy(seconds * tempo.unwrap_or(bpm) / 60.0);
    let name = wave.get("name").cloned().unwrap_or(Json::Null);
    let mut played = vec![("name", name)];
    if let Some(tempo) = tempo {
        played.extend([("warp", Json::Bool(true)), ("warpBpm", Json::Number(tempo))]);
    }
    let clip = object(vec![("startBeat", Json::Number(0.0)), ("lengthBeats", Json::Number(length)), ("wave", object(played))]);
    let Json::Object(mut fields) = wave else {
        return Err(format!("{path} would not describe itself"));
    };
    fields.push((String::from("lengthBeats"), Json::Number(length)));
    fields.push((String::from("clip"), clip));
    Ok(Json::Object(fields).write())
}

fn manual(host: &dyn Host, args: &Json) -> Result<String, String> {
    let manual = host.manual();
    let words: Vec<String> = text_arg(args, "find").unwrap_or_default().split_whitespace().map(str::to_lowercase).collect();
    if text_arg(args, "path") == Some("guide") {
        let lines: Vec<&str> = catalogue::GUIDE.lines().filter(|line| words.iter().all(|word| line.to_lowercase().contains(word.as_str()))).collect();
        return if lines.is_empty() { Err(format!("No guide line holds {}; leave find out for the whole guide", words.join(" "))) } else { Ok(lines.join("\n")) };
    }
    let row = text_arg(args, "row").map(str::to_ascii_lowercase);
    let document = host.document();
    let mut steps = path::steps(text_arg(args, "path").unwrap_or(""));
    if row.is_none() {
        path::pinned(&mut steps, &document)?;
    }
    let found = match &row {
        Some(row) => {
            let kind = kind_named(&manual, row).ok_or_else(|| format!("No row kind named {row}; manual at tracks/1/rack lists them"))?;
            path::locate(kind, &steps).cloned().ok_or_else(|| format!("In the {row} row's manual, {}", path::missing(kind, &steps)))?
        }
        None => {
            let mut found = path::manual_for(&manual, &document, &steps).ok_or_else(|| format!("No manual at {}: no such path; for a rack row the song lacks, pass row", path::joined(&steps)))?.clone();
            path::fold_shapes(&mut found);
            found
        }
    };
    if words.is_empty() {
        return Ok(sections(found, row.as_deref(), &steps).write());
    }
    let mut sifted = Vec::new();
    sift(&found, &words, &mut Vec::new(), &mut sifted);
    if sifted.is_empty() {
        let rows = if row.is_none() { "; a rack row's keys are searched with row or a row's path" } else { "" };
        return Err(format!("No key or line here holds {}{rows}; leave find out for the whole", words.join(" ")));
    }
    let (matched, mut total) = (sifted.len(), 0);
    let kept = sifted
        .iter()
        .take_while(|(key, value)| {
            total += key.len() + value.write_at(1).len() + 6;
            total <= MOST_REPLY_BYTES
        })
        .count();
    sifted.truncate(kept.max(1));
    if sifted.len() < matched {
        sifted.push((String::from("truncated"), Json::String(format!("{} matching; add a word to find, or narrow path or row", counted(matched - sifted.len(), "more key")))));
    }
    Ok(Json::Object(sifted).write())
}

fn sections(found: Json, row: Option<&str>, steps: &[String]) -> Json {
    let Json::Object(mut fields) = found else {
        return found;
    };
    let size = |value: &Json| value.write_at(1).len();
    let mut total: usize = fields.iter().map(|(key, value)| key.len() + size(value) + 6).sum();
    let mut largest: Vec<usize> = (0..fields.len()).filter(|&index| matches!(fields[index].1, Json::Object(_) | Json::Array(_))).collect();
    largest.sort_by_cached_key(|&index| std::cmp::Reverse(size(&fields[index].1)));
    for index in largest {
        if total <= MOST_REPLY_BYTES {
            break;
        }
        let (key, value) = &fields[index];
        let (before, line) = (size(value), section(key, value, row, steps));
        total = total + line.len() + 2 - before;
        fields[index].1 = Json::String(line);
    }
    Json::Object(fields)
}

fn section(key: &str, value: &Json, row: Option<&str>, steps: &[String]) -> String {
    let mut at = steps.to_vec();
    at.push(String::from(key));
    let whole = if matches!(value, Json::Object(inner) if inner.len() == 1) { "it" } else { "them" };
    let call = match row {
        Some(row) => format!("manual with row {row} and path {} gives {whole} whole", path::joined(&at)),
        None => format!("manual with path {} gives {whole} whole", path::joined(&at)),
    };
    match value {
        Json::Object(inner) => format!("{}, {}: {call}", counted(inner.len(), "key"), inner.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ")),
        Json::Array(items) => format!("{}: {call}", items.first().and_then(Json::as_str).unwrap_or("a list")),
        _ => call,
    }
}

fn sift(json: &Json, words: &[String], at: &mut Vec<String>, out: &mut Vec<(String, Json)>) {
    let holds = |text: &str| {
        let lower = text.to_lowercase();
        words.iter().all(|word| lower.contains(word.as_str()))
    };
    match json {
        Json::Object(fields) => {
            for (key, value) in fields {
                at.push(key.clone());
                if holds(key) {
                    out.push((path::joined(at), value.clone()));
                } else {
                    sift(value, words, at, out);
                }
                at.pop();
            }
        }
        Json::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                at.push(index.to_string());
                sift(item, words, at, out);
                at.pop();
            }
        }
        Json::String(line) if holds(line) => out.push((path::joined(at), json.clone())),
        _ => {}
    }
}

fn kind_named<'a>(json: &'a Json, wanted: &str) -> Option<&'a Json> {
    match json {
        Json::Object(fields) => {
            if json.get("kind").and_then(Json::as_str) == Some(wanted) {
                return Some(json);
            }
            fields.iter().find_map(|(_, value)| kind_named(value, wanted))
        }
        Json::Array(items) => items.iter().find_map(|item| kind_named(item, wanted)),
        _ => None,
    }
}

fn added(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let folder = shelved(host, args, "path")?.map(|path| if std::path::Path::new(&path).is_file() { library::parent(&path) } else { path });
    Ok(host.ask_folder(folder))
}

fn renamed(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let (path, name) = (shelved(host, args, "path")?.ok_or("path is needed")?, text_arg(args, "name").ok_or("name is needed")?);
    let landed = library::renamed(&host.shelves(), &path, name)?;
    host.relocate(path.clone(), landed.clone());
    host.relist(library::parent(&path));
    Ok(format!("Renamed to {landed}"))
}

fn relocated(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let (path, to) = (shelved(host, args, "path")?.ok_or("path is needed")?, shelved(host, args, "to")?.ok_or("to is needed")?);
    let landed = library::relocated(&host.shelves(), &path, &to)?;
    host.relocate(path.clone(), landed.clone());
    host.relist(library::parent(&path));
    host.relist(to);
    Ok(format!("Moved to {landed}"))
}

fn hearted(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let path = shelved(host, args, "path")?.ok_or("path is needed")?;
    let on = args.get("hearted").and_then(Json::as_bool).unwrap_or(true);
    if on {
        library::heartable(&host.shelves(), &path)?;
    }
    let changed = host.heart(path.clone(), on);
    host.relist(library::parent(&path));
    Ok(match (changed, on) {
        (true, true) => format!("Hearted {path}"),
        (true, false) => format!("Took the heart off {path}"),
        (false, true) => format!("{path} was hearted already"),
        (false, false) => format!("{path} had no heart"),
    })
}

fn trashed(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let path = shelved(host, args, "path")?.ok_or("path is needed")?;
    library::trashable(&host.shelves(), &path)?;
    host.trash(path.clone());
    host.relist(library::parent(&path));
    Ok(format!("Moved {path} to the trash"))
}

const MOST_WORDS: usize = 12;

fn document_at(host: &dyn Host, args: &Json, like: &str) -> Result<Option<Sink>, String> {
    match Sink::named(&host.shelves(), args, "path", like)? {
        Some(to) if browser::kind(to.key(), false) != Some(Kind::Document) => Err(format!("{} is not a .json file", to.key())),
        to => Ok(to),
    }
}

fn preset_saved(host: &mut dyn Host, args: &Json, at: &str) -> Result<String, String> {
    let to = document_at(host, args, "pad.json")?.ok_or("preset needs path, a new .json under a browser folder, or its name alone with fetch true")?;
    if flag_arg(args, "copy") {
        return Err(String::from("preset saves a row or a rack and copy the whole project; pass one of them"));
    }
    let description = text_arg(args, "description").ok_or("description is needed: twelve words at most saying what the sound is, never naming gear, a brand or how it was made")?;
    let words = description.split_whitespace().count();
    if words > MOST_WORDS {
        return Err(format!("description is twelve words at most, and this one has {words}"));
    }
    let document = host.document();
    let project = Project::from_json(&document).ok_or("The document would not read as a project")?;
    let (steps, effects) = (song_steps(&document, at)?, flag_arg(args, "effects"));
    let numbered = |step: &String, most: usize| step.parse::<usize>().ok().filter(|index| *index < most);
    let (owner, row) = match steps.as_slice() {
        [master, rest @ ..] if master == "master" => (Some(Owner::Master), rest),
        [tracks, track, rest @ ..] if tracks == "tracks" => (numbered(track, project.tracks.len()).map(Owner::Track), rest),
        [returns, send, rest @ ..] if returns == "returns" => (numbered(send, SEND_COUNT).map(Owner::Send), rest),
        _ => (None, &[][..]),
    };
    let wrong = || format!("preset is a path in the song: a rack row like tracks/0/rack/2 for that row, or tracks/0, returns/0 or master for the whole rack; nothing to save is at {at}");
    let owner = owner.ok_or_else(wrong)?;
    let rack = project.rack(owner);
    let (keeping, what) = match row {
        [] if rack.is_empty() => return Err(format!("{at} has no rows to save")),
        [] if effects && !rack.iter().any(Row::is_effect) => return Err(format!("{at} has no effects to save")),
        [] if effects => (Keeping::Effects, format!("the effects of {at}")),
        [] => (Keeping::Rack, format!("the rack of {at}")),
        [list, _] if list == "rack" && effects => return Err(format!("effects goes with a track's own path; {at} is one row, saved alone")),
        [list, index] if list == "rack" => {
            let index = numbered(index, rack.len()).ok_or_else(|| format!("No row at {at}: the rack has {}", counted(rack.len(), "row")))?;
            let chain = bands::chain_said(rack, index).map_or_else(String::new, |chain| format!(", {chain}"));
            (Keeping::Row(index), format!("the {} row at {at}{chain}", rack[index].label().to_lowercase()))
        }
        _ => return Err(wrong()),
    };
    let preset = project.preset_of(owner, keeping).ok_or_else(wrong)?;
    let Json::Object(mut fields) = preset.to_json() else {
        return Err(wrong());
    };
    fields.insert(1.min(fields.len()), (String::from("description"), Json::String(String::from(description))));
    let replaced = match to.file() {
        Some(path) if flag_arg(args, "overwrite") => library::replaceable(&host.shelves(), path)?,
        _ => to.free(&host.shelves()).map(|()| false)?,
    };
    if let Some(path) = to.file() {
        housed(host, path)?;
    }
    let landed = host.keep(to.clone(), Json::Object(fields).write());
    if let Some(path) = to.file() {
        host.relist(library::parent(path));
    }
    Ok(format!("Wrote {what} as a preset{landed}{}; the song stays as it is", if replaced { ", in place of the preset there" } else { "" }))
}

fn saved(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    if let Some(at) = text_arg(args, "preset") {
        return preset_saved(host, args, at);
    }
    if flag_arg(args, "fetch") {
        let to = document_at(host, args, "song.json")?.ok_or("fetch holds a copy of the project as the .json path names; pass path with it, a name as song.json")?;
        return Ok(host.save_copy(to));
    }
    let (own, copy) = (host.project_path(), flag_arg(args, "copy"));
    let path = match (shelved(host, args, "path")?, copy) {
        (Some(path), _) => path,
        (None, true) => return Err(String::from("copy needs path, a new .json in a browser folder, or its name alone with fetch true")),
        (None, false) => own.clone().ok_or("No project file yet; pass path, a new .json in a browser folder")?,
    };
    if !copy && own.as_deref() == Some(path.as_str()) {
        return Ok(host.save(path));
    }
    if browser::kind(&path, false) != Some(Kind::Document) {
        return Err(format!("{path} is not a .json file"));
    }
    if copy { library::landable(&host.shelves(), &path)? } else { library::ownable(&host.shelves(), &path)? }
    housed(host, &path)?;
    Ok(if copy { host.save_copy(Sink::File(path)) } else { host.save(path) })
}

pub fn housed(host: &mut dyn Host, path: &str) -> Result<(), String> {
    if let Some(folder) = library::housed(path)? {
        host.relist(folder);
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Lineup {
    Every,
    Only(Vec<usize>),
    Without(Vec<usize>),
}

impl Lineup {
    fn of(args: &Json, document: &Json) -> Result<Lineup, String> {
        match (tracks_arg(args, "track", document)?, tracks_arg(args, "exclude", document)?) {
            (Some(_), Some(_)) => Err(String::from("track keeps tracks and exclude leaves tracks out; a render takes one of the two")),
            (Some(kept), None) if !kept.is_empty() => Ok(Lineup::Only(kept)),
            (None, Some(left)) if !left.is_empty() => Ok(Lineup::Without(left)),
            _ => Ok(Lineup::Every),
        }
    }

    pub fn tracks(&self) -> &[usize] {
        match self {
            Lineup::Every => &[],
            Lineup::Only(tracks) | Lineup::Without(tracks) => tracks,
        }
    }

    pub fn kept(&self) -> Option<&[usize]> {
        match self {
            Lineup::Only(tracks) => Some(tracks),
            Lineup::Every | Lineup::Without(_) => None,
        }
    }

    pub fn alone(&self) -> Option<usize> {
        match self.kept() {
            Some(&[track]) => Some(track),
            _ => None,
        }
    }
}

pub struct Mixdown {
    pub span: Option<(f64, f64)>,
    pub lineup: Lineup,
    pub repeat: usize,
    pub pcm: bool,
}

#[derive(Clone)]
pub enum Sink {
    File(String),
    Held { name: String },
}

impl Sink {
    pub fn of(shelves: &[Shelf], args: &Json, key: &str) -> Result<Option<Sink>, String> {
        Sink::named(shelves, args, key, "loop.wav")
    }

    fn named(shelves: &[Shelf], args: &Json, key: &str, like: &str) -> Result<Option<Sink>, String> {
        let Some(asked) = text_arg(args, key) else {
            return Ok(None);
        };
        if !flag_arg(args, "fetch") {
            return library::whole(shelves, asked).map(|path| Some(Sink::File(path)));
        }
        let name = hold::named(asked).ok_or_else(|| format!("{asked} names no file; with fetch true, {key} gives the file's name, as {like}"))?;
        Ok(Some(Sink::Held { name }))
    }

    pub fn key(&self) -> &str {
        match self {
            Sink::File(path) => path,
            Sink::Held { name } => name,
        }
    }

    pub fn written(&self) -> bool {
        matches!(self, Sink::File(_))
    }

    fn file(&self) -> Option<&str> {
        match self {
            Sink::File(path) => Some(path),
            Sink::Held { .. } => None,
        }
    }

    fn free(&self, shelves: &[Shelf]) -> Result<(), String> {
        match self {
            Sink::File(path) => library::landable(shelves, path),
            Sink::Held { .. } => Ok(()),
        }
    }
}

pub(super) fn song_steps(document: &Json, at: &str) -> Result<Vec<String>, String> {
    let mut steps = path::steps(at.trim());
    path::pinned(&mut steps, document)?;
    Ok(steps)
}

fn tracks_arg(args: &Json, name: &str, document: &Json) -> Result<Option<Vec<usize>>, String> {
    let shape = || format!("{name} is a track's index, its id, or its path like tracks/3 or tracks/mq7k, or a list of them");
    let track = |value: &Json| path::track_named(document, value).unwrap_or_else(|| Err(shape()));
    let mut tracks = match args.get(name) {
        None | Some(Json::Null) => return Ok(None),
        Some(Json::Array(items)) => items.iter().map(track).collect::<Result<Vec<usize>, String>>()?,
        Some(one) => vec![track(one)?],
    };
    tracks.sort_unstable();
    tracks.dedup();
    Ok(Some(tracks))
}

fn repeat_arg(args: &Json) -> Result<usize, String> {
    match args.get("repeat").filter(|repeat| !matches!(repeat, Json::Null)) {
        None => Ok(1),
        Some(repeat) => repeat.as_index(usize::MAX).filter(|repeat| *repeat > 0).ok_or_else(|| String::from("repeat is a whole number from 1: how many times the span plays end to end")),
    }
}

fn exported(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let to = Sink::of(&host.shelves(), args, "path")?.ok_or("path is needed: a new .wav or .mid in a browser folder, or its name alone with fetch true")?;
    let span = beats_arg(args, "fromBeat and untilBeat go together, untilBeat after fromBeat; or leave both out")?;
    let clip = args.get("clip").filter(|clip| !matches!(clip, Json::Null));
    let document = host.document();
    let (lineup, repeat, pcm) = (Lineup::of(args, &document)?, repeat_arg(args)?, flag_arg(args, "pcm"));
    let whole = |rest: &str| if lineup == Lineup::Every && repeat == 1 { Ok(()) } else { Err(format!("track, exclude and repeat shape a .wav of the song; {rest}")) };
    let bpm = match args.get("bpm").filter(|bpm| !matches!(bpm, Json::Null)) {
        None => None,
        Some(bpm) => Some(bpm.as_f64().ok_or("bpm is a number, the tempo a .mid is written at")?),
    };
    let kind = browser::kind(to.key(), false);
    if bpm.is_some() && kind == Some(Kind::Wave) {
        return Err(String::from("bpm sets the tempo a .mid is written at; a .wav sounds at the song's own bpm, so leave it out"));
    }
    match (kind, clip) {
        (Some(Kind::Wave), None) => {
            to.free(&host.shelves())?;
            host.render(to, &Mixdown { span, lineup, repeat, pcm })
        }
        (Some(Kind::Wave), Some(clip)) => {
            whole("with clip the .wav holds that one clip alone")?;
            let shape = "clip with a .wav path is one audio clip's path like tracks/1/clips/0; a .wav without clip renders the song, and a .mid takes the rest";
            let (track, index) = clip_at(&document, clip.as_str().ok_or(shape)?, shape)?;
            to.free(&host.shelves())?;
            host.export_clip(track, index, span, pcm, to)
        }
        (Some(Kind::Midi), clip) => {
            whole("a .mid takes its tracks from clip")?;
            if pcm {
                return Err(String::from("pcm picks a .wav's header; a .mid has none"));
            }
            let parts = parts_given(host, clip)?;
            to.free(&host.shelves())?;
            host.export_midi(&parts, bpm, span, to)
        }
        (Some(Kind::Document), _) => Err(String::from("path is a new .wav or .mid; the project as a .json is save's to give: save with this path and copy true writes a standalone copy, and with fetch true holds one for a GET")),
        _ => Err(String::from("path is a new .wav or .mid")),
    }
}

fn swelled(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let clip = match args.get("clip").filter(|clip| !matches!(clip, Json::Null)) {
        Some(at) => {
            let shape = "clip is a clip path like tracks/0/clips/2";
            Some(clip_at(&host.document(), at.as_str().ok_or(shape)?, shape)?)
        }
        None => None,
    };
    host.swell(clip)
}

fn ducked(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let row = match args.get("row").filter(|row| !matches!(row, Json::Null)) {
        Some(at) => {
            let shape = "row is a sidechain row's path like tracks/2/rack/3, returns/0/rack/1 or master/rack/0";
            Some(duck_row(&song_steps(&host.document(), at.as_str().ok_or(shape)?)?).ok_or(shape)?)
        }
        None => None,
    };
    host.duck(row)
}

fn turned(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let shape = "clip is an audio clip's path like tracks/0/clips/2";
    let (track, clip) = clip_at(&host.document(), text_arg(args, "clip").ok_or(shape)?, shape)?;
    host.reverse(track, clip)
}

fn flattened_tracks(host: &mut dyn Host, args: &Json) -> Result<String, String> {
    let tracks = tracks_arg(args, "track", &host.document())?;
    if tracks.as_ref().is_some_and(Vec::is_empty) {
        return Err(String::from("track is empty: name a track, or omit it for the tracks picked in the app"));
    }
    host.flatten(tracks)
}

fn clip_at(document: &Json, at: &str, shape: &str) -> Result<(usize, usize), String> {
    match song_steps(document, at)?.as_slice() {
        [tracks, track, clips, index] if tracks == "tracks" && clips == "clips" => track.parse().ok().zip(index.parse().ok()),
        _ => None,
    }
    .ok_or_else(|| String::from(shape))
}

fn parts_given(host: &dyn Host, clip: Option<&Json>) -> Result<Vec<(String, Vec<Json>)>, String> {
    let document = host.document();
    let shelves = host.shelves();
    let files = library::Fetched::of(&shelves);
    match clip {
        None => {
            let tracks = document.get("tracks").and_then(Json::as_array).ok_or("The song has no tracks")?;
            Ok(tracks.iter().enumerate().filter_map(|(index, track)| {
                let clips = midi_clips(track);
                (!clips.is_empty()).then(|| (track_name(track, index), clips))
            }).collect())
        }
        Some(Json::Array(items)) => items.iter().map(|item| part_given(&files, &document, item)).collect(),
        Some(clip) => Ok(vec![part_given(&files, &document, clip)?]),
    }
}

fn part_given(files: &library::Fetched, document: &Json, clip: &Json) -> Result<(String, Vec<Json>), String> {
    match clip {
        Json::String(at) => {
            let at = at.trim();
            let steps = song_steps(document, at)?;
            let numbered = |step: &String| step.parse::<usize>().ok();
            match steps.as_slice() {
                [tracks, track, clips, index] if tracks == "tracks" && clips == "clips" && numbered(track).is_some() && numbered(index).is_some() => {
                    let clip = path::locate(document, &steps).cloned().ok_or_else(|| format!("No clip at {at}"))?;
                    Ok((clip_name(&clip), vec![clip]))
                }
                [tracks, track] if tracks == "tracks" && numbered(track).is_some() => {
                    let found = path::locate(document, &steps).ok_or_else(|| format!("No track at {at}"))?;
                    let clips = midi_clips(found);
                    if clips.is_empty() {
                        return Err(format!("{at} has no MIDI clips"));
                    }
                    Ok((track_name(found, numbered(track).unwrap_or(0)), clips))
                }
                _ => Err(format!("{at} is not a clip path like tracks/0/clips/2 or a track path like tracks/0")),
            }
        }
        Json::Object(_) => {
            let fetch = |file: &str| files.file(file).ok();
            let mut clip = clip.clone();
            path::unfold(&mut clip, None, document, &fetch)?;
            notes::patterned(&mut clip, &[String::from("clip")], document, &mut Vec::new())?;
            Ok((clip_name(&clip), vec![clip]))
        }
        _ => Err(String::from("clip is a clip path like tracks/0/clips/2, a track path like tracks/0, a clip object with notes, or a list of these")),
    }
}

fn midi_clips(track: &Json) -> Vec<Json> {
    track.get("clips").and_then(Json::as_array).unwrap_or(&[]).iter().filter(|clip| clip.get("notes").is_some()).cloned().collect()
}

fn track_name(track: &Json, index: usize) -> String {
    track.get("name").and_then(Json::as_str).filter(|name| !name.trim().is_empty()).map_or_else(|| format!("tracks/{index}"), String::from)
}

fn clip_name(clip: &Json) -> String {
    String::from(clip.get("name").and_then(Json::as_str).unwrap_or(""))
}

pub struct Listening {
    pub span: Option<(f64, f64)>,
    pub lineup: Lineup,
    pub unmuted: Vec<usize>,
    pub alone: Option<usize>,
    pub spans: Vec<(f64, f64)>,
    pub path: Option<Sink>,
    pub difference: Option<Sink>,
    pub against: Option<(u64, Json)>,
    pub revision: u64,
}

pub fn listening(host: &mut dyn Host, args: &Json) -> Result<Listening, String> {
    let span = beats_arg(args, "fromBeat and untilBeat go together, untilBeat after fromBeat; or leave both out")?;
    let document = host.document();
    let lineup = Lineup::of(args, &document)?;
    let unmuted = tracks_arg(args, "unmute", &document)?.unwrap_or_default();
    let alone = index_arg(args, "return", SEND_COUNT, &format!("return is a whole number from 0 to {}", SEND_COUNT - 1))?;
    if lineup.kept().is_some() && alone.is_some() {
        return Err(String::from("track and return each solo one thing; pass one of them"));
    }
    let spans = spans_arg(args)?;
    let against = match revision_arg(args, "against")? {
        Some(revision) => Some((revision, host.revisions().document_of(revision)?.clone())),
        None => None,
    };
    let shelves = host.shelves();
    let (path, difference) = (Sink::of(&shelves, args, "path")?, Sink::of(&shelves, args, "difference")?);
    if difference.is_some() && against.is_none() {
        return Err(String::from("difference keeps this render less a revision's; pass against, the revision to take away"));
    }
    if path.is_some() && difference.is_some() {
        return Err(String::from("path keeps the render and difference what changed since a revision; a listen keeps one file, so pass one"));
    }
    if flag_arg(args, "fetch") && path.is_none() && difference.is_none() {
        return Err(String::from("fetch holds the .wav that path or difference names; pass one of them with it, a name as mix.wav"));
    }
    for kept in path.iter().chain(&difference) {
        if browser::kind(kept.key(), false) != Some(Kind::Wave) {
            return Err(format!("{} is not a .wav file", kept.key()));
        }
        kept.free(&shelves)?;
    }
    let revision = host.revisions().mark(&document);
    Ok(Listening { span, lineup, unmuted, alone, spans, path, difference, against, revision })
}

fn index_arg(args: &Json, name: &str, most: usize, shape: &str) -> Result<Option<usize>, String> {
    match args.get(name).filter(|value| !matches!(value, Json::Null)) {
        None => Ok(None),
        Some(value) => value.as_f64().filter(|index| *index >= 0.0 && index.fract() == 0.0 && *index < most as f64).map(|index| Some(index as usize)).ok_or_else(|| String::from(shape)),
    }
}

fn spans_arg(args: &Json) -> Result<Vec<(f64, f64)>, String> {
    let shape = "spans is a list of [fromBeat, untilBeat] pairs, untilBeat after fromBeat";
    let pairs = match args.get("spans") {
        None | Some(Json::Null) => return Ok(Vec::new()),
        Some(spans) => spans.as_array().ok_or(shape)?,
    };
    if pairs.len() > MOST_SPANS {
        return Err(format!("spans holds {} pairs; {MOST_SPANS} at most", pairs.len()));
    }
    pairs
        .iter()
        .map(|pair| match pair.as_array() {
            Some([from, until]) => match (from.as_f64(), until.as_f64()) {
                (Some(from), Some(until)) if from >= 0.0 && until > from => Ok((from, until)),
                _ => Err(String::from(shape)),
            },
            _ => Err(String::from(shape)),
        })
        .collect()
}

pub(super) fn beats_arg(args: &Json, unpaired: &str) -> Result<Option<(f64, f64)>, String> {
    match (args.get("fromBeat").and_then(Json::as_f64), args.get("untilBeat").and_then(Json::as_f64)) {
        (Some(from), Some(until)) if until > from => Ok(Some((from, until))),
        (None, None) => Ok(None),
        _ => Err(String::from(unpaired)),
    }
}
