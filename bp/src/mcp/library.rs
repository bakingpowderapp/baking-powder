use super::tools::{flag_arg, text_arg};
use super::{counted, harmony, hold, object, path, skim, text};
use crate::browser::{self, Kind};
use crate::midi::Part;
use sdk::json::{self, Json};
use crate::project::codec::clip_to_json;
use crate::project::{Clip, DEFAULT_BPM, Document};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

const MOST_LISTED: usize = 200;
const MOST_WALKED: usize = 100_000;
const MOST_COUNTED: usize = 10_000;
const MOST_NAMED: usize = 12;
const MOST_CHUNKS: usize = 64;
const MOST_DOCUMENT_BYTES: u64 = 64 << 20;
const MOST_PEEK_BYTES: u64 = 256 << 10;
const KINDS: [&str; 5] = ["folder", "wave", "midi", "preset", "project"];
const MISSING: &str = "missing; the user must re-add it in the browser";
const UNPLACED: &str = "at reads a part of the .json document or MIDI file that path names";
pub(super) const BY_IMPORT: &str = "import with upload, that handle, imports it";
pub(super) const BY_WRITE: &str = "the wave takes upload, that handle, in place of path";

pub struct Shelf {
    pub name: String,
    pub path: String,
    pub fixed: bool,
}

#[derive(Default)]
struct Walked {
    entries: Vec<Json>,
    matched: usize,
    files: usize,
    folders: usize,
    spent: Option<Spent>,
    deeper: Option<(usize, usize)>,
    tops: Vec<(String, bool)>,
    seen: HashSet<(usize, PathBuf)>,
}

struct Spent {
    what: &'static str,
    place: String,
    onward: bool,
}

struct Stage {
    path: String,
    shown: String,
    root: usize,
    top: usize,
}

#[derive(Clone, Copy)]
struct Reach {
    depth: Option<usize>,
    wide: bool,
}

impl Reach {
    fn levels(self) -> usize {
        self.depth.unwrap_or(if self.wide { usize::MAX } else { 1 })
    }

    fn roams(self) -> bool {
        self.wide || self.depth.is_some()
    }
}

struct Sift<'a> {
    words: Vec<String>,
    kind: Option<String>,
    hearts: &'a [String],
    stopped: &'a AtomicBool,
}

impl Sift<'_> {
    fn narrows(&self) -> bool {
        !self.words.is_empty() || self.kind.is_some()
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    fn takes(&self, kind: Kind) -> bool {
        match self.kind.as_deref() {
            None => true,
            Some("folder") => kind == Kind::Folder,
            Some("wave") => kind == Kind::Wave,
            Some("midi") => kind == Kind::Midi,
            Some(_) => kind == Kind::Document,
        }
    }
}

fn sift<'a>(hearts: &'a [String], find: Option<&str>, kind: Option<&str>, stopped: &'a AtomicBool) -> Result<Sift<'a>, String> {
    let words = find.unwrap_or_default().split_whitespace().map(str::to_lowercase).collect();
    match kind.map(str::to_ascii_lowercase) {
        Some(asked) if !KINDS.contains(&asked.as_str()) => Err(format!("kind is one of {}; leave it out for every kind", KINDS.join(", "))),
        kind => Ok(Sift { words, kind, hearts, stopped }),
    }
}

impl Walked {
    fn keep(&mut self, name: &str, path: &str, kind: Kind, sift: &Sift, shown: impl FnOnce() -> String) {
        if !sift.takes(kind) {
            return;
        }
        let named = matched(&name.to_lowercase(), &sift.words);
        let told = matches!(kind, Kind::Midi | Kind::Document);
        if !named && !told {
            return;
        }
        let full = self.entries.len() >= MOST_LISTED;
        if full && named && (kind != Kind::Document || sift.kind.is_none()) {
            self.matched += 1;
            return;
        }
        let mut fields = match kind {
            Kind::Folder => vec![("kind", text("folder"))],
            Kind::Wave => vec![("kind", text("wave"))],
            Kind::Midi => midi_described(path),
            Kind::Document => described(path),
        };
        let description = fields.iter().find(|(key, _)| *key == "description").and_then(|(_, value)| value.as_str()).unwrap_or_default();
        let kind_name = fields.first().and_then(|(_, kind)| kind.as_str()).unwrap_or_default();
        let sought = named || matched(&format!("{} {}", name.to_lowercase(), description.to_lowercase()), &sift.words);
        if !sought || sift.kind.as_deref().is_some_and(|wanted| wanted != kind_name) {
            return;
        }
        self.matched += 1;
        if full {
            return;
        }
        fields.insert(1, ("path", Json::String(shown())));
        if kind == Kind::Folder {
            fields.push(("files", Json::Number(files_under(Path::new(path), MOST_COUNTED, sift) as f64)));
        } else if sift.hearts.iter().any(|heart| heart == path) {
            fields.push(("hearted", Json::Bool(true)));
        }
        self.entries.push(object(fields));
    }

