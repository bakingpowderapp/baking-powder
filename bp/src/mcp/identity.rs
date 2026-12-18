use super::path;
use super::write::Edit;
use crate::project::codec::seed_from_json;
use crate::project::{Row, claimed_by_kind, fresh_id, is_track_id};
use sdk::json::Json;

const ID: &str = "id";
const KIND: &str = "kind";
const RACK: &str = "rack";
const TRACKS: &str = "tracks";
const RETURNS: &str = "returns";
const MASTER: &str = "master";
const PRESET: &str = "preset";
const CORE: &str = "core";
const NAME: &str = "name";
const VALUE: &str = "value";
const MIDI: &str = "midi";
const KINDS: [&str; 2] = ["audio", "group"];
pub(super) const DRAWN: &str = "a fresh id, drawn when written";

#[derive(Clone, PartialEq)]
enum Owner {
    Track(String),
    Send(usize),
    Master,
    New,
}

struct Standing {
    id: String,
    kind: String,
    seed: u64,
}

enum Why {
    Held,
    Kind(String),
    Foreign,
    Unread,
}

struct Told {
    sent: String,
    kept: String,
    why: Why,
}

struct Slot {
    at: Vec<String>,
    owner: Owner,
    kind: String,
    sent: Option<Json>,
    seed: u64,
    kept: Option<String>,
    why: Option<Why>,
}

struct Paired {
    id: String,
    named: bool,
}

pub(super) struct Identities<'a> {
    before: &'a Json,
    drawn: Vec<String>,
    told: Vec<Told>,
    pending: Option<(Vec<String>, String)>,
    paired: Vec<Paired>,
    unpaired: Vec<String>,
}

