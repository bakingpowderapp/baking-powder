use super::{FETCH, UPLOAD, object};
use sdk::json::Json;
use std::collections::VecDeque;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(super) const MOST_UPLOAD_BYTES: usize = 1 << 30;
const MOST_HELD: usize = 8;
const MOST_HELD_BYTES: usize = 1 << 30;
const GIGABYTE: usize = 1 << 30;

struct Kept {
    id: String,
    name: String,
    bytes: Arc<Vec<u8>>,
}

#[derive(Default)]
struct Pile {
    kept: VecDeque<Kept>,
}

impl Pile {
    fn push(&mut self, name: String, bytes: Vec<u8>) -> (String, Vec<Kept>) {
        let id = std::iter::repeat_with(token).find(|id| self.find(id).is_none()).unwrap_or_default();
        self.kept.push_back(Kept { id: id.clone(), name, bytes: Arc::new(bytes) });
        let mut dropped = Vec::new();
        while self.kept.len() > 1 && (self.kept.len() > MOST_HELD || self.kept.iter().map(|kept| kept.bytes.len()).sum::<usize>() > MOST_HELD_BYTES) {
            dropped.extend(self.kept.pop_front());
        }
        (id, dropped)
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.kept.iter().position(|kept| kept.id == id)
    }
}

fn token() -> String {
    format!("{:012x}", RandomState::new().hash_one(0u8) >> 16)
}

fn open(pile: &Mutex<Pile>) -> MutexGuard<'_, Pile> {
    pile.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct Held {
    uploads: Mutex<Pile>,
    exports: Mutex<Pile>,
}

pub struct Fetch {
    pub url: String,
    pub bytes: usize,
    name: String,
    displaced: Vec<(String, String)>,
}

impl Fetch {
    pub fn told(&self) -> String {
        format!("held in the app, {} bytes: curl -o {} {} saves it, a plain GET of that URL, which works {}{}", self.bytes, quoted(&self.name), quoted(&self.url), Fetch::lasting(), self.displacing())
    }

    pub fn lasting() -> String {
        format!("until newer held files displace it, {MOST_HELD} staying and {} GB in all", MOST_HELD_BYTES / GIGABYTE)
    }

    pub fn displaced(&self) -> impl Iterator<Item = &str> {
        self.displaced.iter().map(|(_, url)| url.as_str())
    }

    fn displacing(&self) -> String {
        let named: Vec<String> = self.displaced.iter().map(|(name, url)| format!("{name} at {}", quoted(url))).collect();
        let listed = match named.as_slice() {
            [] => return String::new(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        };
        format!("; holding it displaced {listed}, no longer held, so a GET there now fails")
    }
}

impl Held {
    pub(super) fn upload(&self, name: String, bytes: Vec<u8>) -> Json {
        let size = bytes.len();
        let (id, dropped) = open(&self.uploads).push(name.clone(), bytes);
        let mut fields = vec![("upload", Json::String(id.clone())), ("name", Json::String(name)), ("bytes", Json::Number(size as f64))];
        if !dropped.is_empty() {
            fields.push(("dropped", Json::Array(dropped.iter().map(|gone| Json::String(gone.id.clone())).collect())));
        }
        fields.push(("next", Json::String(format!("import with upload {id}, or a write with it as a clip's wave.upload, imports it and releases it; until then it is held in memory, {MOST_HELD} uploads at most and {} GB in all, the oldest dropped", MOST_HELD_BYTES / GIGABYTE))));
        object(fields)
    }

    pub fn waiting(&self, handle: &str) -> Result<(), String> {
        open(&self.uploads).find(handle).map(|_| ()).ok_or_else(|| gone(handle))
    }

    pub fn uploaded(&self, handle: &str) -> Result<(String, Arc<Vec<u8>>), String> {
        let mut uploads = open(&self.uploads);
        let found = uploads.find(handle).and_then(|at| uploads.kept.remove(at));
        found.map(|kept| (kept.name, kept.bytes)).ok_or_else(|| gone(handle))
    }

    pub fn sent(&self, handle: &str) -> Result<(String, Arc<Vec<u8>>), String> {
        let uploads = open(&self.uploads);
        let found = uploads.find(handle).map(|at| (uploads.kept[at].name.clone(), Arc::clone(&uploads.kept[at].bytes)));
        found.ok_or_else(|| gone(handle))
    }

    pub fn release(&self, handle: &str) {
        let mut uploads = open(&self.uploads);
        if let Some(at) = uploads.find(handle) {
            uploads.kept.remove(at);
        }
    }

    pub fn export(&self, base: &str, name: &str, bytes: Vec<u8>) -> Fetch {
        let size = bytes.len();
        let (id, dropped) = open(&self.exports).push(String::from(name), bytes);
        let url = |id: &str, name: &str| format!("{base}{FETCH}/{id}/{}", spelled(name));
        let displaced = dropped.iter().map(|gone| (gone.name.clone(), url(&gone.id, &gone.name))).collect();
        Fetch { url: url(&id, name), bytes: size, name: String::from(name), displaced }
    }

    pub(super) fn fetch(&self, id: &str) -> Result<(String, Arc<Vec<u8>>), String> {
        let exports = open(&self.exports);
        let found = exports.find(id).map(|at| (exports.kept[at].name.clone(), Arc::clone(&exports.kept[at].bytes)));
        found.ok_or_else(|| format!("No file is held at this URL: the app holds the last {MOST_HELD} written with fetch true, {} GB in all, until it quits or its server stops; export, listen or save again", MOST_HELD_BYTES / GIGABYTE))
    }

    pub fn clear(&self) {
        open(&self.uploads).kept.clear();
        open(&self.exports).kept.clear();
    }
}

fn gone(handle: &str) -> String {
    format!("No upload is held as {handle}: an upload stays in memory until an import or a write takes it once, {MOST_HELD} held at most and {} GB in all, the oldest dropped, and none outlives the app or its server; send the file again", MOST_HELD_BYTES / GIGABYTE)
}

pub(super) fn named(asked: &str) -> Option<String> {
    let last: String = asked.rsplit(['/', '\\']).next().unwrap_or_default().chars().filter(|letter| !letter.is_control()).collect();
    let name = last.trim();
    (!name.is_empty() && !name.starts_with('.')).then(|| String::from(name))
}

pub(super) fn recipe(base: &str, path: &str) -> String {
    let name = named(path).unwrap_or_default();
    format!("curl --data-binary @{} {}", quoted(path), quoted(&format!("{base}{UPLOAD}?name={}", spelled(&name))))
}

fn spelled(name: &str) -> String {
    name.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) { String::from(char::from(byte)) } else { format!("%{byte:02X}") }).collect()
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}
