use crate::base64::Tally;
use crate::wav::{Depth, Wave};
use sdk::json::{self, Json};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::sync::atomic::{AtomicBool, Ordering};

const WINDOW: usize = 1 << 20;
const GLANCE: usize = 1 << 12;
const KIND: &str = "kind";
const WAVES: &str = "waves";
const VERSIONS: &str = "versions";
const UNNAMED: &str = "one unnamed";

#[derive(Clone, Copy)]
pub(super) enum Refusal {
    Unread,
    Unformed,
    Over,
    Stopped,
}

pub(super) struct Skimmed {
    pub(super) json: Json,
    pub(super) told: usize,
    pub(super) unsound: Vec<String>,
    pub(super) versions: Option<Option<usize>>,
}

pub(super) fn read(path: &str, most: u64, stopped: &AtomicBool) -> Result<Skimmed, Refusal> {
    let mut skim = Skim::open(path, WINDOW, most, stopped).ok_or(Refusal::Unread)?;
    let json = skim.value(Within::Root).filter(|_| skim.ended());
    match (skim.stream.refusal, json) {
        (Some(refusal), _) => Err(refusal),
        (None, None) => Err(Refusal::Unformed),
        (None, Some(_)) if skim.stream.kept() > most => Err(Refusal::Over),
        (None, Some(json)) => Ok(Skimmed { json, told: skim.told, unsound: skim.unsound, versions: skim.versions }),
    }
}

pub(super) fn kind(path: &str, most: u64) -> Option<String> {
    let stopped = AtomicBool::new(false);
    let mut skim = Skim::open(path, GLANCE, most, &stopped)?;
    skim.kind()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Root,
    Waves,
    Wave,
    Kept,
    Skimmed,
}

impl Within {
    fn inside(self, key: Option<&str>) -> Within {
        match (self, key) {
            (Within::Skimmed, _) => Within::Skimmed,
            (Within::Root, Some(WAVES)) => Within::Waves,
            (Within::Waves, None) => Within::Wave,
            _ => Within::Kept,
        }
    }
}

struct Stream<'a> {
    file: File,
    stopped: &'a AtomicBool,
    window: Vec<u8>,
    at: usize,
    sound: usize,
    filled: usize,
    passed: u64,
    aside: u64,
    apart: Option<u64>,
    most: u64,
    refusal: Option<Refusal>,
}

impl Stream<'_> {
    fn place(&self) -> u64 {
        self.passed + self.at as u64
    }

    fn kept(&self) -> u64 {
        self.apart.unwrap_or_else(|| self.place()) - self.aside
    }

    fn peek(&mut self) -> Option<u8> {
        if self.at == self.sound && !self.refill() {
            return None;
        }
        Some(self.window[self.at])
    }

    fn step(&mut self) {
        self.at += 1;
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.at += 1;
        }
        found
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }

    fn near(&self) -> &[u8] {
        &self.window[self.at..self.sound]
    }

    fn pass(&mut self, count: usize) {
        self.at += count;
    }

    fn refuse(&mut self, refusal: Refusal) -> bool {
        self.refusal = Some(refusal);
        false
    }

    fn refill(&mut self) -> bool {
        if self.refusal.is_some() {
            return false;
        }
        if self.stopped.load(Ordering::Relaxed) {
            return self.refuse(Refusal::Stopped);
        }
        if self.kept() > self.most {
            return self.refuse(Refusal::Over);
        }
        self.window.copy_within(self.sound..self.filled, 0);
        self.passed += self.sound as u64;
        self.filled -= self.sound;
        (self.at, self.sound) = (0, 0);
        while self.sound == 0 {
            match self.file.read(&mut self.window[self.filled..]) {
                Ok(0) if self.filled == 0 => return false,
                Ok(0) => return self.refuse(Refusal::Unread),
                Ok(read) => self.filled += read,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return self.refuse(Refusal::Unread),
            }
            self.sound = match std::str::from_utf8(&self.window[..self.filled]) {
                Ok(_) => self.filled,
                Err(broken) if broken.error_len().is_none() => broken.valid_up_to(),
                Err(_) => return self.refuse(Refusal::Unread),
            };
        }
        true
    }
}

