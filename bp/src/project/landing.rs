use super::{Cores, Host, LaneLfo, Preset, Project, RACK_ROWS, Row, RowId, Sound, forced_ties, group, locked_arp, moved_lfos, pour, room, settle_chains, struck_at, taken, tops, transposed_at};
use crate::arp::{Arp, Ties};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plan {
    Palette,
    Replaces,
    Cores,
    Joins,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Keeping {
    Row(usize),
    Rack,
    Effects,
}

pub const EFFECTS_ONLY: &str = "EFFECTS ONLY";
pub const NO_ROOM: &str = "NO ROOM";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Denial {
    EffectsOnly,
    NoRoom(usize),
}

impl Denial {
    pub fn reason(self) -> &'static str {
        match self {
            Denial::EffectsOnly => EFFECTS_ONLY,
            Denial::NoRoom(_) => NO_ROOM,
        }
    }

    fn over(short: usize) -> Result<(), Denial> {
        if short == 0 { Ok(()) } else { Err(Denial::NoRoom(short)) }
    }
}

pub enum Landed {
    Sound(Vec<Option<usize>>),
    Swapped { row: usize, same: bool, moved: Vec<Option<usize>> },
    Cores { first: usize, count: usize },
    Joined(Vec<Option<usize>>),
}

fn keep_midi<'a>(rows: impl Iterator<Item = &'a mut Row>, locked: Option<Arp>, struck: Option<u8>, mut transposed: Option<i8>, forced: Option<Ties>) {
    for row in rows {
        if let Row::Midi(midi) = row {
            midi.arp = locked.unwrap_or(midi.arp);
            midi.velocity = struck.unwrap_or(midi.velocity);
            midi.transpose = transposed.take().unwrap_or(midi.transpose);
            if let Some(ties) = forced {
                (midi.force_key, midi.ties) = (true, ties);
            }
        }
    }
}

enum Reshape {
    Remove(usize),
    Insert(usize),
    Move(usize, usize),
}

fn alike(mine: &[Row], theirs: &[Row]) -> bool {
    mine.len() == theirs.len() && mine.iter().zip(theirs).all(|(a, b)| a.same_kind(b))
}

fn pairs(count: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..count).flat_map(move |from| (0..count).map(move |to| (from, to))).filter(|(from, to)| from != to)
}

fn ahead(mine: &[Row], theirs: &[Row], same: impl Fn(&Row, &Row) -> bool) -> usize {
    mine.iter().zip(theirs).take_while(|(a, b)| same(a, b)).count()
}

fn behind(mine: &[Row], theirs: &[Row], same: impl Fn(&Row, &Row) -> bool) -> usize {
    mine.iter().rev().zip(theirs.iter().rev()).take_while(|(a, b)| same(a, b)).count()
}

fn spare(longer: &[Row], shorter: &[Row], same: impl Fn(&Row, &Row) -> bool + Copy) -> Option<usize> {
    let at = shorter.len() - behind(longer, shorter, same);
    (at <= ahead(longer, shorter, same)).then_some(at)
}

fn relocated(old: &[Row], new: &[Row], same: impl Fn(&Row, &Row) -> bool + Copy) -> Option<(usize, usize)> {
    let (ahead, behind) = (ahead(old, new, same), behind(old, new, same));
    let up: Vec<bool> = old.iter().skip(1).zip(new).map(|(mine, theirs)| same(mine, theirs)).collect();
    let down: Vec<bool> = old.iter().zip(new.iter().skip(1)).map(|(mine, theirs)| same(mine, theirs)).collect();
    pairs(old.len()).find(|&(from, to)| {
        let (first, last) = (from.min(to), from.max(to));
        let shifted = if from < to { &up } else { &down };
        first <= ahead && last + behind + 1 >= old.len() && shifted[first..last].iter().all(|&fits| fits) && same(&old[from], &new[to])
    })
}