    fn open(&mut self, stage: &Stage, home: &str, first: bool, sift: &Sift, next: &mut Vec<Stage>) -> bool {
        if !std::fs::canonicalize(&stage.path).is_ok_and(|real| self.seen.insert((stage.root, real))) {
            return true;
        }
        let Ok(read) = std::fs::read_dir(&stage.path) else {
            return true;
        };
        let mut found: Vec<(String, String, Kind)> = read.flatten().filter_map(|entry| sorted(&entry, sift)).collect();
        found.sort_by_cached_key(|(name, _, kind)| (*kind != Kind::Folder, name.to_lowercase()));
        for (name, path, kind) in found {
            if sift.stopped() {
                return false;
            }
            let shown = if stage.shown.is_empty() { name.clone() } else { format!("{}/{name}", stage.shown) };
            if kind == Kind::Folder {
                if self.folders >= MOST_WALKED {
                    self.spent = Some(Spent { what: "folders", place: placed(home, &stage.shown), onward: false });
                    return false;
                }
                self.folders += 1;
                self.keep(&name, &path, kind, sift, || shown.clone());
                let top = if first {
                    self.tops.push((placed(home, &shown), false));
                    self.tops.len() - 1
                } else {
                    stage.top
                };
                next.push(Stage { path, shown, root: stage.root, top });
            } else if self.spent.is_some() || self.files >= MOST_WALKED {
                let onward = sift.takes(Kind::Folder);
                self.tops[stage.top].1 = true;
                self.spent.get_or_insert_with(|| Spent { what: "files", place: placed(home, &stage.shown), onward });
                return onward;
            } else {
                self.files += 1;
                self.keep(&name, &path, kind, sift, || shown);
            }
        }
        true
    }
}

fn sorted(entry: &std::fs::DirEntry, sift: &Sift) -> Option<(String, String, Kind)> {
    let name = entry.file_name().to_str().map(String::from)?;
    let kind = entry.file_type().ok()?;
    let kind = if kind.is_symlink() { std::fs::metadata(entry.path()).ok()?.file_type() } else { kind };
    let folder = kind.is_dir();
    if !folder && !kind.is_file() {
        return None;
    }
    let kind = browser::kind(&name, folder).filter(|kind| folder || sift.takes(*kind))?;
    let path = entry.path().to_str().map(String::from)?;
    Some((name, path, kind))
}

fn placed(home: &str, shown: &str) -> String {
    match (home.is_empty(), shown.is_empty()) {
        (true, _) => String::from(shown),
        (_, true) => String::from(home),
        _ => format!("{home}/{shown}"),
    }
}

fn reach(args: &Json, sift: &Sift) -> Result<Reach, String> {
    let depth = match args.get("depth").filter(|depth| !matches!(depth, Json::Null)) {
        None => None,
        Some(depth) => Some(depth.as_f64().filter(|levels| *levels >= 1.0 && levels.fract() == 0.0).map(|levels| levels as usize).ok_or("depth is a whole number of levels below path, 1 or more")?),
    };
    Ok(Reach { depth, wide: flag_arg(args, "deep") || sift.narrows() })
}

#[derive(Clone, Copy)]
struct Look<'a> {
    at: Option<&'a str>,
    notes: bool,
    outline: bool,
}

impl Look<'_> {
    const WHOLE: Look<'static> = Look { at: None, notes: true, outline: false };
}

pub(super) fn browsed(shelves: &[Shelf], hearts: &[String], args: &Json, stopped: &AtomicBool) -> Result<Json, String> {
    let sift = sift(hearts, text_arg(args, "find"), text_arg(args, "kind"), stopped)?;
    let path = text_arg(args, "path");
    let reach = reach(args, &sift)?;
    let look = Look { at: text_arg(args, "at"), notes: flag_arg(args, "notes"), outline: flag_arg(args, "outline") };
    let hearts = flag_arg(args, "hearted");
    if look.at.is_some() && hearts {
        return Err(format!("{UNPLACED}; hearted lists files and takes no at"));
    }
    if look.at.is_some() && path.is_none() {
        return Err(format!("{UNPLACED}; give that file as path"));
    }
    if hearts { hearted(shelves, path, &sift) } else { listed(shelves, path, reach, look, &sift) }
}