struct Skim<'a> {
    stream: Stream<'a>,
    depth: usize,
    told: usize,
    unsound: Vec<String>,
    versions: Option<Option<usize>>,
}

impl<'a> Skim<'a> {
    fn open(path: &str, window: usize, most: u64, stopped: &'a AtomicBool) -> Option<Skim<'a>> {
        let file = File::open(path).ok()?;
        let stream = Stream { file, stopped, window: vec![0; window], at: 0, sound: 0, filled: 0, passed: 0, aside: 0, apart: None, most, refusal: None };
        Some(Skim { stream, depth: 0, told: 0, unsound: Vec::new(), versions: None })
    }

    fn ended(&mut self) -> bool {
        self.stream.skip_ws();
        self.stream.peek().is_none()
    }

    fn kind(&mut self) -> Option<String> {
        self.stream.skip_ws();
        if !self.stream.eat(b'{') {
            return None;
        }
        loop {
            self.stream.skip_ws();
            let key = self.text(true)?;
            self.stream.skip_ws();
            if !self.stream.eat(b':') {
                return None;
            }
            if key == KIND {
                return self.value(Within::Kept)?.as_str().map(String::from);
            }
            self.value(Within::Skimmed)?;
            self.stream.skip_ws();
            if !self.stream.eat(b',') {
                return None;
            }
        }
    }

    fn value(&mut self, within: Within) -> Option<Json> {
        self.stream.skip_ws();
        match self.stream.peek()? {
            b'{' => self.object(within),
            b'[' => self.array(within),
            b'"' => self.text(within != Within::Skimmed).map(Json::String),
            b't' => self.word("true").then_some(Json::Bool(true)),
            b'f' => self.word("false").then_some(Json::Bool(false)),
            b'n' => self.word("null").then_some(Json::Null),
            _ => self.number(),
        }
    }

    fn deeper(&mut self) -> Option<()> {
        self.depth += 1;
        (self.depth <= json::DEPTH).then_some(())
    }

    fn aside<T>(&mut self, read: fn(&mut Self) -> Option<T>) -> Option<T> {
        let from = self.stream.place();
        self.stream.apart = Some(from);
        let value = read(self)?;
        self.stream.aside += self.stream.place() - from;
        self.stream.apart = None;
        Some(value)
    }

    fn object(&mut self, within: Within) -> Option<Json> {
        self.deeper()?;
        if !self.stream.eat(b'{') {
            return None;
        }
        let keep = within != Within::Skimmed;
        let mut fields = Vec::new();
        let mut sampled: Vec<(Depth, Option<Tally>)> = Vec::new();
        self.stream.skip_ws();
        if !self.stream.eat(b'}') {
            loop {
                self.stream.skip_ws();
                let key = self.text(keep)?;
                self.stream.skip_ws();
                if !self.stream.eat(b':') {
                    return None;
                }
                let depth = if within == Within::Wave { Depth::keyed(&key) } else { None };
                if let Some(depth) = depth {
                    let tally = self.aside(Self::samples)?;
                    if sampled.iter().all(|(known, _)| *known != depth) {
                        sampled.push((depth, tally));
                    }
                } else if within == Within::Root && key == VERSIONS {
                    let count = self.aside(Self::snapshots)?;
                    self.versions = self.versions.or(Some(count));
                } else {
                    let value = self.value(within.inside(Some(&key)))?;
                    if keep {
                        fields.push((key, value));
                    }
                }
                self.stream.skip_ws();
                if !self.stream.eat(b',') {
                    break;
                }
            }
            if !self.stream.eat(b'}') {
                return None;
            }
        }
        self.depth -= 1;
        Some(self.outlined(fields, &sampled))
    }

    fn outlined(&mut self, fields: Vec<(String, Json)>, sampled: &[(Depth, Option<Tally>)]) -> Json {
        let entry = Json::Object(fields);
        if sampled.is_empty() {
            return entry;
        }
        let first = sampled.iter().filter_map(|(depth, tally)| Some((*depth, tally.as_ref()?))).min_by_key(|(depth, _)| *depth);
        match first.and_then(|(depth, tally)| Wave::outline(&entry, depth, tally.bytes()?)) {
            Some(outline) => {
                self.told += 1;
                outline
            }
            None => {
                self.unsound.push(entry.get("name").and_then(Json::as_str).map_or_else(|| String::from(UNNAMED), String::from));
                entry
            }
        }
    }

    fn list(&mut self, mut item: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        self.deeper()?;
        if !self.stream.eat(b'[') {
            return None;
        }
        self.stream.skip_ws();
        if !self.stream.eat(b']') {
            loop {
                item(self)?;
                self.stream.skip_ws();
                if !self.stream.eat(b',') {
                    break;
                }
            }
            if !self.stream.eat(b']') {
                return None;
            }
        }
        self.depth -= 1;
        Some(())
    }

    fn array(&mut self, within: Within) -> Option<Json> {
        let inner = within.inside(None);
        let mut items = Vec::new();
        self.list(|skim| {
            let item = skim.value(inner)?;
            if inner != Within::Skimmed {
                items.push(item);
            }
            Some(())
        })?;
        Some(Json::Array(items))
    }

    fn snapshots(&mut self) -> Option<Option<usize>> {
        self.stream.skip_ws();
        if self.stream.peek()? != b'[' {
            return self.value(Within::Skimmed).map(|_| None);
        }
        let mut count = 0;
        self.list(|skim| {
            count += 1;
            skim.value(Within::Skimmed).map(drop)
        })?;
        Some(Some(count))
    }

    fn samples(&mut self) -> Option<Option<Tally>> {
        self.stream.skip_ws();
        if self.stream.peek()? != b'[' {
            return self.value(Within::Skimmed).map(|_| None);
        }
        let mut tally = Tally::default();
        self.list(|skim| {
            skim.stream.skip_ws();
            if skim.stream.peek()? != b'"' {
                return skim.value(Within::Skimmed).map(drop);
            }
            tally.line();
            skim.string(&mut |run: &[u8]| tally.read(run))
        })?;
        Some(Some(tally))
    }

    fn text(&mut self, keep: bool) -> Option<String> {
        let mut bytes = Vec::new();
        self.string(&mut |run: &[u8]| {
            if keep {
                bytes.extend_from_slice(run);
            }
        })?;
        String::from_utf8(bytes).ok()
    }

    fn string(&mut self, take: &mut dyn FnMut(&[u8])) -> Option<()> {
        if !self.stream.eat(b'"') {
            return None;
        }
        loop {
            match self.stream.peek()? {
                b'"' => {
                    self.stream.step();
                    return Some(());
                }
                b'\\' => {
                    self.stream.step();
                    let mark = self.stream.peek()?;
                    self.stream.step();
                    let told = match mark {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => self.unicode()?,
                        _ => return None,
                    };
                    take(told.encode_utf8(&mut [0; 4]).as_bytes());
                }
                _ => {
                    let near = self.stream.near();
                    let run = near.iter().position(|&byte| matches!(byte, b'"' | b'\\')).unwrap_or(near.len());
                    take(&near[..run]);
                    self.stream.pass(run);
                }
            }
        }
    }

    fn unicode(&mut self) -> Option<char> {
        let mut code = self.hex4()?;
        if (0xD800..0xDC00).contains(&code) {
            let low = (self.stream.eat(b'\\') && self.stream.eat(b'u')).then(|| self.hex4()).flatten()?;
            if !(0xDC00..0xE000).contains(&low) {
                return None;
            }
            code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
        }
        char::from_u32(code)
    }

    fn hex4(&mut self) -> Option<u32> {
        let mut hex = [0; 4];
        for digit in &mut hex {
            *digit = self.stream.peek()?;
            self.stream.step();
        }
        u32::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()
    }

    fn word(&mut self, word: &str) -> bool {
        word.bytes().all(|byte| self.stream.eat(byte))
    }

    fn number(&mut self) -> Option<Json> {
        let mut digits = String::new();
        while let Some(byte) = self.stream.peek().filter(|&byte| byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E')) {
            digits.push(char::from(byte));
            self.stream.step();
        }
        digits.parse::<f64>().ok().filter(|number| number.is_finite()).map(Json::Number)
    }
}