fn reordered(old: &[Row], new: &[Row]) -> Option<(usize, usize)> {
    let first = old.iter().zip(new).position(|(mine, theirs)| mine != theirs)?;
    let last = old.iter().zip(new).rposition(|(mine, theirs)| mine != theirs)?;
    if first == last {
        None
    } else if old[first] == new[last] && old[first + 1..=last] == new[first..last] {
        Some((first, last))
    } else if old[last] == new[first] && old[first..last] == new[first + 1..=last] {
        Some((last, first))
    } else {
        None
    }
}

fn stays(mine: &Row, theirs: &Row) -> bool {
    let bare = |row: &Row| {
        let mut row = *row;
        row.set_times(1);
        if let Row::Bus(bus) = &mut row {
            bus.master = 0;
        }
        row
    };
    mine == theirs || mine.same_kind(theirs) && bare(mine) == bare(theirs)
}

fn reshape(old: &[Row], new: &[Row]) -> Reshape {
    let ahead = ahead(old, new, stays);
    let behind = behind(&old[ahead..], &new[ahead..], stays);
    if old.len() > new.len() && ahead + behind == new.len() {
        return Reshape::Remove(ahead);
    }
    if new.len() > old.len() && ahead + behind == old.len() {
        return Reshape::Insert(ahead);
    }
    if old.len() == new.len() + 1
        && let Some(at) = spare(old, new, Row::eq).or_else(|| spare(old, new, Row::same_kind))
    {
        return Reshape::Remove(at);
    }
    if new.len() == old.len() + 1
        && let Some(at) = spare(new, old, Row::eq).or_else(|| spare(new, old, Row::same_kind))
    {
        return Reshape::Insert(at);
    }
    if old.len() == new.len()
        && let Some((from, to)) = relocated(old, new, Row::eq).or_else(|| relocated(old, new, Row::same_kind))
    {
        return Reshape::Move(from, to);
    }
    let disagree = old.iter().zip(new).position(|(a, b)| !a.same_kind(b)).unwrap_or(old.len().min(new.len()));
    if old.len() >= new.len() { Reshape::Remove(disagree) } else { Reshape::Insert(disagree) }
}

fn patched(old: &[Row], new: &[Row]) -> Vec<Option<usize>> {
    let (mut rows, mut kept): (Vec<Row>, Vec<Option<usize>>) = (old.to_vec(), (0..old.len()).map(Some).collect());
    let shift = |rows: &mut Vec<Row>, kept: &mut Vec<Option<usize>>, from: usize, to: usize| {
        let row = rows.remove(from);
        rows.insert(to, row);
        let held = kept.remove(from);
        kept.insert(to, held);
    };
    while !alike(&rows, new) {
        match reshape(&rows, new) {
            Reshape::Remove(at) => {
                rows.remove(at);
                kept.remove(at);
            }
            Reshape::Insert(at) => {
                rows.insert(at, new[at]);
                kept.insert(at, None);
            }
            Reshape::Move(from, to) => shift(&mut rows, &mut kept, from, to),
        }
    }
    if let Some((from, to)) = reordered(&rows, new) {
        shift(&mut rows, &mut kept, from, to);
    }
    kept
}

fn cores_of(rows: Vec<Row>, lfos: Vec<LaneLfo>) -> (Vec<Row>, Vec<LaneLfo>) {
    let voiced = |row: &Row| row.takes_notes() && !row.is_bus();
    let kept: Vec<usize> = (0..rows.len()).filter(|&index| voiced(&rows[index])).collect();
    let lfos = moved_lfos(lfos, |row| kept.iter().position(|&index| index == row));
    (rows.into_iter().filter(voiced).collect(), lfos)
}

impl Preset {
    pub fn rows(&self) -> Vec<&Row> {
        match self {
            Preset::Row(row, chain, _) => std::iter::once(row).chain(chain).collect(),
            Preset::Rack(sound) => sound.rack.iter().collect(),
            Preset::Chords(_) => Vec::new(),
        }
    }
}