fn hearted(shelves: &[Shelf], path: Option<&str>, sift: &Sift) -> Result<Json, String> {
    let under = path.map(|asked| whole(shelves, asked)).transpose()?;
    let mut kept: Vec<&String> = sift.hearts.iter().filter(|heart| under.as_deref().is_none_or(|under| Path::new(heart.as_str()).starts_with(under))).collect();
    kept.sort();
    let mut walked = Walked::default();
    for heart in kept {
        if sift.stopped() {
            break;
        }
        let Some(kind) = std::fs::metadata(heart).ok().and_then(|metadata| browser::kind(heart, metadata.is_dir())).filter(|kind| *kind != Kind::Folder) else {
            continue;
        };
        let name = Path::new(heart.as_str()).file_name().and_then(|name| name.to_str()).unwrap_or(heart);
        walked.keep(name, heart, kind, sift, || labelled(shelves, heart));
    }
    Ok(listing(vec![("hearted", Json::Bool(true))], sift, walked))
}

fn labelled(shelves: &[Shelf], path: &str) -> String {
    let alone = |shelf: &&Shelf| shelves.iter().filter(|other| other.name.eq_ignore_ascii_case(&shelf.name)).count() == 1;
    let under = shelves.iter().filter(alone).find_map(|shelf| Path::new(path).strip_prefix(&shelf.path).ok().and_then(Path::to_str).map(|rest| (shelf, rest)));
    match under {
        Some((shelf, "")) => shelf.name.clone(),
        Some((shelf, rest)) => format!("{}/{rest}", shelf.name),
        None => String::from(path),
    }
}

pub(super) fn heartable(shelves: &[Shelf], path: &str) -> Result<(), String> {
    shelf_of(shelves, path, true)?;
    let metadata = std::fs::metadata(path).map_err(|_| format!("{path} is not there"))?;
    match browser::kind(path, metadata.is_dir()) {
        Some(Kind::Folder) => Err(format!("{path} is a folder; only files take a heart")),
        Some(_) => Ok(()),
        None => Err(format!("{path} is not a file the browser lists")),
    }
}

fn listed(shelves: &[Shelf], path: Option<&str>, reach: Reach, look: Look, sift: &Sift) -> Result<Json, String> {
    let Some(asked) = path else {
        if reach.roams() {
            return Ok(found(shelves, reach, sift));
        }
        let folders = shelves.iter().map(|shelf| {
            let mut fields = vec![("name", text(&shelf.name)), ("path", text(&shelf.path))];
            if Path::new(&shelf.path).is_dir() {
                fields.push(("files", Json::Number(files_under(Path::new(&shelf.path), MOST_WALKED, sift) as f64)));
            } else {
                fields.push(("missing", Json::Bool(true)));
            }
            if shelf.fixed {
                fields.push(("factory", Json::Bool(true)));
            }
            object(fields)
        });
        return Ok(object(vec![("folders", Json::Array(folders.collect()))]));
    };
    let (path, metadata) = standing(shelves, asked)?;
    if metadata.is_dir() {
        if look.at.is_some() {
            return Err(format!("{asked} is a folder; {UNPLACED}"));
        }
        return Ok(folder(asked, &path, reach, sift));
    }
    file(asked, &path, metadata.len(), look, sift.stopped)
}

fn standing(shelves: &[Shelf], asked: &str) -> Result<(String, std::fs::Metadata), String> {
    let path = whole(shelves, asked)?;
    shelf_of(shelves, &path, true)?;
    let metadata = std::fs::metadata(&path).map_err(|_| format!("{asked} is not there, or cannot be read"))?;
    Ok((path, metadata))
}

fn fetched(shelves: &[Shelf], asked: &str) -> Result<Json, String> {
    if asked.is_empty() {
        return Ok(object(Vec::new()));
    }
    let (path, metadata) = standing(shelves, asked)?;
    if metadata.is_dir() {
        return Ok(object(vec![("path", text(asked))]));
    }
    file(asked, &path, metadata.len(), Look::WHOLE, &AtomicBool::new(false))
}

type Reading = Result<Rc<Json>, String>;

pub(super) struct Fetched<'a> {
    shelves: &'a [Shelf],
    known: RefCell<Vec<(String, Reading)>>,
}