impl<'a> Identities<'a> {
    pub(super) fn of(before: &'a Json) -> Identities<'a> {
        Identities { before, drawn: Vec::new(), told: Vec::new(), pending: None, paired: Vec::new(), unpaired: Vec::new() }
    }

    pub(super) fn paired(&mut self, asked: &mut Json, at: &[String], next: &Json) {
        let list = match (at, asked.get_mut(VALUE)) {
            ([], Some(song)) => song.get_mut(TRACKS),
            ([tracks], Some(list)) if tracks == TRACKS => Some(list),
            _ => None,
        };
        let Some(Json::Array(written)) = list else {
            return;
        };
        let left_out: Vec<usize> = (0..written.len()).filter(|&index| matches!(written[index], Json::Object(_)) && track_id(&written[index]).is_none()).collect();
        if left_out.is_empty() {
            return;
        }
        let standing = tracks_of(next);
        let names: Vec<&str> = standing.iter().filter_map(name_of).collect();
        let mark = |track: &Json| (kind_of(track), name_of(track).and_then(|name| names.iter().position(|known| *known == name)));
        let held: Vec<bool> = standing.iter().map(|track| track_id(track).is_none_or(|id| written.iter().any(|own| track_id(own) == Some(id)))).collect();
        let kin: Vec<(&str, Option<usize>)> = standing.iter().map(mark).collect();
        let marks: Vec<(&str, Option<usize>)> = left_out.iter().map(|&index| mark(&written[index])).collect();
        let found = claimed_by_kind(&kin, &held, &marks, |own, track| own.0 == track.0, |own| own.1.map(|name| name as u64));
        let mut taken = held;
        for (&index, from) in left_out.iter().zip(found) {
            let Some((from, id)) = from.and_then(|from| track_id(&standing[from]).map(|id| (from, id))) else {
                continue;
            };
            taken[from] = true;
            let named = name_of(&written[index]).is_some_and(|name| name_of(&standing[from]) == Some(name));
            if let Json::Object(fields) = &mut written[index] {
                fields.retain(|(key, _)| key != ID);
                fields.insert(0, (String::from(ID), Json::from(id)));
            }
            self.paired.retain(|known| known.id != id);
            self.paired.push(Paired { id: String::from(id), named });
        }
        for (track, _) in standing.iter().zip(taken).filter(|(_, taken)| !taken) {
            if let Some(id) = track_id(track)
                && !self.unpaired.iter().any(|known| known == id)
            {
                self.unpaired.push(String::from(id));
            }
        }
    }

    pub(super) fn tell_tracks(&self, kept: &Json) -> Vec<String> {
        let (now, before) = (tracks_of(kept), tracks_of(self.before));
        let at = |tracks: &[Json], id: &str| tracks.iter().position(|track| track_id(track) == Some(id));
        let (mut stayed, mut moved) = (Vec::new(), Vec::new());
        for paired in &self.paired {
            let (Some(index), Some(was)) = (at(now, &paired.id), at(before, &paired.id)) else {
                continue;
            };
            if index == was {
                stayed.push(index);
                continue;
            }
            let why = if paired.named { String::from("the track of its name") } else { format!("the first {} track no other took", kind_of(&before[was])) };
            moved.push((index, format!("tracks/{index} is tracks/{}, {why}, which was tracks/{was}", paired.id)));
        }
        stayed.sort_unstable();
        moved.sort_by_key(|(index, _)| *index);
        let each = if stayed.len() == 1 { "the track there before" } else { "each the track there before" };
        let kept = (!stayed.is_empty()).then(|| format!("{}, {each}", runs(&stayed)));
        let removed = self.unpaired.iter().filter(|id| at(now, id).is_none()).filter_map(|id| {
            let was = at(before, id)?;
            Some(format!("tracks/{id} {}, which was tracks/{was}, is removed, no track written taking its place", before[was].get(NAME).and_then(Json::as_str).unwrap_or_default()))
        });
        kept.into_iter().chain(moved.into_iter().map(|(_, line)| line)).chain(removed).collect()
    }

    pub(super) fn written(&mut self, edit: &mut Edit, inserting: bool, next: &Json, preset_kind: &dyn Fn(&str) -> Option<String>) {
        let steps = edit.steps.clone();
        if let Some((row, key)) = steps.split_last().map(|(key, row)| (row, key.as_str())).filter(|(row, key)| row_path(row) && (*key == ID || *key == KIND)) {
            if edit.did.is_none() {
                self.leaf(edit, row, key, next);
            }
            return;
        }
        let plain = edit.did.is_none();
        if !plain && edit.said.is_none() {
            return;
        }
        let added = inserting && matches!(edit.said, Some(Json::Array(_)));
        let mut claimed = ids_outside(next, &steps);
        let mut slots = Vec::new();
        if row_path(&steps) && plain {
            slots.extend(slotted(&edit.sent, &edit.sent, Vec::new(), self.owner_at(next, &steps), preset_kind));
        }
        for (rack, owner) in self.racks(&steps, &edit.sent, next) {
            let owner = if added { Owner::New } else { owner };
            for (index, entry) in path::locate(&edit.sent, &rack).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
                let at = [&rack[..], &[index.to_string()]].concat();
                let said = if plain { Some(entry) } else { edit.said.as_ref().and_then(|said| path::locate(said, &at)).filter(|said| matches!(said, Json::Object(_))) };
                match said.and_then(|said| slotted(entry, said, at, owner.clone(), preset_kind)) {
                    Some(slot) => slots.push(slot),
                    None => claimed.extend(entry.get(ID).and_then(Json::as_str).map(String::from)),
                }
            }
        }
        if slots.is_empty() {
            return;
        }
        let seen = [next, &edit.sent];
        match inserting && !added {
            true => self.landed(&mut slots, &edit.sent, &seen),
            false => self.decide(&mut slots, &mut claimed, true, &seen),
        }
        for slot in slots {
            if let (Some(id), Some(Json::Object(fields))) = (slot.kept, path::locate_mut(&mut edit.sent, &slot.at)) {
                fields.retain(|(key, _)| key != ID);
                fields.insert(0, (String::from(ID), Json::String(id)));
            }
        }
    }

    pub(super) fn placed(&mut self, next: &mut Json) -> Result<(), String> {
        match self.pending.take() {
            Some((at, id)) => path::place(next, &at, Json::String(id)),
            None => Ok(()),
        }
    }