impl Project {
    pub fn preset_of(&self, host: Host, keeping: Keeping) -> Option<Preset> {
        let sound = || match host.track() {
            Some(track) => self.tracks[track].sound(),
            None => Sound { rack: self.rack(host).clone(), lfos: self.automation(host).lfos.iter().filter(|lfo| lfo.aim.row().is_some()).cloned().collect() },
        };
        match keeping {
            Keeping::Row(index) => {
                let rack = self.rack(host);
                let row = *rack.get(index)?;
                let held = group(rack, index);
                let lfos = moved_lfos(self.automation(host).lfos.clone(), |row| held.contains(&row).then(|| row - index)).into_iter().filter(|lfo| lfo.aim.row().is_some()).collect();
                Some(Preset::Row(row, rack[held.start + 1..held.end].to_vec(), lfos))
            }
            Keeping::Rack => Some(Preset::Rack(sound())),
            Keeping::Effects => Some(Preset::Rack(sound().without_cores())),
        }
    }

    pub fn plan(&self, host: Host, preset: &Preset, swapped: Option<usize>, cores_only: bool) -> Result<Plan, Denial> {
        let cores = self.cores(host);
        let rows: Vec<&Row> = match preset {
            Preset::Chords(_) => return Ok(Plan::Palette),
            Preset::Row(row, ..) if row.takes_notes() && cores == Cores::Refused => return Err(Denial::EffectsOnly),
            Preset::Row(row, ..) if row.is_core() && cores_only => return self.fitting(host, preset, Plan::Cores),
            Preset::Rack(sound) if cores_only && sound.rack.iter().any(Row::is_core) => return if cores == Cores::Refused { Err(Denial::EffectsOnly) } else { self.fitting(host, preset, Plan::Cores) },
            Preset::Rack(sound) if cores != Cores::Refused && sound.rack.iter().any(Row::is_core) => return self.fitting(host, preset, Plan::Replaces),
            Preset::Row(..) | Preset::Rack(_) => preset.rows(),
        };
        let lands = |row: &&&Row| cores != Cores::Refused || !row.takes_notes();
        let kept = rows.iter().filter(lands).count();
        if kept == 0 && !rows.is_empty() {
            return Err(Denial::EffectsOnly);
        }
        let rack = self.rack(host);
        let landing: usize = rows.iter().filter(lands).map(|row| row.times()).sum();
        let freed = swapped.filter(|&row| row < rack.len()).map_or(0, |row| taken(&rack[group(rack, row)]));
        Denial::over(landing.max(usize::from(swapped.is_none())).saturating_sub(room(rack) + freed))?;
        Ok(Plan::Joins)
    }

    fn fitting(&self, host: Host, preset: &Preset, plan: Plan) -> Result<Plan, Denial> {
        let rack = self.rack(host);
        let rows: Vec<Row> = preset.rows().into_iter().copied().collect();
        let after = match (plan, host) {
            (Plan::Replaces, Host::Track(track)) => self.tracks[track].wanting(rows),
            (Plan::Cores, _) => {
                let kept = usize::from(!rows.iter().any(Row::is_midi) && rack.first().is_some_and(Row::is_midi));
                let stay: usize = rack.iter().enumerate().filter(|(row, entry)| *row < kept || !entry.takes_notes()).map(|(_, entry)| entry.times()).sum();
                stay + rows.iter().filter(|row| row.takes_notes() && !row.is_bus()).map(Row::times).sum::<usize>()
            }
            _ => 0,
        };
        Denial::over(after.saturating_sub(RACK_ROWS))?;
        Ok(plan)
    }