impl<'a> Fetched<'a> {
    pub(super) fn of(shelves: &'a [Shelf]) -> Fetched<'a> {
        Fetched { shelves, known: RefCell::default() }
    }

    pub(super) fn file(&self, asked: &str) -> Reading {
        let asked = asked.trim();
        let known = self.known.borrow().iter().find(|(known, _)| known == asked).map(|(_, read)| read.clone());
        known.unwrap_or_else(|| {
            let read = fetched(self.shelves, asked).map(Rc::new);
            self.known.borrow_mut().push((String::from(asked), read.clone()));
            read
        })
    }
}

pub fn whole(shelves: &[Shelf], path: &str) -> Result<String, String> {
    let path = path.trim().trim_end_matches('/');
    if Path::new(path).is_absolute() {
        return Ok(String::from(path));
    }
    let (first, rest) = path.split_once('/').unwrap_or((path, ""));
    let named: Vec<&Shelf> = shelves.iter().filter(|shelf| shelf.name.eq_ignore_ascii_case(first)).collect();
    match named.as_slice() {
        [shelf] if rest.is_empty() => Ok(shelf.path.clone()),
        [shelf] => Ok(format!("{}/{rest}", shelf.path.trim_end_matches('/'))),
        [] => Err(format!("{path} is neither absolute nor under a browser folder; library with no path lists them")),
        many => Err(format!("{first} names {} browser folders, {}; give the whole path", many.len(), many.iter().map(|shelf| shelf.path.as_str()).collect::<Vec<_>>().join(" and "))),
    }
}

fn folder(asked: &str, path: &str, reach: Reach, sift: &Sift) -> Json {
    let mut walked = Walked::default();
    let home = asked.trim_end_matches('/');
    walked.tops.push((String::from(home), false));
    walk(vec![Stage { path: String::from(path), shown: String::new(), root: 0, top: 0 }], home, reach, sift, &mut walked);
    let fields = vec![("path", text(asked))];
    listing(fields, sift, walked)
}

fn found(shelves: &[Shelf], reach: Reach, sift: &Sift) -> Json {
    let mut walked = Walked::default();
    let roots = shelves
        .iter()
        .enumerate()
        .map(|(root, shelf)| {
            let alone = shelves.iter().filter(|other| other.name.eq_ignore_ascii_case(&shelf.name)).count() == 1;
            let shown = String::from(if alone { shelf.name.as_str() } else { shelf.path.trim_end_matches('/') });
            walked.tops.push((shown.clone(), false));
            Stage { path: shelf.path.clone(), shown, root, top: root }
        })
        .collect();
    walk(roots, "", reach, sift, &mut walked);
    let mut fields = Vec::new();
    let missing: Vec<Json> = shelves.iter().filter(|shelf| !Path::new(&shelf.path).is_dir()).map(|shelf| text(&shelf.path)).collect();
    if !missing.is_empty() {
        fields.push(("missing", Json::Array(missing)));
    }
    listing(fields, sift, walked)
}

fn listing(mut fields: Vec<(&str, Json)>, sift: &Sift, mut walked: Walked) -> Json {
    if !sift.words.is_empty() {
        fields.push(("find", text(&sift.words.join(" "))));
    }
    if let Some(kind) = &sift.kind {
        fields.push(("kind", text(kind)));
    }
    let cut = fitted(&mut walked.entries);
    let shown = walked.entries.len();
    fields.push(("count", Json::Number(walked.matched as f64)));
    if cut {
        fields.push(("cut", text("Descriptions shortened; narrow path or find.")));
    }
    let unwalked = walked.spent.take().map(|spent| {
        let unsearched: Vec<&str> = walked.tops.iter().filter(|(_, unread)| *unread).map(|(name, _)| name.as_str()).collect();
        let rest = unsearched.len().saturating_sub(MOST_NAMED);
        let more = if rest > 0 { format!(" and {rest} more") } else { String::new() };
        let lost = if spent.onward { "folder names matched throughout, files unsearched in" } else { "unsearched" };
        format!("Stopped at {MOST_WALKED} {}, in {}; {lost}: {}{more}. Give path to search one.", spent.what, spent.place, unsearched[..unsearched.len() - rest].join(", "))
    });
    fields.push(("entries", Json::Array(walked.entries)));
    if walked.matched > shown {
        fields.push(("truncated", Json::String(format!("{shown}/{} entries; narrow path or find.", walked.matched))));
    }
    if let Some((levels, holding)) = walked.deeper {
        fields.push(("deeper", Json::String(format!("Stopped {} down, at {} with more inside. Raise depth, or give one as path.", counted(levels, "level"), counted(holding, "folder")))));
    }
    if let Some(unwalked) = unwalked {
        fields.push(("unwalked", Json::String(unwalked)));
    }
    object(fields)
}

fn fitted(entries: &mut Vec<Json>) -> bool {
    let size = |entry: &Json| entry.write_at(2).len() + 6;
    if entries.iter().map(size).sum::<usize>() <= super::MOST_REPLY_BYTES {
        return false;
    }
    for entry in entries.iter_mut() {
        if let Json::Object(fields) = entry
            && let Some((_, Json::String(description))) = fields.iter_mut().find(|(key, _)| key == "description")
        {
            *description = opening(description);
        }
    }
    let mut total = 0;
    let kept = entries
        .iter()
        .take_while(|entry| {
            total += size(entry);
            total <= super::MOST_REPLY_BYTES
        })
        .count();
    entries.truncate(kept);
    true
}

fn opening(description: &str) -> String {
    let end = [": ", ". ", "; "].iter().filter_map(|mark| description.find(mark)).min().unwrap_or(description.len());
    String::from(description[..end].trim_end_matches('.'))
}

fn matched(sought: &str, words: &[String]) -> bool {
    words.iter().all(|word| sought.contains(word.as_str()))
}

fn walk(mut level: Vec<Stage>, home: &str, reach: Reach, sift: &Sift, out: &mut Walked) {
    let mut depth = 0;
    while !level.is_empty() && !sift.stopped() {
        if depth == reach.levels() {
            let holding = level.iter().filter(|stage| reach.depth.is_some() && !sift.stopped() && holds(&stage.path, sift)).count();
            out.deeper = (holding > 0).then_some((depth, holding));
            return;
        }
        depth += 1;
        let mut next = Vec::new();
        for (index, stage) in level.iter().enumerate() {
            if !out.open(stage, home, depth == 1, sift, &mut next) {
                for unread in level[index..].iter().chain(&next) {
                    out.tops[unread.top].1 = true;
                }
                return;
            }
        }
        level = next;
    }
}

fn holds(directory: &str, sift: &Sift) -> bool {
    std::fs::read_dir(directory).is_ok_and(|read| read.flatten().any(|entry| sorted(&entry, sift).is_some()))
}

fn files_under(directory: &Path, most: usize, sift: &Sift) -> usize {
    let mut count = 0;
    let mut walked = HashSet::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(directory) = pending.pop().filter(|_| !sift.stopped()) {
        if !std::fs::canonicalize(&directory).is_ok_and(|real| walked.insert(real)) {
            continue;
        }
        let Ok(read) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in read.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()) {
                pending.push(entry.path());
            } else if entry.path().to_str().is_some_and(|path| browser::kind(path, false).is_some()) {
                count += 1;
            }
            if count >= most {
                return count;
            }
        }
    }
    count
}

