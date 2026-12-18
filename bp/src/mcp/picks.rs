use super::write::Placed;
use super::{aim, bands, path};
use crate::arp::MidiRow;
use sdk::division::Division;
use sdk::json::{self, Json};
use sdk::param::Knob;
use sdk::schema::TEXT;

const ONE_OF: &str = "one of ";
const ANY_OF: &str = "; any of ";
const VALUE: &str = "value";
const INSERT: &str = "insert";
const RACK: &str = "rack";
const PRESET: &str = "preset";
const KIND: &str = "kind";
const CORE: &str = "core";

type Knobs = Option<(&'static [Knob], usize)>;

enum Spelled {
    Taken,
    Named(Json),
    Refused,
}

struct Settling<'a> {
    kinds: &'a dyn Fn(&str) -> Option<String>,
    kept: Vec<Placed>,
}

pub(super) fn settled(asked: &mut Json, at: &[String], document: &Json, manual: &Json, kinds: &dyn Fn(&str) -> Option<String>) -> Vec<Placed> {
    let mut settling = Settling { kinds, kept: Vec::new() };
    let defaulted = path::defaulted(document, at, manual);
    if let Some(value) = asked.get_mut(VALUE) {
        match value {
            Json::Null => {}
            Json::Object(_) | Json::Array(_) => settling.replaced(value, at, &defaulted, manual),
            _ => settling.keyed(value, at, &defaulted, manual),
        }
    }
    if let Some(row @ Json::Object(_)) = asked.get_mut(INSERT) {
        settling.inserted(row, at, &defaulted, manual);
    }
    settling.kept
}

pub(super) fn refused(line: &str, sent: &Json) -> Option<String> {
    let options = options(line)?;
    matches!(spelled(sent, &options, None), Some(Spelled::Refused)).then(|| offered(&options))
}

fn options(line: &str) -> Option<Vec<&str>> {
    let text = line.strip_prefix(TEXT);
    let line = text.unwrap_or(line);
    let listed = line.strip_prefix(ONE_OF).or_else(|| line.split_once(ANY_OF).map(|(_, rest)| rest))?;
    let options: Vec<&str> = listed.split([';', ':']).next()?.split(',').map(str::trim).filter(|option| !option.is_empty()).collect();
    let worded = text.is_some() || options.iter().any(|option| option.parse::<f64>().is_err());
    (worded && !options.is_empty()).then_some(options)
}

fn offered(options: &[&str]) -> String {
    options.iter().map(|option| format!("\"{option}\"")).collect::<Vec<_>>().join(", ")
}

fn spelled(sent: &Json, options: &[&str], knob: Option<&Knob>) -> Option<Spelled> {
    let text = match sent {
        Json::String(text) if taken(options, text) => return Some(Spelled::Taken),
        Json::String(text) => text.clone(),
        Json::Number(number) => json::number(*number),
        Json::Bool(flag) => flag.to_string(),
        _ => return None,
    };
    if let Some(option) = options.iter().find(|option| option.eq_ignore_ascii_case(&text)) {
        return Some(Spelled::Named(Json::from(*option)));
    }
    Some(knob.and_then(|knob| knob.named(&text)).map_or(Spelled::Refused, |named| Spelled::Named(named.clone())))
}

fn taken(options: &[&str], text: &str) -> bool {
    options.contains(&text) || (options.iter().all(|option| Division::from_name(option).is_some()) && Division::from_name(text).is_some())
}