    pub fn land(&mut self, host: Host, preset: Preset, plan: Plan, swapped: Option<usize>, named: (&str, &str)) -> Landed {
        let names_sound = matches!(preset, Preset::Rack(_) | Preset::Row(Row::Core(_), ..));
        let (mut rows, lfos) = match preset {
            Preset::Chords(_) => return Landed::Joined(Vec::new()),
            Preset::Row(row, chain, lfos) => (std::iter::once(row).chain(chain).collect(), lfos),
            Preset::Rack(Sound { rack, lfos }) => (rack, lfos),
        };
        rows.iter_mut().for_each(|row| *row = row.renumbered(|_| None).unnamed());
        settle_chains(&mut rows);
        let before = self.rack(host).clone();
        let rack = self.rack(host);
        let transposed = match (plan, swapped) {
            (Plan::Replaces | Plan::Cores, _) => transposed_at(rack),
            (_, Some(row)) => rack.get(row..).and_then(transposed_at),
            _ => None,
        };
        keep_midi(rows.iter_mut(), locked_arp(rack), struck_at(rack), transposed, forced_ties(rack));
        let landed = match (plan, host, swapped) {
            (Plan::Replaces, Host::Track(track), _) => Landed::Sound(self.tracks[track].take_sound(Sound { rack: rows, lfos })),
            (Plan::Cores, ..) => {
                let (cores, lfos) = cores_of(rows, lfos);
                let (first, count) = self.replace_cores(host, cores, lfos);
                Landed::Cores { first, count }
            }
            (_, _, Some(row)) if tops(&rows).len() == 1 => {
                let same = self.rack(host)[row].same_kind(&rows[0]);
                let moved = self.replace_row(host, row, rows, lfos);
                Landed::Swapped { row, same, moved }
            }
            _ => {
                let strip_cores = self.cores(host) == Cores::Refused;
                let rows_before = self.rack(host).len();
                self.automation_mut(host).keep_rows(rows_before);
                let landed = pour(self.rack_mut(host), strip_cores, rows);
                self.automation_mut(host).lfos.extend(moved_lfos(lfos, |at| landed.get(at).copied().flatten()));
                Landed::Joined(landed)
            }
        };
        if names_sound && let Some(track) = host.track() {
            self.tracks[track].name_sound(named.0, named.1);
        }
        self.settle_lanes(host);
        self.repatch(host, &before);
        landed
    }

    fn repatch(&mut self, host: Host, before: &[Row]) {
        let after = self.rack(host).clone();
        let held = |id: RowId| after.iter().any(|row| row.id().same(id));
        for (at, from) in patched(before, &after).into_iter().enumerate() {
            if let Some(id) = from.map(|from| before[from].id()).filter(|id| after[at].id().is_none() && !id.is_none() && !held(*id)) {
                self.rack_mut(host)[at].set_id(id);
            }
        }
        for at in 0..after.len() {
            if self.rack(host)[at].id().is_none() {
                let fresh = self.unused_row_id();
                self.rack_mut(host)[at].set_id(fresh);
            }
        }
    }

    pub fn settle_lanes(&mut self, host: Host) {
        let rack = self.rack(host).clone();
        let lanes = self.automation_mut(host);
        lanes.fit(&rack);
        lanes.settle();
    }

    fn replace_row(&mut self, host: Host, index: usize, mut rows: Vec<Row>, lfos: Vec<LaneLfo>) -> Vec<Option<usize>> {
        if let (Some(Row::Effect(old)), Some(Row::Effect(new))) = (self.rack(host).get(index), rows.first_mut())
            && let Some((source, pre)) = old.wiring()
        {
            new.wire(source, pre);
        }
        self.automation_mut(host).lfos.retain(|lfo| lfo.aim.row() != Some(index));
        let moved = self.replace_group(host, index, rows);
        let held = group(self.rack(host), index);
        self.automation_mut(host).lfos.extend(moved_lfos(lfos, |at| Some(index + at).filter(|row| held.contains(row))));
        moved
    }

    fn replace_cores(&mut self, host: Host, cores: Vec<Row>, lfos: Vec<LaneLfo>) -> (usize, usize) {
        let rack = self.rack(host);
        let kept = usize::from(!cores.iter().any(Row::is_midi) && rack.first().is_some_and(Row::is_midi));
        let first = rack.iter().skip(kept).position(Row::takes_notes).map_or(kept, |at| at + kept);
        let old: Vec<usize> = (kept..rack.len()).filter(|&row| rack[row].takes_notes()).collect();
        for index in old.into_iter().rev() {
            self.remove_row(host, index);
        }
        let count = cores.len().min(RACK_ROWS - self.rack(host).len());
        for (offset, core) in cores.into_iter().take(count).enumerate() {
            let rack = self.rack_mut(host);
            rack.push(core);
            let last = rack.len() - 1;
            self.move_row(host, last, first + offset);
        }
        self.automation_mut(host).lfos.extend(moved_lfos(lfos, |row| (row < count).then_some(first + row)));
        (first, count)
    }
}