fn midi_described(path: &str) -> Vec<(&'static str, Json)> {
    let mut fields = vec![("kind", text("midi"))];
    let small = std::fs::metadata(path).is_ok_and(|metadata| metadata.len() <= MOST_PEEK_BYTES);
    if let Some(description) = small.then(|| parts_of(path)).flatten().as_deref().and_then(|parts| harmony::described(parts, None)) {
        fields.push(("description", Json::String(description)));
    }
    fields
}

fn parts_of(path: &str) -> Option<Vec<Part>> {
    std::fs::read(path).ok().and_then(|bytes| crate::midi::parse(&bytes, DEFAULT_BPM))
}

fn described(path: &str) -> Vec<(&'static str, Json)> {
    let plain = |kind: &str| vec![("kind", text(kind))];
    if skim::kind(path, MOST_PEEK_BYTES).as_deref() == Some("project") {
        return plain("project");
    }
    let small = std::fs::metadata(path).is_ok_and(|metadata| metadata.len() <= MOST_PEEK_BYTES);
    let Some(json) = small.then(|| std::fs::read_to_string(path)).and_then(Result::ok).and_then(|text| json::parse(&text)) else {
        return plain("json");
    };
    let Some(kind) = json.get("kind").and_then(Json::as_str).map(String::from) else {
        return plain("json");
    };
    if kind == "project" {
        return plain("project");
    }
    let mut fields = plain("preset");
    if !matches!(kind.as_str(), "rack" | "chords") {
        fields.push(("row", Json::String(kind)));
    }
    if let Some(description) = json.get("description").filter(|description| description.as_str().is_some()) {
        fields.push(("description", description.clone()));
    }
    fields.extend(contents(&json));
    fields
}

fn contents(preset: &Json) -> Vec<(&'static str, Json)> {
    let list = |key: &str| preset.get(key).and_then(Json::as_array).unwrap_or(&[]);
    let names = |key: &str, name: &str| list(key).iter().filter_map(|item| item.get(name)).filter_map(Json::as_str).collect::<Vec<_>>().join(", ");
    let mut fields = Vec::new();
    if !list("rack").is_empty() {
        fields.push(("rows", Json::String(names("rack", "kind"))));
    }
    if !list("lfos").is_empty() {
        fields.push(("lfos", Json::Number(list("lfos").len() as f64)));
    }
    if !list("palette").is_empty() {
        fields.push(("columns", Json::Number(list("palette").len() as f64)));
    }
    fields
}