    pub(super) fn tell(&self, kept: &Json, preview: bool) -> Vec<String> {
        let (rows, before) = (rows_of(kept), rows_of(self.before));
        let line = |told: &Told| {
            let (at, _) = rows.iter().find(|(_, id)| *id == told.kept)?;
            let holder = rows.iter().find(|(other, id)| *id == told.sent && other != at).map(|(other, _)| path::joined(other));
            let sent = &told.sent;
            let stood = before.iter().any(|(_, id)| id == sent);
            let why = match (holder, &told.why) {
                (Some(holder), _) if stood => format!("as {holder} held id {sent} before this write and keeps it"),
                (Some(holder), _) => format!("as {holder} holds id {sent}"),
                (None, Why::Held) => format!("as another row held id {sent} in this write"),
                (None, Why::Kind(kind)) => format!("as id {sent} named a {kind} row before this write, and a row written as another kind is a new row"),
                (None, Why::Foreign) => format!("as no row of {} held id {sent} before this write", path::joined(&at[..at.len() - 1])),
                (None, Why::Unread) => format!("as {sent} is not a row's id, four lowercase letters and digits, a letter first"),
            };
            let kept = if preview { String::from(DRAWN) } else { format!("\"{}\"", told.kept) };
            Some(format!("{}/id: sent \"{sent}\", kept {kept}, {why}", path::joined(at)))
        };
        self.told.iter().filter_map(line).collect()
    }

    fn leaf(&mut self, edit: &mut Edit, row: &[String], key: &str, next: &Json) {
        let Some(entry) = path::locate(next, row).filter(|entry| Row::from_json(entry).is_some()) else {
            return;
        };
        let held = String::from(entry.get(KIND).and_then(Json::as_str).unwrap_or_default());
        let (kind, sent, telling) = match key {
            ID => (held, Some(edit.sent.clone()).filter(|sent| *sent != Json::Null), true),
            _ => match edit.sent.as_str().filter(|kind| *kind != held) {
                Some(kind) => (String::from(kind), entry.get(ID).cloned(), false),
                None => return,
            },
        };
        let mut slots = vec![Slot { at: Vec::new(), owner: self.owner_at(next, row), kind, sent, seed: seed_from_json(entry), kept: None, why: None }];
        self.decide(&mut slots, &mut ids_outside(next, row), telling, &[next]);
        let Some(id) = slots.pop().and_then(|slot| slot.kept) else {
            return;
        };
        match key {
            ID => edit.sent = Json::String(id),
            _ => self.pending = Some(([row, &[String::from(ID)]].concat(), id)),
        }
    }

    fn landed(&mut self, slots: &mut [Slot], sent: &Json, seen: &[&Json]) {
        for slot in slots.iter_mut() {
            slot.kept = path::locate(sent, &slot.at).and_then(|row| row.get(ID)).and_then(Json::as_str).filter(|id| is_track_id(id)).map(String::from);
            let Some(said) = slot.sent.as_ref() else {
                continue;
            };
            let said = said.as_str().map_or_else(|| path::short(said), String::from);
            let why = if is_track_id(&said) { Why::Held } else { Why::Unread };
            match &slot.kept {
                Some(kept) if *kept != said => self.told.push(Told { sent: said, kept: kept.clone(), why }),
                Some(_) => {}
                None => slot.why = Some(why),
            }
        }
        self.fresh(slots, &[], true, seen);
    }

    fn decide(&mut self, slots: &mut [Slot], claimed: &mut Vec<String>, telling: bool, seen: &[&Json]) {
        let mut owners: Vec<(Owner, Vec<Standing>)> = Vec::new();
        for slot in slots.iter() {
            if !owners.iter().any(|(owner, _)| *owner == slot.owner) {
                owners.push((slot.owner.clone(), self.standing(&slot.owner)));
            }
        }
        let standing = |owner: &Owner| owners.iter().find(|(known, _)| known == owner).map_or(&[][..], |(_, rows)| &rows[..]);
        for slot in slots.iter_mut() {
            let Some(sent) = &slot.sent else {
                continue;
            };
            let why = match sent.as_str().filter(|id| is_track_id(id)) {
                None => Why::Unread,
                Some(id) => match standing(&slot.owner).iter().find(|row| row.id == id) {
                    Some(row) if row.kind != slot.kind => Why::Kind(row.kind.clone()),
                    Some(_) if claimed.iter().any(|known| known == id) => Why::Held,
                    Some(_) => {
                        claimed.push(String::from(id));
                        slot.kept = Some(String::from(id));
                        continue;
                    }
                    None => Why::Foreign,
                },
            };
            slot.why = Some(why);
        }
        for (owner, rows) in &owners {
            let claimants: Vec<usize> = (0..slots.len()).filter(|&at| slots[at].owner == *owner && slots[at].sent.is_none() && slots[at].kept.is_none()).collect();
            let written: Vec<(&str, u64)> = claimants.iter().map(|&at| (slots[at].kind.as_str(), slots[at].seed)).collect();
            let kin: Vec<(&str, u64)> = rows.iter().map(|row| (row.kind.as_str(), row.seed)).collect();
            let held: Vec<bool> = rows.iter().map(|row| claimed.contains(&row.id)).collect();
            let found = claimed_by_kind(&kin, &held, &written, |own, row| own.0 == row.0, |&(kind, seed)| (kind == CORE && seed != 0).then_some(seed));
            for (&at, found) in claimants.iter().zip(found) {
                if let Some(row) = found.map(|found| &rows[found]) {
                    claimed.push(row.id.clone());
                    slots[at].kept = Some(row.id.clone());
                }
            }
        }
        self.fresh(slots, claimed, telling, seen);
    }