impl Settling<'_> {
    fn keyed(&mut self, value: &mut Json, at: &[String], document: &Json, manual: &Json) {
        let Some(line) = line_at(manual, document, at) else {
            return;
        };
        let Some(options) = options(line) else {
            return;
        };
        match spelled(value, &options, knob(self.row_of(document, at, value), at)) {
            Some(Spelled::Named(named)) => *value = named,
            Some(Spelled::Refused) => {
                let (still, held) = match (path::locate(document, at), path::default_of(line).filter(|default| options.contains(default))) {
                    (Some(held), _) => (path::short(held), held.clone()),
                    (None, Some(default)) => (format!("the default {default}"), Json::from(default)),
                    (None, None) => (String::from("none"), Json::Null),
                };
                self.kept.push((at.to_vec(), format!(": sent {}, kept {still}; send one of {}", path::short(value), offered(&options))));
                *value = held;
            }
            Some(Spelled::Taken) | None => {}
        }
    }

    fn replaced(&mut self, value: &mut Json, at: &[String], document: &Json, manual: &Json) {
        let entry = match at.split_last() {
            Some((last, list)) if last.parse::<usize>().is_ok() => match path::manual_at(manual, document, list) {
                Some(Some(shapes @ Json::Array(_))) => self.shaped(shapes, value),
                _ => path::manual_at(manual, document, at).flatten(),
            },
            _ => path::manual_at(manual, document, at).flatten(),
        };
        if let Some(entry) = entry {
            let knobs = self.row_of(document, at, value);
            self.walk(value, entry, &mut at.to_vec(), knobs);
        }
    }

    fn inserted(&mut self, row: &mut Json, at: &[String], document: &Json, manual: &Json) {
        let list = match bands::band_path(at) {
            Some((row_at, _)) => &row_at[..row_at.len() - 1],
            None => &at[..at.len().saturating_sub(1)],
        };
        let Some(Some(shapes)) = path::manual_at(manual, document, list) else {
            return;
        };
        let Some(entry) = self.shaped(shapes, row) else {
            return;
        };
        let knobs = self.kind_of(row).filter(|_| list.last().is_some_and(|step| step == RACK)).map(|kind| (knobs_of(&kind), at.len()));
        self.walk(row, entry, &mut at.to_vec(), knobs);
    }

    fn walk(&mut self, value: &mut Json, entry: &Json, at: &mut Vec<String>, knobs: Knobs) {
        match (value, entry) {
            (Json::Object(fields), Json::Object(_)) => {
                let preset = fields.iter().any(|(key, _)| key == PRESET);
                let mut gone = Vec::new();
                for (index, (key, item)) in fields.iter_mut().enumerate() {
                    let Some(inner) = entry.get(key) else {
                        continue;
                    };
                    at.push(key.clone());
                    let dropped = match (key.as_str(), &mut *item, inner) {
                        (RACK, Json::Array(rows), Json::Array(_)) => {
                            self.racked(rows, inner, at);
                            false
                        }
                        (_, Json::Object(_) | Json::Array(_), _) => {
                            self.walk(item, inner, at, knobs);
                            false
                        }
                        (_, _, Json::String(line)) => self.settle(item, line, knob(knobs, at), preset.then_some(&*at)),
                        _ => false,
                    };
                    if dropped {
                        gone.push(index);
                    }
                    at.pop();
                }
                for index in gone.into_iter().rev() {
                    fields.remove(index);
                }
            }
            (Json::Array(items), Json::Array(_)) => {
                for (index, item) in items.iter_mut().enumerate() {
                    if let Some(shape) = self.shaped(entry, item) {
                        at.push(index.to_string());
                        self.walk(item, shape, at, knobs);
                        at.pop();
                    }
                }
            }
            (Json::Array(items), Json::String(line)) => {
                let Some(options) = options(line) else {
                    return;
                };
                for (index, item) in items.iter_mut().enumerate() {
                    at.push(index.to_string());
                    if let Some(Spelled::Named(named @ Json::String(_))) = spelled(item, &options, knob(knobs, at)) {
                        *item = named;
                    }
                    at.pop();
                }
            }
            _ => {}
        }
    }

    fn settle(&mut self, value: &mut Json, line: &str, knob: Option<&Knob>, beside: Option<&[String]>) -> bool {
        let Some(options) = options(line) else {
            return false;
        };
        match (spelled(value, &options, knob), beside) {
            (Some(Spelled::Named(named)), _) => {
                *value = named;
                false
            }
            (Some(Spelled::Refused), Some(at)) => {
                self.kept.push((at.to_vec(), format!(": sent {}, kept the preset's; send one of {}", path::short(value), offered(&options))));
                true
            }
            _ => false,
        }
    }

    fn racked(&mut self, rows: &mut [Json], entry: &Json, at: &mut Vec<String>) {
        for (index, row) in rows.iter_mut().enumerate() {
            let Some(shape) = self.shaped(entry, row) else {
                continue;
            };
            at.push(index.to_string());
            let knobs = self.kind_of(row).map(|kind| (knobs_of(&kind), at.len()));
            self.walk(row, shape, at, knobs);
            at.pop();
        }
    }

    fn kind_of(&self, row: &Json) -> Option<String> {
        row.get(KIND).and_then(Json::as_str).map(String::from).or_else(|| row.get(PRESET).and_then(Json::as_str).and_then(self.kinds))
    }

    fn shaped<'m>(&self, list: &'m Json, row: &Json) -> Option<&'m Json> {
        match (row.get(KIND), self.kind_of(row)) {
            (None, Some(kind)) => path::shape(list, &Json::Object(vec![(String::from(KIND), Json::from(kind.as_str()))])),
            _ => path::shape(list, row),
        }
    }

    fn row_of(&self, document: &Json, at: &[String], value: &Json) -> Knobs {
        let start = (1..at.len()).rev().find(|&index| at[index - 1] == RACK && at[index].parse::<usize>().is_ok())? + 1;
        let row = if start == at.len() { value } else { path::locate(document, &at[..start])? };
        Some((knobs_of(&self.kind_of(row)?), start))
    }
}

fn line_at<'a>(manual: &'a Json, document: &Json, at: &[String]) -> Option<&'a str> {
    if let Some(Some(Json::String(line))) = path::manual_at(manual, document, at) {
        return Some(line);
    }
    let (last, list) = at.split_last()?;
    last.parse::<usize>().ok()?;
    path::manual_at(manual, document, list)??.as_str()
}

fn knobs_of(kind: &str) -> &'static [Knob] {
    match kind {
        MidiRow::KIND => MidiRow::faced(),
        CORE => coresynth::params::labelled(),
        _ => fx::Kind::from_name(kind).map(fx::Kind::faced).unwrap_or_default(),
    }
}

fn knob(knobs: Knobs, at: &[String]) -> Option<&'static Knob> {
    let (knobs, start) = knobs?;
    let dotted = aim::dotted(at.get(start..)?);
    knobs.iter().find(|knob| knob.path == dotted)
}