fn file(asked: &str, path: &str, bytes: u64, look: Look, stopped: &AtomicBool) -> Result<Json, String> {
    let mut fields = vec![("path", text(asked)), ("bytes", Json::Number(bytes as f64))];
    match browser::kind(path, false) {
        Some(Kind::Wave) if look.at.is_some() => return Err(format!("{asked} is a wave; {UNPLACED}")),
        Some(Kind::Wave) => {
            fields.insert(1, ("kind", text("wave")));
            if let Some((rate, channels, seconds)) = wave_header(path) {
                fields.extend([("sampleRateHz", Json::Number(rate)), ("channels", Json::Number(channels)), ("seconds", Json::Number(seconds))]);
            }
        }
        Some(Kind::Midi) => {
            fields.insert(1, ("kind", text("midi")));
            let parts = parts_of(path).ok_or_else(|| format!("{asked} would not read as a MIDI file"))?;
            if let Some(description) = harmony::described(&parts, None) {
                fields.push(("description", Json::String(description)));
            }
            let stem = Path::new(path).file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
            let mut parts = Json::Array(parts.iter().map(|part| clip_to_json(&Clip::midi(0, part.label(stem), part.notes.clone(), part.length))).collect());
            if look.at.is_some() {
                fields.extend(part(object(vec![("parts", parts)]), asked, look, None)?);
            } else {
                if !look.notes {
                    path::fold(&mut parts, "parts", Some(asked), true, false);
                }
                fields.push(("parts", parts));
            }
        }
        Some(Kind::Document) => {
            let skimmed = skim::read(path, MOST_DOCUMENT_BYTES, stopped).map_err(|refusal| unskimmed(asked, refusal))?;
            let left = left_out(&skimmed);
            let json = skimmed.json;
            let kind = match Document::from_json(&json) {
                Some(Document::Project(_)) => "project",
                Some(Document::Preset(_)) => "preset",
                None => "json",
            };
            fields.insert(1, ("kind", text(kind)));
            fields.extend(part(json, asked, look, left.as_deref())?);
        }
        Some(Kind::Folder) | None => return Err(format!("{asked} is not a wave, MIDI file or JSON document")),
    }
    Ok(object(fields))
}

fn part(root: Json, asked: &str, look: Look, left: Option<&str>) -> Result<Vec<(&'static str, Json)>, String> {
    let mut steps = path::steps(look.at.unwrap_or_default());
    path::pinned(&mut steps, &root).map_err(|_| format!("No track in {asked} has the id {}; library with this path and no at gives each track's id, and tracks/0 names the first track by its index", steps[1]))?;
    if path::locate(&root, &steps).is_none() {
        let missing = path::missing(&root, &steps);
        return Err(match left {
            Some(left) => format!("{missing}; {left}"),
            None => missing,
        });
    }
    let notes = look.notes || steps.iter().any(|step| step == "clips");
    let (found, outlined) = path::shown(root, &steps, Some(asked), notes, look.outline);
    let mut fields = Vec::new();
    if !steps.is_empty() {
        fields.push(("at", Json::String(path::joined(&steps))));
    }
    if let Some(whole) = outlined {
        fields.push(("outlined", Json::String(format!("{whole} bytes whole, past the {} a reply holds; give a folded line's path as at for that part whole, or notes true for all of it whole", super::MOST_REPLY_BYTES))));
    }
    if let Some(left) = left {
        fields.push(("leftOut", text(left)));
    }
    fields.push((if steps.is_empty() { "document" } else { "value" }, found));
    Ok(fields)
}

fn unskimmed(asked: &str, refusal: skim::Refusal) -> String {
    match refusal {
        skim::Refusal::Unread => format!("{asked} would not read"),
        skim::Refusal::Unformed => format!("{asked} is not JSON"),
        skim::Refusal::Over => format!("{asked} holds over {} MB beside its waves' samples and saved versions, the most library reads of one document; for a project, ask the user to open it, then use read", MOST_DOCUMENT_BYTES >> 20),
        skim::Refusal::Stopped => format!("{asked} was still being read when the call was stopped"),
    }
}