    fn fresh(&mut self, slots: &mut [Slot], claimed: &[String], telling: bool, seen: &[&Json]) {
        let mut taken: Vec<String> = Vec::new();
        for document in seen.iter().copied().chain(std::iter::once(self.before)) {
            every_id(document, &mut taken);
        }
        taken.extend(self.drawn.iter().cloned());
        taken.extend(claimed.iter().cloned());
        for slot in slots.iter_mut().filter(|slot| slot.kept.is_none()) {
            let id = fresh_id(|id| taken.iter().any(|known| known == id));
            taken.push(id.clone());
            self.drawn.push(id.clone());
            if let (true, Some(why), Some(sent)) = (telling, slot.why.take(), &slot.sent) {
                let sent = sent.as_str().map_or_else(|| path::short(sent), String::from);
                self.told.push(Told { sent, kept: id.clone(), why });
            }
            slot.kept = Some(id);
        }
    }

    fn standing(&self, owner: &Owner) -> Vec<Standing> {
        let rack = match owner {
            Owner::Track(id) => tracks_of(self.before).iter().find(|track| track.get(ID).and_then(Json::as_str) == Some(id)).and_then(|track| track.get(RACK)),
            Owner::Send(send) => self.before.get(RETURNS).and_then(Json::as_array).and_then(|returns| returns.get(*send)).and_then(|held| held.get(RACK)),
            Owner::Master => self.before.get(MASTER).and_then(|master| master.get(RACK)),
            Owner::New => None,
        };
        rack.and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(|entry| Some(Standing { id: String::from(entry.get(ID)?.as_str()?), kind: String::from(entry.get(KIND)?.as_str()?), seed: seed_from_json(entry) })).collect()
    }

    fn track_owner(&self, track: &Json) -> Owner {
        match track_id(track) {
            Some(id) if tracks_of(self.before).iter().any(|held| track_id(held) == Some(id)) => Owner::Track(String::from(id)),
            _ => Owner::New,
        }
    }

    fn owner_at(&self, next: &Json, steps: &[String]) -> Owner {
        match steps {
            [tracks, _, ..] if tracks == TRACKS => path::locate(next, &steps[..2]).map_or(Owner::New, |track| self.track_owner(track)),
            [returns, send, ..] if returns == RETURNS => send.parse().map_or(Owner::New, Owner::Send),
            [master, ..] if master == MASTER => Owner::Master,
            _ => Owner::New,
        }
    }

    fn racks(&self, steps: &[String], value: &Json, next: &Json) -> Vec<(Vec<String>, Owner)> {
        let at = |steps: &[&str]| steps.iter().map(|step| String::from(*step)).collect::<Vec<String>>();
        let tracks = |list: Option<&Json>, above: &[&str]| -> Vec<(Vec<String>, Owner)> { list.and_then(Json::as_array).unwrap_or(&[]).iter().enumerate().map(|(index, track)| ([at(above), vec![index.to_string(), String::from(RACK)]].concat(), self.track_owner(track))).collect() };
        let returns = |list: Option<&Json>, above: &[&str]| -> Vec<(Vec<String>, Owner)> { (0..list.and_then(Json::as_array).map_or(0, <[Json]>::len)).map(|send| ([at(above), vec![send.to_string(), String::from(RACK)]].concat(), Owner::Send(send))).collect() };
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        match steps.as_slice() {
            [] => [tracks(value.get(TRACKS), &[TRACKS]), returns(value.get(RETURNS), &[RETURNS]), vec![(at(&[MASTER, RACK]), Owner::Master)]].concat(),
            [TRACKS] => tracks(Some(value), &[]),
            [TRACKS, _] => vec![(at(&[RACK]), self.track_owner(value))],
            [TRACKS, _, RACK] => vec![(Vec::new(), self.owner_at(next, &at(&steps)))],
            [RETURNS] => returns(Some(value), &[]),
            [RETURNS, send] => vec![(at(&[RACK]), send.parse().map_or(Owner::New, Owner::Send))],
            [RETURNS, send, RACK] => vec![(Vec::new(), send.parse().map_or(Owner::New, Owner::Send))],
            [MASTER] => vec![(at(&[RACK]), Owner::Master)],
            [MASTER, RACK] => vec![(Vec::new(), Owner::Master)],
            _ => Vec::new(),
        }
    }
}

