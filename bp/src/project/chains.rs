use super::{Aim, Automation, Curve, Host, LaneLfo, Project, Row, moved_lfos, room, taken};
use fx::Slot;
use fx::params::Parallel;
use std::ops::Range;

pub const CHAINS: usize = fx::params::SPLIT_BANDS;

#[derive(Clone, PartialEq, Debug)]
pub struct Handed {
    pub left: Vec<Option<usize>>,
    pub joined: Vec<Option<usize>>,
    pub landed: Range<usize>,
    pub lanes: Automation,
    pub carried: bool,
    pub unwired: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Copied {
    pub row: Row,
    pub curves: Vec<Curve>,
    pub lfos: Vec<LaneLfo>,
}

impl Copied {
    pub fn lanes_at(&self, at: usize) -> (Vec<Curve>, Vec<LaneLfo>) {
        let here = |_| Some(at);
        (self.curves.iter().cloned().filter_map(|mut curve| curve.aim.remap(&here).then_some(curve)).collect(), moved_lfos(self.lfos.clone(), here))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct CopiedRows {
    pub rows: Vec<usize>,
    pub joined: Vec<Option<usize>>,
    pub landed: Range<usize>,
    pub lanes: Automation,
    pub carried: bool,
    pub unwired: usize,
}

fn held_rows(rack: &[Row], rows: &[usize]) -> Vec<usize> {
    let mut held: Vec<usize> = rows.iter().filter(|&&row| row < rack.len()).flat_map(|&row| group(rack, row)).collect();
    held.sort_unstable();
    held.dedup();
    held
}

impl Row {
    pub fn parallel(&self) -> Option<&Parallel> {
        match self {
            Row::Effect(Slot { params: fx::Params::Parallel(p), .. }) => Some(p),
            _ => None,
        }
    }

    pub fn chains(&self) -> Option<[usize; CHAINS]> {
        self.parallel().map(Parallel::chains)
    }

    pub fn set_chains(&mut self, rows: [usize; CHAINS]) {
        if let Row::Effect(Slot { params: fx::Params::Parallel(p), times, .. }) = self {
            p.set_chains(rows);
            *times = 1;
        }
    }

    pub fn chainable(&self) -> bool {
        self.is_effect() && self.parallel().is_none()
    }
}

pub fn group(rack: &[Row], row: usize) -> Range<usize> {
    let chained: usize = rack.get(row).and_then(Row::chains).map_or(0, |rows| rows.iter().sum());
    row..(row + 1 + chained).min(rack.len())
}

pub fn band_rows(rack: &[Row], head: usize) -> [Range<usize>; CHAINS] {
    let (mut start, end) = (head + 1, group(rack, head).end);
    rack.get(head).and_then(Row::chains).unwrap_or([0; CHAINS]).map(|rows| {
        let band = start.min(end)..(start + rows).min(end);
        start += rows;
        band
    })
}

pub fn tops(rack: &[Row]) -> Vec<usize> {
    let mut tops = Vec::new();
    let mut row = 0;
    while row < rack.len() {
        tops.push(row);
        row = group(rack, row).end;
    }
    tops
}

pub fn chained(rack: &[Row], row: usize) -> Option<(usize, usize)> {
    tops(rack).into_iter().find_map(|head| band_rows(rack, head).iter().position(|band| band.contains(&row)).map(|band| (head, band)))
}

pub fn top_of(rack: &[Row], row: usize) -> usize {
    chained(rack, row).map_or(row, |(head, _)| head)
}

pub fn band_level(head: usize, band: usize) -> Aim {
    let param = &Parallel::BAND_LEVEL[band.min(CHAINS - 1)];
    Aim::knob(head, param.band, param.name)
}

pub fn band_level_name(band: usize) -> String {
    let param = &Parallel::BAND_LEVEL[band.min(CHAINS - 1)];
    format!("{} {}", param.band, param.name)
}

pub fn band_wet(head: usize, band: usize) -> Aim {
    let param = &Parallel::LEVELS[band.min(CHAINS - 1)].wet;
    Aim::knob(head, param.band, param.name)
}

pub fn levelled(row: &Row, band: &str, name: &str) -> bool {
    row.parallel().is_some() && Parallel::BAND_LEVEL.iter().any(|param| param.band == band && param.name == name)
}

pub fn duck_lane(rack: &[Row], row: usize) -> Aim {
    chained(rack, row).map_or(Aim::Gain, |(head, band)| band_level(head, band))
}

pub fn idle_rows(rack: &[Row]) -> Vec<bool> {
    let mut idle = vec![false; rack.len()];
    for head in tops(rack) {
        if let Some(parallel) = rack[head].parallel() {
            for (band, rows) in band_rows(rack, head).into_iter().enumerate() {
                idle[rows].fill(rack[head].bypassed() || !parallel.bands[band].on);
            }
        }
    }
    idle
}

pub fn settle_chains(rack: &mut [Row]) {
    let mut row = 0;
    while row < rack.len() {
        let next = row + 1;
        let Some(wanted) = rack[row].chains() else {
            row = next;
            continue;
        };
        let mut free = rack[next..].iter().take_while(|entry| entry.chainable()).count();
        let rows = wanted.map(|wanted| {
            let kept = wanted.min(free);
            free -= kept;
            kept
        });
        rack[row].set_chains(rows);
        row = next + rows.iter().sum::<usize>();
    }
}

#[derive(Clone)]
enum Item {
    Row(usize),
    Group(usize, [Vec<usize>; CHAINS]),
}

impl Item {
    fn first(&self) -> usize {
        match self {
            Item::Row(row) | Item::Group(row, _) => *row,
        }
    }

    fn len(&self) -> usize {
        match self {
            Item::Row(_) => 1,
            Item::Group(_, bands) => 1 + bands.iter().map(Vec::len).sum::<usize>(),
        }
    }

    fn holds(&self, row: usize) -> bool {
        match self {
            Item::Row(at) => *at == row,
            Item::Group(head, bands) => *head == row || bands.iter().any(|band| band.contains(&row)),
        }
    }
}

fn layout(rack: &[Row], offset: usize) -> Vec<Item> {
    let item = |top: usize| match rack[top].chains() {
        Some(_) => Item::Group(offset + top, band_rows(rack, top).map(|band| band.map(|row| offset + row).collect())),
        None => Item::Row(offset + top),
    };
    tops(rack).into_iter().map(item).collect()
}

fn pull(items: &mut Vec<Item>, row: usize) -> Option<Item> {
    let at = items.iter().position(|item| item.holds(row))?;
    if let Item::Group(head, bands) = &mut items[at]
        && *head != row
    {
        for band in bands.iter_mut() {
            band.retain(|held| *held != row);
        }
        return Some(Item::Row(row));
    }
    Some(items.remove(at))
}

fn place(items: &mut Vec<Item>, moving: Item, to: usize, after: bool, joins: bool) {
    let at = items.iter().position(|item| item.holds(to)).unwrap_or(items.len());
    if joins
        && let Some(Item::Group(head, bands)) = items.get_mut(at)
        && *head != to
        && let Some((band, spot)) = bands.iter().enumerate().find_map(|(band, rows)| rows.iter().position(|held| *held == to).map(|spot| (band, spot)))
    {
        bands[band].insert(spot + usize::from(after), moving.first());
        return;
    }
    items.insert((at + usize::from(after)).min(items.len()), moving);
}

fn laid(rows: &[Row], items: &[Item]) -> (Vec<Row>, Vec<Option<usize>>) {
    let mut rack: Vec<Row> = Vec::with_capacity(rows.len());
    let mut landed = vec![None; rows.len()];
    for item in items {
        let (first, bands) = match item {
            Item::Row(row) => (*row, None),
            Item::Group(head, bands) => (*head, Some(bands)),
        };
        let mut entry = rows[first];
        if let Some(bands) = bands {
            entry.set_chains(bands.each_ref().map(Vec::len));
        }
        landed[first] = Some(rack.len());
        rack.push(entry);
        for &row in bands.into_iter().flatten().flatten() {
            landed[row] = Some(rack.len());
            rack.push(rows[row]);
        }
    }
    (rack, landed)
}

impl Project {
    fn relay(&mut self, host: Host, rows: Vec<Row>, items: &[Item]) -> Vec<Option<usize>> {
        let before = self.rack(host).len();
        let (rack, mut landed) = laid(&rows, items);
        *self.rack_mut(host) = rack;
        self.automation_mut(host).move_rows(|row| landed.get(row).copied().flatten().filter(|_| row < before));
        landed.truncate(before);
        landed
    }

    pub fn remove_row(&mut self, host: Host, index: usize) -> Vec<Option<usize>> {
        let rows = self.rack(host).clone();
        let mut items = layout(&rows, 0);
        pull(&mut items, index);
        self.relay(host, rows, &items)
    }

    pub fn move_row(&mut self, host: Host, from: usize, to: usize) -> Vec<Option<usize>> {
        let rows = self.rack(host).clone();
        let mut items = layout(&rows, 0);
        if !group(&rows, from).contains(&to)
            && let Some(moving) = pull(&mut items, from)
        {
            let joins = matches!(moving, Item::Row(row) if rows[row].chainable());
            place(&mut items, moving, to, from < to, joins);
        }
        self.relay(host, rows, &items)
    }

    pub fn move_before(&mut self, host: Host, from: usize, before: usize) -> Vec<Option<usize>> {
        let rows = self.rack(host).clone();
        let mut items = layout(&rows, 0);
        if !group(&rows, from).contains(&before)
            && let Some(moving) = pull(&mut items, from)
        {
            let at = items.iter().position(|item| item.first() == before).unwrap_or(items.len());
            items.insert(at, moving);
        }
        self.relay(host, rows, &items)
    }

    pub fn insert_rows(&mut self, host: Host, at: usize, new: Vec<Row>) -> (Vec<Option<usize>>, Range<usize>) {
        let mut new = self.yielded(new);
        settle_chains(&mut new);
        let mut rows = self.rack(host).clone();
        let before = rows.len();
        let mut items = layout(&rows, 0);
        let spot = items.iter().position(|item| item.first() >= at).unwrap_or(items.len());
        let start: usize = items[..spot].iter().map(Item::len).sum();
        items.splice(spot..spot, layout(&new, before));
        let count = new.len();
        rows.extend(new);
        (self.relay(host, rows, &items), start..start + count)
    }

    pub fn insert_in_band(&mut self, host: Host, head: usize, band: usize, position: usize, new: Vec<Row>) -> (Vec<Option<usize>>, Range<usize>) {
        let new = self.yielded(new.into_iter().filter(Row::chainable).collect());
        let mut rows = self.rack(host).clone();
        let before = rows.len();
        let mut items = layout(&rows, 0);
        let bands = rows.get(head).and_then(Row::parallel).map_or(0, Parallel::count);
        let mut landed = before..before;
        if band < bands
            && let Some(Item::Group(_, chains)) = items.iter_mut().find(|item| item.first() == head)
        {
            let spot = position.min(chains[band].len());
            let start = head + 1 + chains[..band].iter().map(Vec::len).sum::<usize>() + spot;
            chains[band].splice(spot..spot, before..before + new.len());
            landed = start..start + new.len();
            rows.extend(new);
        }
        (self.relay(host, rows, &items), landed)
    }

    pub fn move_into_band(&mut self, host: Host, from: usize, head: usize, band: usize, position: usize) -> Vec<Option<usize>> {
        let rows = self.rack(host).clone();
        let mut items = layout(&rows, 0);
        let bands = rows.get(head).and_then(Row::parallel).map_or(0, Parallel::count);
        if band < bands
            && rows.get(from).is_some_and(Row::chainable)
            && pull(&mut items, from).is_some()
            && let Some(Item::Group(_, chains)) = items.iter_mut().find(|item| item.first() == head)
        {
            chains[band].insert(position.min(chains[band].len()), from);
        }
        self.relay(host, rows, &items)
    }

    pub fn shed_bands(&mut self, host: Host, head: usize, was: [usize; CHAINS], gone: [bool; CHAINS]) -> Vec<Option<usize>> {
        let mut start = head + 1;
        let mut doomed: Vec<usize> = Vec::new();
        for (rows, gone) in was.into_iter().zip(gone) {
            if gone {
                doomed.extend(start..start + rows);
            }
            start += rows;
        }
        let mut kept: Vec<Row> = Vec::new();
        let moved: Vec<Option<usize>> = self.rack(host).iter().enumerate().map(|(row, entry)| {
            (!doomed.contains(&row)).then(|| {
                kept.push(*entry);
                kept.len() - 1
            })
        }).collect();
        settle_chains(&mut kept);
        *self.rack_mut(host) = kept;
        self.automation_mut(host).move_rows(|row| moved.get(row).copied().flatten());
        moved
    }

    pub fn hands(&self, from: Host, row: usize, to: Host) -> bool {
        if from == to || !self.hosts_here(from) || !self.hosts_here(to) {
            return false;
        }
        let rack = self.rack(from);
        let Some(entry) = rack.get(row).filter(|entry| entry.is_effect()) else {
            return false;
        };
        entry.row_kind().is_some_and(|kind| self.cores(to).holds(kind, false)) && taken(&rack[group(rack, row)]) <= room(self.rack(to))
    }

    pub fn hand_row(&mut self, from: Host, row: usize, to: Host) -> Option<Handed> {
        if !self.hands(from, row, to) {
            return None;
        }
        let held = group(self.rack(from), row);
        let rows = self.rack(from)[held.clone()].to_vec();
        let aimed = |aim: &Aim| aim.row().is_some_and(|at| held.contains(&at));
        let source = self.automation(from);
        let mut lanes = Automation { curves: source.curves.iter().filter(|curve| aimed(&curve.aim)).cloned().collect(), lfos: source.lfos.iter().filter(|lfo| aimed(&lfo.aim)).cloned().collect() };
        let mut left = self.remove_row(from, row);
        self.tidy_rack(from);
        let kept = self.rack(from).len();
        left.iter_mut().filter(|at| at.is_some_and(|at| at >= kept)).for_each(|at| *at = None);
        let wired: Vec<Row> = rows.iter().map(|entry| self.signalled_on(to, *entry)).collect();
        let unwired = rows.iter().zip(&wired).filter(|(was, now)| was != now).count();
        let target = self.rack(to);
        let at = target.len() - usize::from(target.last().is_some_and(Row::is_bus));
        let (joined, landed) = self.insert_rows(to, at, wired);
        lanes.move_rows(|at| Some(at - held.start + landed.start));
        let carried = !self.lock;
        if carried {
            let owner = self.automation_mut(to);
            owner.curves.extend(lanes.curves.iter().cloned());
            owner.lfos.extend(lanes.lfos.iter().cloned());
            owner.settle();
        }
        Some(Handed { left, joined, landed, lanes, carried, unwired })
    }

    pub fn copied_row(&self, host: Host, index: usize) -> Option<Copied> {
        let row = *self.rack(host).get(index)?;
        let lanes = self.automation(host);
        let curves = lanes.curves.iter().filter(|curve| curve.aim.row() == Some(index)).cloned().collect();
        let lfos = lanes.lfos.iter().filter(|lfo| lfo.aim.row() == Some(index)).cloned().collect();
        Some(Copied { row, curves, lfos })
    }

    pub fn copied_rows(&self, host: Host, rows: &[usize]) -> Vec<Copied> {
        held_rows(self.rack(host), rows).into_iter().filter_map(|index| self.copied_row(host, index)).collect()
    }

    pub fn copy_of(&self, host: Host, copied: &Copied) -> Row {
        self.signalled_on(host, copied.row).unseeded()
    }

    pub fn carry_lanes(&mut self, host: Host, at: usize, copied: &Copied) {
        let (curves, lfos) = copied.lanes_at(at);
        let owner = self.automation_mut(host);
        owner.clear_row(at);
        owner.curves.extend(curves);
        owner.lfos.extend(lfos);
        owner.settle();
    }

    pub fn carry_copies<'a>(&mut self, host: Host, landed: impl IntoIterator<Item = usize>, copies: impl IntoIterator<Item = &'a Copied>) {
        if self.lock {
            return;
        }
        for (at, copied) in landed.into_iter().zip(copies) {
            self.carry_lanes(host, at, copied);
        }
    }

    pub fn effect_rows(&self, host: Host, rows: &[usize]) -> Vec<usize> {
        let rack = self.rack(host);
        rows.iter().copied().filter(|&row| rack.get(row).is_some_and(Row::is_effect)).collect()
    }

    pub fn copyable(&self, from: Host, rows: &[usize], to: Host) -> bool {
        if from == to || !self.hosts_here(from) || !self.hosts_here(to) {
            return false;
        }
        let rack = self.rack(from);
        let held = held_rows(rack, &self.effect_rows(from, rows));
        let holds = |row: &usize| rack[*row].row_kind().is_some_and(|kind| self.cores(to).holds(kind, false));
        !held.is_empty() && held.iter().all(holds) && held.iter().map(|&row| rack[row].times()).sum::<usize>() <= room(self.rack(to))
    }

    pub fn copy_rows(&mut self, from: Host, rows: &[usize], to: Host) -> Option<CopiedRows> {
        if !self.copyable(from, rows, to) {
            return None;
        }
        let held = held_rows(self.rack(from), &self.effect_rows(from, rows));
        let copies: Vec<Copied> = held.iter().filter_map(|&row| self.copied_row(from, row)).collect();
        let wired: Vec<Row> = copies.iter().map(|copied| self.copy_of(to, copied)).collect();
        let unwired = copies.iter().zip(&wired).filter(|(copied, now)| copied.row != **now).count();
        let target = self.rack(to);
        let at = target.len() - usize::from(target.last().is_some_and(Row::is_bus));
        let (joined, landed) = self.insert_rows(to, at, wired);
        self.carry_copies(to, landed.clone(), &copies);
        let placed: Vec<(Vec<Curve>, Vec<LaneLfo>)> = landed.clone().zip(&copies).map(|(at, copied)| copied.lanes_at(at)).collect();
        let lanes = Automation { curves: placed.iter().flat_map(|(curves, _)| curves.iter().cloned()).collect(), lfos: placed.into_iter().flat_map(|(_, lfos)| lfos).collect() };
        Some(CopiedRows { rows: held, joined, landed, lanes, carried: !self.lock, unwired })
    }

    pub fn replace_group(&mut self, host: Host, index: usize, mut new: Vec<Row>) -> Vec<Option<usize>> {
        settle_chains(&mut new);
        let mut rows = self.rack(host).clone();
        let before = rows.len();
        let mut items = layout(&rows, 0);
        if let Some(&first) = new.first()
            && index < before
        {
            match items.iter().position(|item| item.first() == index) {
                Some(at) => {
                    items[at] = match first.chains() {
                        Some(_) => Item::Group(index, band_rows(&new, 0).map(|band| band.map(|row| before + row - 1).collect())),
                        None => Item::Row(index),
                    };
                    rows.extend_from_slice(&new[1..group(&new, 0).end]);
                    rows[index] = first;
                }
                None if first.chainable() => rows[index] = first,
                None => {}
            }
        }
        self.relay(host, rows, &items)
    }
}