fn left_out(skimmed: &skim::Skimmed) -> Option<String> {
    let mut left = Vec::new();
    if skimmed.told > 0 {
        left.push(format!("the samples of {}, each listed under waves by its seconds and sampleFormat", counted(skimmed.told, "wave")));
    }
    if !skimmed.unsound.is_empty() {
        let rest = skimmed.unsound.len().saturating_sub(MOST_NAMED);
        let more = if rest > 0 { format!(" and {rest} more") } else { String::new() };
        left.push(format!("the samples of {}, which the app would not load: {}{more}", counted(skimmed.unsound.len(), "wave"), skimmed.unsound[..skimmed.unsound.len() - rest].join(", ")));
    }
    match skimmed.versions {
        Some(Some(count)) => left.push(format!("versions, {}", counted(count, "saved snapshot"))),
        Some(None) => left.push(String::from("versions")),
        None => {}
    }
    (!left.is_empty()).then(|| format!("held in the file but left out of the document here: {}", left.join("; ")))
}

fn wave_header(path: &str) -> Option<(f64, f64, f64)> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut riff = [0u8; 12];
    file.read_exact(&mut riff).ok()?;
    if riff[..4] != *b"RIFF" || riff[8..] != *b"WAVE" {
        return None;
    }
    let (mut format, mut data) = (None, None);
    for _ in 0..MOST_CHUNKS {
        if format.is_some() && data.is_some() {
            break;
        }
        let mut head = [0u8; 8];
        file.read_exact(&mut head).ok()?;
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let mut skip = i64::from(size) + i64::from(size & 1);
        if head[..4] == *b"fmt " && size >= 16 {
            let mut body = [0u8; 16];
            file.read_exact(&mut body).ok()?;
            format = Some((u16::from_le_bytes([body[2], body[3]]), u32::from_le_bytes([body[4], body[5], body[6], body[7]]), u16::from_le_bytes([body[14], body[15]])));
            skip -= 16;
        } else if head[..4] == *b"data" {
            data = Some(size);
        }
        file.seek(SeekFrom::Current(skip)).ok()?;
    }
    let ((channels, rate, bits), data) = (format?, data?);
    let frame = usize::from(channels) * usize::from(bits.max(8)) / 8;
    (frame > 0 && rate > 0).then(|| (f64::from(rate), f64::from(channels), f64::from(data) / frame as f64 / f64::from(rate)))
}

fn shelf_of<'a>(shelves: &'a [Shelf], path: &str, follow: bool) -> Result<(&'a Shelf, bool), String> {
    within(shelves, path, follow)?.ok_or_else(|| format!("{path} is outside the browser's folders; {}", allowed(path)))
}

fn within<'a>(shelves: &'a [Shelf], path: &str, follow: bool) -> Result<Option<(&'a Shelf, bool)>, String> {
    let given = Path::new(path);
    if !given.is_absolute() || given.components().any(|part| matches!(part, Component::ParentDir | Component::CurDir)) {
        return Err(format!("{path} is not an absolute browser path; join entries to their listing's path"));
    }
    absent(shelves, path)?;
    let real = if follow { resolved(given) } else { given.parent().and_then(resolved).zip(given.file_name()).map(|(parent, name)| parent.join(name)) };
    Ok(real.and_then(|real| shelves.iter().find_map(|shelf| std::fs::canonicalize(&shelf.path).ok().filter(|root| real.starts_with(root)).map(|root| (shelf, root == real)))))
}

fn allowed(path: &str) -> String {
    format!("library with add true and path {} asks the user to allow it", if Path::new(path).is_dir() { String::from(path) } else { parent(path) })
}

fn absent(shelves: &[Shelf], path: &str) -> Result<(), String> {
    let under = |root: &str| path == root || path.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'));
    match shelves.iter().find(|shelf| under(shelf.path.trim_end_matches('/')) && !Path::new(&shelf.path).is_dir()) {
        Some(shelf) => Err(format!("{} ({}) is {MISSING}", shelf.name, shelf.path)),
        None => Ok(()),
    }
}

fn resolved(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok().or_else(|| Some(resolved(path.parent()?)?.join(path.file_name()?)))
}

fn writable(shelves: &[Shelf], path: &str) -> Result<(), String> {
    let (shelf, root) = shelf_of(shelves, path, false)?;
    if shelf.fixed {
        return Err(format!("{} is a Factory folder, which stays as it is", shelf.name));
    }
    if root {
        return Err(format!("{path} is a browser folder and stays; its contents can move"));
    }
    Ok(())
}

pub(super) fn renamed(shelves: &[Shelf], path: &str, name: &str) -> Result<String, String> {
    writable(shelves, path)?;
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return Err(String::from("name is a file name alone, not hidden, no slash; move changes folder"));
    }
    let extension = |file: &str| Path::new(file).extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
    if let Some(own) = extension(path).filter(|_| !Path::new(path).is_dir())
        && extension(name).as_ref() != Some(&own)
    {
        return Err(format!("name ends in the file's own .{own}, as renaming in the browser keeps it, so the file stays the kind it is"));
    }
    clear(path, &Path::new(path).with_file_name(name))
}