pub(super) fn sent_ids(args: &Json) -> Vec<String> {
    let mut sent = Vec::new();
    every_id(args, &mut sent);
    sent
}

fn slotted(entry: &Json, said: &Json, at: Vec<String>, owner: Owner, preset_kind: &dyn Fn(&str) -> Option<String>) -> Option<Slot> {
    let kind = match (entry.get(KIND).and_then(Json::as_str), entry.get(PRESET).and_then(Json::as_str)) {
        (Some(kind), _) => Row::from_json(entry).is_some().then(|| String::from(kind))?,
        (None, Some(file)) => preset_kind(file)?,
        (None, None) => return None,
    };
    let sent = said.get(ID).filter(|id| **id != Json::Null).cloned();
    Some(Slot { at, owner, kind, sent, seed: seed_from_json(entry), kept: None, why: None })
}

fn row_path(steps: &[String]) -> bool {
    let index = |step: &String| step.parse::<usize>().is_ok();
    match steps {
        [list, owner, rack, row] => (list == TRACKS || list == RETURNS) && index(owner) && rack == RACK && index(row),
        [master, rack, row] => master == MASTER && rack == RACK && index(row),
        _ => false,
    }
}

fn tracks_of(document: &Json) -> &[Json] {
    document.get(TRACKS).and_then(Json::as_array).unwrap_or(&[])
}

fn track_id(track: &Json) -> Option<&str> {
    track.get(ID).and_then(Json::as_str).filter(|id| is_track_id(id))
}

fn name_of(track: &Json) -> Option<&str> {
    track.get(NAME).and_then(Json::as_str).filter(|name| !name.trim().is_empty())
}

fn kind_of(track: &Json) -> &'static str {
    let kind = track.get(KIND).and_then(Json::as_str).unwrap_or_default();
    KINDS.into_iter().find(|known| kind.eq_ignore_ascii_case(known)).unwrap_or(MIDI)
}

fn runs(indices: &[usize]) -> String {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for &index in indices {
        match spans.last_mut() {
            Some((_, last)) if *last + 1 == index => *last = index,
            _ => spans.push((index, index)),
        }
    }
    spans.iter().map(|&(first, last)| if first == last { format!("tracks/{first}") } else { format!("tracks/{first} to tracks/{last}") }).collect::<Vec<_>>().join(", ")
}

fn rows_of(document: &Json) -> Vec<(Vec<String>, String)> {
    let owned = |list: &str, index: usize| vec![String::from(list), index.to_string()];
    let tracks = (0..tracks_of(document).len()).map(|track| owned(TRACKS, track));
    let returns = (0..document.get(RETURNS).and_then(Json::as_array).map_or(0, <[Json]>::len)).map(|send| owned(RETURNS, send));
    let mut out = Vec::new();
    for owner in tracks.chain(returns).chain(std::iter::once(vec![String::from(MASTER)])) {
        let rack = [&owner[..], &[String::from(RACK)]].concat();
        for (index, entry) in path::locate(document, &rack).and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
            if let Some(id) = entry.get(ID).and_then(Json::as_str) {
                out.push(([&rack[..], &[index.to_string()]].concat(), String::from(id)));
            }
        }
    }
    out
}

fn ids_outside(next: &Json, target: &[String]) -> Vec<String> {
    rows_of(next).into_iter().filter(|(at, _)| !at.starts_with(target)).map(|(_, id)| id).collect()
}

fn every_id(json: &Json, out: &mut Vec<String>) {
    path::walk(json, &mut Vec::new(), &mut |value, key, _| match value {
        Json::String(id) if key == Some(ID) => {
            out.push(id.clone());
            false
        }
        _ => true,
    });
}