pub(super) fn relocated(shelves: &[Shelf], path: &str, folder: &str) -> Result<String, String> {
    writable(shelves, path)?;
    let (shelf, _) = shelf_of(shelves, folder, true)?;
    if shelf.fixed {
        return Err(format!("{} is a Factory folder, which takes nothing", shelf.name));
    }
    let name = Path::new(path).file_name().ok_or_else(|| format!("{path} has no file name"))?;
    let landing = clear(path, &Path::new(folder).join(name))?;
    if Path::new(folder).starts_with(path) {
        return Err(format!("{path} is a folder and {folder} lies inside it, so it cannot move there"));
    }
    std::fs::create_dir_all(folder).map_err(|error| format!("{folder} could not be made: {error}"))?;
    Ok(landing)
}

fn clear(from: &str, to: &Path) -> Result<String, String> {
    let landing = to.to_str().map(String::from).ok_or_else(|| String::from("The new path is not text"))?;
    if !Path::new(from).exists() {
        return Err(format!("{from} is not there"));
    }
    if to.exists() && landing != from {
        return Err(format!("{landing} is already there"));
    }
    Ok(landing)
}

fn free(shelves: &[Shelf], path: &str) -> Result<(), String> {
    writable(shelves, path)?;
    if std::fs::symlink_metadata(path).is_ok() {
        return Err(format!("{path} is already there; trash it first, or pick another name"));
    }
    Ok(())
}

pub(super) fn ownable(shelves: &[Shelf], path: &str) -> Result<(), String> {
    if within(shelves, path, false)?.is_none() {
        return Err(format!("{path} is outside the browser's folders, and a save makes its path the project's file, so it must lie under one: {}. Or pass fetch true with it for a copy alone, which needs no folder prompt and never becomes the project's file: the app then holds the copy and the reply gives its URL, which a plain GET, as curl -o, saves there", allowed(path)));
    }
    free(shelves, path)
}

pub(super) fn replaceable(shelves: &[Shelf], path: &str) -> Result<bool, String> {
    if within(shelves, path, false)?.is_none() {
        return Err(format!("{path} is outside the browser's folders; pass fetch true with it, which needs no folder prompt: the app then holds the preset and the reply gives its URL, which a plain GET, as curl -o, saves over any file there. Or {}", allowed(path)));
    }
    writable(shelves, path)?;
    match std::fs::symlink_metadata(path) {
        Err(_) => Ok(false),
        Ok(found) if found.is_file() && described(path).first().and_then(|(_, kind)| kind.as_str()) == Some("preset") => Ok(true),
        Ok(_) => Err(format!("{path} is there and is not a preset; overwrite replaces a preset alone")),
    }
}

pub(super) fn housed(path: &str) -> Result<Option<String>, String> {
    let folder = parent(path);
    if Path::new(&folder).is_dir() {
        return Ok(None);
    }
    let standing = std::iter::successors(Path::new(&folder).parent(), |above| above.parent()).find(|above| above.is_dir()).and_then(Path::to_str).map(String::from);
    std::fs::create_dir_all(&folder).map_err(|error| format!("{folder} could not be made: {error}"))?;
    Ok(standing)
}

pub(super) fn landable(shelves: &[Shelf], path: &str) -> Result<(), String> {
    if within(shelves, path, false)?.is_none() {
        return Err(format!("{path} is outside the browser's folders; pass fetch true with it, which needs no folder prompt: the app then holds the file and the reply gives its URL, which a plain GET, as curl -o, saves there. Or {}", allowed(path)));
    }
    free(shelves, path)
}

pub(super) fn wave_in(shelves: &[Shelf], path: &str, base: &str, taken: &str) -> Result<(), String> {
    if browser::kind(path, false) != Some(Kind::Wave) {
        return Err(format!("{path} is not a .wav file"));
    }
    if within(shelves, path, true)?.is_none() {
        return Err(format!("{path} is outside the browser's folders; send the file itself, which needs no folder prompt: {} replies with a handle as upload, and {taken}. Or {}", hold::recipe(base, path), allowed(path)));
    }
    if !Path::new(path).is_file() {
        return Err(format!("{path} is not there"));
    }
    Ok(())
}

pub(super) fn parent(path: &str) -> String {
    Path::new(path).parent().and_then(Path::to_str).map_or_else(|| String::from(path), String::from)
}

pub(super) fn trashable(shelves: &[Shelf], path: &str) -> Result<(), String> {
    writable(shelves, path)?;
    if !Path::new(path).exists() {
        return Err(format!("{path} is not there"));
    }
    Ok(())
}
