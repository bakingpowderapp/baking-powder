use super::*;
use super::automation::Armed;
use super::draw_generator::readings;
use super::edit::Clipboard;
use crate::project::{EFFECTS_ONLY, band_rows, chained};
use crate::rack::{Bound, Listing};
use std::ops::Range;

const TV_ROWS: i32 = face::READOUT_ROWS;
const CHAIN_ROWS: usize = (face::ROWS - TV_ROWS - 1) as usize;
const PASTE: &str = "PASTE";

fn band_copies(rows: &[Copied]) -> Vec<&Copied> {
    let copies: Vec<Row> = rows.iter().map(|copied| copied.row).collect();
    tops(&copies).into_iter().filter(|&at| copies[at].chainable()).map(|at| &rows[at]).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Column {
    Rack,
    Band(usize),
}

impl Column {
    fn all() -> impl Iterator<Item = Column> {
        std::iter::once(Column::Rack).chain((0..CHAINS).map(Column::Band))
    }

    pub(super) fn hover(self) -> Hover {
        match self {
            Column::Rack => Hover::Rack,
            Column::Band(band) => Hover::Chain(band),
        }
    }
}

pub(super) struct Panel {
    tv: Picture,
    racks: [Rack; CHAINS],
}

impl Panel {
    pub(super) fn new() -> Panel {
        Panel { tv: Picture::new(), racks: std::array::from_fn(|_| Rack::new(rack_w(), CHAIN_ROWS)) }
    }

    pub(super) fn close(&mut self) {
        for rack in &mut self.racks {
            rack.close();
        }
    }

    pub(super) fn typed_mut(&mut self) -> impl Iterator<Item = &mut Typed> {
        self.racks.iter_mut().filter_map(Rack::typed_mut)
    }

    pub(super) fn reset(&mut self) {
        self.tv.reset();
        for rack in &mut self.racks {
            rack.close();
            rack.rewind();
        }
    }

    pub(super) fn dragging(&self) -> bool {
        self.tv.dragging() || self.racks.iter().any(Rack::dragging)
    }

    pub(super) fn by_travel(&self, command: bool, shift: bool) -> bool {
        self.tv.by_travel(command, shift) || self.racks.iter().any(Rack::by_travel)
    }

    pub(super) fn remap(&mut self, map: impl Fn(usize) -> Option<usize>) {
        for rack in &mut self.racks {
            rack.remap(&map);
        }
    }
}

impl App {
    pub(super) fn parallel_focus(&self) -> Option<(Host, usize)> {
        let (host, row) = self.shown()?;
        let rack = self.project.rack(host);
        let head = top_of(rack, row);
        rack[head].parallel().map(|_| (host, head))
    }

    pub(super) fn parallel_shown(&self) -> bool {
        self.view.aside == Aside::Parallel && self.core_shown() && self.parallel_focus().is_some()
    }

    pub(super) fn parallel_tap(&self) -> Option<Target> {
        let (host, head) = self.parallel_focus().filter(|_| self.parallel_shown())?;
        self.audio.as_ref().map(|audio| audio.tapped(host, head)).filter(|&tapped| tapped != self.watched_insert())
    }

    fn bands_scope(&self, host: Host, head: usize) -> Scope {
        let tapped = self.audio.as_ref().map(|audio| audio.tapped(host, head));
        if tapped == Some(self.watched_insert()) { Scope::Insert } else { Scope::Output }
    }

    fn band_count(&self) -> usize {
        self.parallel_focus().and_then(|(host, head)| self.project.rack(host)[head].parallel().map(|p| p.count())).unwrap_or(0)
    }

    fn parallel_rect(&self) -> Rect {
        let inner = tile_inner(self.aside_cell());
        Rect::new(inner.x - face::FRAME, inner.y - face::FRAME, inner.w + 2 * face::FRAME, inner.h + 2 * face::FRAME)
    }

    fn bands_rect(&self) -> Rect {
        let panel = self.parallel_rect();
        Rect::new(panel.x, panel.y, panel.w, TV_ROWS * face::PITCH + face::FRAME)
    }

    fn band_window(&self) -> (usize, usize) {
        let count = self.band_count();
        let fit = ((self.parallel_rect().w - face::FRAME) / (rack_w() - face::FRAME)).max(1) as usize;
        let shown = count.min(fit);
        let picked = self.parallel.tv.band.unwrap_or(0).min(count.saturating_sub(1));
        ((picked + 1).saturating_sub(shown).min(count - shown), shown)
    }

    fn shown_bands(&self) -> Range<usize> {
        if !self.parallel_shown() {
            return 0..0;
        }
        let (first, shown) = self.band_window();
        first..first + shown
    }

    fn band_span(&self, band: usize) -> (i32, i32) {
        let (panel, (first, shown)) = (self.parallel_rect(), self.band_window());
        let edge = |at: i32| at * (panel.w - face::FRAME) / shown.max(1) as i32;
        let at = band as i32 - first as i32;
        (panel.x + edge(at), edge(at + 1) + face::FRAME - edge(at))
    }

    fn heading_rect(&self, band: usize) -> Rect {
        let (x, w) = self.band_span(band);
        Rect::new(x, self.parallel_rect().y + TV_ROWS * face::PITCH, w, face::CELL)
    }

    fn chain_rect(&self, band: usize) -> Rect {
        let (x, w) = self.band_span(band);
        Rect::new(x, self.parallel_rect().y + (TV_ROWS + 1) * face::PITCH, w, CHAIN_ROWS as i32 * face::PITCH + face::FRAME)
    }

    fn column_rect(&self, column: Column) -> Rect {
        match column {
            Column::Rack => self.rack_rect(),
            Column::Band(band) => self.chain_rect(band),
        }
    }

    pub(super) fn column_point(&self, column: Column, x: i32, y: i32) -> (i32, i32) {
        let rect = self.column_rect(column);
        (x - rect.x, y - rect.y)
    }

    fn columns(&self) -> Vec<Column> {
        std::iter::once(Column::Rack).chain(self.shown_bands().map(Column::Band)).collect()
    }

    fn column_at(&self, x: i32, y: i32) -> Option<Column> {
        if !self.core_shown() {
            return None;
        }
        self.columns().into_iter().find(|&column| self.column_rect(column).contains(x, y))
    }

    fn accepts(&self, column: Column, row: usize) -> bool {
        match column {
            Column::Rack => true,
            Column::Band(_) => self.project.rack(self.host()).get(row).is_some_and(Row::chainable),
        }
    }

    pub(super) fn column_rack(&self, column: Column) -> &Rack {
        match column {
            Column::Rack => &self.rack,
            Column::Band(band) => &self.parallel.racks[band],
        }
    }

    fn column_parts(&mut self, column: Column) -> (&mut Rack, &mut Vec<Row>) {
        let host = self.host();
        let rack = match column {
            Column::Rack => &mut self.rack,
            Column::Band(band) => &mut self.parallel.racks[band],
        };
        (rack, self.project.rack_mut(host))
    }

    fn column_offer(&self, column: Column) -> Offer {
        match column {
            Column::Rack => self.offer(),
            Column::Band(_) => {
                let paste = matches!(&self.clipboard, Clipboard::Rows { rows, .. } if !band_copies(rows).is_empty());
                Offer { cores: self.project.cores(self.host()), paste, chained: true }
            }
        }
    }

    fn sync_bands(&mut self) {
        let Some((_, head)) = self.parallel_focus() else {
            return;
        };
        for band in 0..CHAINS {
            let w = self.chain_rect(band).w;
            let rack = &mut self.parallel.racks[band];
            rack.list(Listing::Band(head, band));
            rack.fit(w);
        }
    }

    pub(super) fn parallel_hover_at(&self, x: i32, y: i32) -> Option<Hover> {
        if !self.parallel_shown() {
            return None;
        }
        if self.bands_rect().contains(x, y) {
            return Some(Hover::Bands);
        }
        for band in self.shown_bands() {
            if self.heading_rect(band).contains(x, y) {
                return Some(Hover::Heading(band));
            }
            if self.chain_rect(band).contains(x, y) {
                return Some(Hover::Chain(band));
            }
        }
        None
    }

    pub(super) fn rack_hover(&mut self, x: i32, y: i32) -> bool {
        self.sync_bands();
        let mut changed = false;
        for column in Column::all() {
            let point = (self.hover == column.hover()).then(|| self.column_point(column, x, y));
            let offer = self.column_offer(column);
            let (rack, rows) = self.column_parts(column);
            changed |= rack.hover(point, rows, offer);
        }
        changed
    }

    fn send_landing(&self, column: Column, x: i32, y: i32) -> Option<usize> {
        let (held, _) = self.column_rack(column).held()?;
        if self.project.rack(self.host())[held].takes_notes() {
            return None;
        }
        (0..SENDS_PER_BANK).find(|&slot| tile_inner(self.send_cell(slot)).contains(x, y))
    }

    pub(super) fn landing_row(&self) -> Option<usize> {
        self.rack.landing().or_else(|| self.parallel.racks.iter().find_map(Rack::landing))
    }

    pub(super) fn handled_row(&self) -> Option<usize> {
        match self.hover {
            Hover::Rack => self.rack.handled(),
            Hover::Chain(band) => self.parallel.racks[band].handled(),
            _ => None,
        }
    }

    pub(super) fn column_down(&mut self, column: Column, x: i32, y: i32, clicks: i32) -> bool {
        self.sync_bands();
        let (cx, cy) = self.column_point(column, x, y);
        let (host, offer, shift) = (self.host(), self.column_offer(column), self.shift);
        if !self.column_rack(column).panel_open() && !shift && clicks < 2 {
            let (rack, rows) = self.column_parts(column);
            let mixed = rack.name_at(cx, cy, rows, offer).and_then(|row| rows[row].mix_aim(row));
            if let Some(aim) = mixed {
                self.seed(host, aim);
            }
        }
        let (rack, rows) = self.column_parts(column);
        let (changed, action) = rack.down(cx, cy, clicks, shift, offer, rows);
        if !self.column_rack(column).picked().is_empty() {
            self.unpick_others(column);
        }
        if let Some(action) = action {
            self.column_action(column, action);
        }
        changed || matches!(action, Some(Action::Restore(_)))
    }

    pub(super) fn arm_rack(&mut self, column: Column, x: i32, y: i32) -> bool {
        self.sync_bands();
        let (cx, cy) = self.column_point(column, x, y);
        let offer = self.column_offer(column);
        let (rack, rows) = self.column_parts(column);
        let mixed = rack.name_at(cx, cy, rows, offer).and_then(|row| rows[row].mix_aim(row));
        mixed.is_some_and(|mixed| self.toggle_aim(Armed::of(mixed)))
    }

    pub(super) fn dragging_column(&self) -> Option<Column> {
        Column::all().find(|&column| self.column_rack(column).dragging())
    }

    pub(super) fn column_moved(&mut self, source: Column, x: i32, y: i32) -> bool {
        self.sync_bands();
        let (cx, cy) = self.column_point(source, x, y);
        let held = self.column_rack(source).held();
        let target = held.and_then(|(row, _)| self.column_at(x, y).filter(|&column| column != source && self.accepts(column, row)));
        let landing = if target.is_some() { None } else { self.send_landing(source, x, y) };
        let bound = match (target, landing) {
            (Some(_), _) => Bound::Column,
            (None, Some(_)) => Bound::Send,
            (None, None) => held.and_then(|(row, _)| self.boarded(row, x, y)).unwrap_or(Bound::Here),
        };
        let offer = self.column_offer(source);
        let (rack, rows) = self.column_parts(source);
        let mut changed = rack.moved(cx, cy, offer, rows, bound);
        for column in Column::all() {
            let guest = held.filter(|_| target == Some(column)).map(|(row, grab)| (row, self.column_point(column, x, y).1 - grab));
            changed |= self.column_parts(column).0.expect(guest);
        }
        changed | self.set_hover(landing.map_or(source.hover(), |slot| Hover::Button(Button::Send(slot))))
    }

    fn boarded(&self, row: usize, x: i32, y: i32) -> Option<Bound> {
        if self.browser_big() || !self.track_viewport().contains(x, y) {
            return None;
        }
        let (host, rows) = (self.host(), self.carried_rows(row));
        Some(self.track_under(x, y).filter(|&track| self.project.copyable(host, &rows, Host::Track(track))).map_or(Bound::Away, Bound::Track))
    }

    pub(super) fn carried_rows(&self, row: usize) -> Vec<usize> {
        let picks = self.picks();
        if picks.contains(&row) { picks } else { vec![row] }
    }

    pub(super) fn boarding(&self) -> Option<usize> {
        Column::all().find_map(|column| self.column_rack(column).boarding())
    }

    pub(super) fn columns_up(&mut self, x: i32, y: i32) -> (bool, bool) {
        self.sync_bands();
        let mut arrival = None;
        for column in Column::all() {
            let (rack, rows) = self.column_parts(column);
            if let Some(found) = rack.arrival(rows) {
                arrival = Some((column, found));
            }
        }
        for column in Column::all() {
            self.column_parts(column).0.expect(None);
        }
        let (mut changed, mut picked) = (false, false);
        for column in Column::all() {
            let (cx, cy) = self.column_point(column, x, y);
            let offer = self.column_offer(column);
            let (rack, rows) = self.column_parts(column);
            let (up, action) = rack.up(cx, cy, rows, offer);
            changed |= up;
            if up && !self.column_rack(column).picked().is_empty() {
                picked = true;
                self.face.unpick();
                self.unpick_wave();
                self.unpick_others(column);
            }
            match (action, arrival) {
                (Some(Action::Land(row)), Some((target, found))) => self.land_in_column(target, row, found),
                (Some(action), _) => self.column_action(column, action),
                (None, _) => continue,
            }
            changed = true;
        }
        (changed, picked)
    }

    pub(super) fn column_wheel(&mut self, x: i32, y: i32, dy: i32) -> Option<bool> {
        let column = self.column_at(x, y)?;
        Some(self.rack_wheel(column, dy))
    }

    pub(super) fn rack_wheel(&mut self, column: Column, dy: i32) -> bool {
        self.sync_bands();
        let offer = self.column_offer(column);
        let (rack, rows) = self.column_parts(column);
        rack.wheel(dy, rows, offer)
    }

    pub(super) fn panel_column(&self) -> Option<Column> {
        Column::all().find(|&column| self.column_rack(column).panel_open())
    }

    pub(super) fn close_search(&mut self, column: Column) -> bool {
        self.column_parts(column).0.close_panel()
    }

    pub(super) fn typing_column(&self) -> Option<Column> {
        Column::all().filter(|_| self.core_shown()).find(|&column| self.column_rack(column).typing())
    }

    pub(super) fn column_key(&mut self, column: Column, key: Key, shift: bool, command: bool) -> bool {
        let offer = self.column_offer(column);
        let (changed, action) = self.column_parts(column).0.type_key(key, shift, command, offer);
        if let Some(action) = action {
            self.column_action(column, action);
        }
        changed
    }

    pub(super) fn search_rack(&mut self) -> bool {
        if !self.core_shown() {
            return false;
        }
        let column = self.open_column();
        self.sync_bands();
        let (rack, rows) = self.column_parts(column);
        rack.search(rows)
    }

    fn column_action(&mut self, column: Column, action: Action) {
        match (column, action) {
            (Column::Band(band), Action::Insert(Pick::Paste)) => {
                if let Clipboard::Rows { rows, song, .. } = self.clipboard.clone() {
                    self.paste_band(band, &rows, song);
                }
            }
            (Column::Band(band), Action::Insert(Pick::Effect(kind))) => {
                let rows = self.fresh_effect(kind);
                let landed = self.parallel_focus().map(|(_, head)| self.land_band(head, band, rows)).unwrap_or_default();
                if let Some(&at) = landed.first() {
                    self.pick_rows(vec![at]);
                    self.rack_action(Action::Open(at));
                }
            }
            (Column::Band(_), Action::Insert(Pick::Midi | Pick::Core)) => {}
            (_, action) => self.rack_action(action),
        }
    }

    fn land_in_column(&mut self, target: Column, row: usize, (place, at): (usize, usize)) {
        let (host, head, held) = (self.host(), self.open_head(), self.held_strip());
        let moved = match target {
            Column::Rack if self.lone() => {
                if self.crowds(1, 0) {
                    return;
                }
                let end = self.project.rack(host).len();
                self.project.automation_mut(host).keep_rows(end);
                self.project.rack_mut(host).push(Row::Bus(Bus::DEFAULT));
                self.project.move_before(host, row, end + 1)
            }
            Column::Rack => self.project.move_before(host, row, at),
            Column::Band(band) => match self.parallel_focus() {
                Some((_, head)) => self.project.move_into_band(host, row, head, band, place),
                None => return,
            },
        };
        self.rows_moved(host, &moved, held);
        if let Some(landed) = moved.get(row).copied().flatten() {
            self.unpick_rows();
            self.sync_bands();
            let (rack, rows) = self.column_parts(target);
            rack.pick(rows, vec![landed]);
        }
        self.keep_panel(head, &moved);
    }

    pub(super) fn open_head(&self) -> Option<usize> {
        let (host, row) = self.shown()?;
        chained(self.project.rack(host), row).map(|(head, _)| head)
    }

    pub(super) fn keep_panel(&mut self, head: Option<usize>, moved: &[Option<usize>]) {
        let Some(head) = head.and_then(|head| moved.get(head).copied().flatten()) else {
            return;
        };
        match self.open.and_then(|open| chained(self.project.rack(self.host()), open)) {
            Some((at, band)) if at == head => self.parallel.tv.band = Some(band),
            _ => self.reopen_head(head),
        }
    }

    fn reopen_head(&mut self, head: usize) {
        self.open = Some(head);
        self.rack_action(Action::Open(head));
    }

    fn land_band(&mut self, head: usize, band: usize, rows: Vec<Row>) -> Vec<usize> {
        let host = self.host();
        if self.crowds(taken(&rows), 0) {
            return Vec::new();
        }
        let held = self.held_strip();
        let before = self.project.rack(host).len();
        self.project.automation_mut(host).keep_rows(before);
        let position = band_rows(self.project.rack(host), head).get(band).map_or(0, |rows| rows.len());
        let (moved, landed) = self.project.insert_in_band(host, head, band, position, rows.into_iter().map(Row::unseeded).collect());
        if moved.iter().enumerate().any(|(row, to)| *to != Some(row)) {
            self.rows_moved(host, &moved, held);
        }
        landed.collect()
    }

    pub(super) fn paste_band(&mut self, band: usize, rows: &[Copied], song: u64) -> bool {
        let Some((host, head)) = self.parallel_focus() else {
            return false;
        };
        let kept = band_copies(rows);
        let left = rows.len() - kept.len();
        if left > 0 {
            self.notice = Some(Notice { band: PASTE, name: format!("{} LEFT OUT", counted(left as i32, ROW)), reason: EFFECTS_ONLY });
        }
        let here = song == self.disk.song;
        let signalled: Vec<Row> = kept.iter().map(|copied| if here { self.project.copy_of(host, copied) } else { copied.row.renumbered(|_| None) }).collect();
        let pasted = self.land_band(head, band, signalled);
        if !self.project.lock {
            self.carry_pasted(host, &pasted, &kept);
        }
        let Some(&last) = pasted.last() else {
            return self.notice.is_some();
        };
        self.pick_rows(pasted);
        self.rack_action(Action::Open(last));
        true
    }

    pub(super) fn picking(&self) -> Option<Column> {
        if !self.rack.picked().is_empty() {
            return Some(Column::Rack);
        }
        self.shown_bands().find(|&band| !self.band_picks(band).is_empty()).map(Column::Band)
    }

    fn band_picks(&self, band: usize) -> Vec<usize> {
        let Some((host, head)) = self.parallel_focus() else {
            return Vec::new();
        };
        let rows = band_rows(self.project.rack(host), head)[band].clone();
        self.parallel.racks[band].picked().into_iter().filter(|row| rows.contains(row)).collect()
    }

    pub(super) fn picks(&self) -> Vec<usize> {
        match self.picking() {
            Some(Column::Rack) => self.rack.picked(),
            Some(Column::Band(band)) => self.band_picks(band),
            None => Vec::new(),
        }
    }

    pub(super) fn unpick_rows(&mut self) -> bool {
        let bands = self.parallel.racks.iter_mut().fold(false, |had, rack| rack.unpick() | had);
        self.rack.unpick() | bands
    }

    fn unpick_others(&mut self, column: Column) {
        for other in Column::all().filter(|&other| other != column) {
            self.column_parts(other).0.unpick();
        }
    }

    fn open_column(&self) -> Column {
        let band = self.shown().and_then(|(host, row)| chained(self.project.rack(host), row)).map(|(_, band)| band);
        band.filter(|band| self.shown_bands().contains(band)).map_or(Column::Rack, Column::Band)
    }

    pub(super) fn pick_all_rows(&mut self) -> bool {
        if !self.core_shown() {
            return false;
        }
        let column = self.open_column();
        self.sync_bands();
        self.unpick_others(column);
        let (rack, rows) = self.column_parts(column);
        rack.pick_all(rows)
    }

    pub(super) fn pick_rows(&mut self, rows: Vec<usize>) {
        let banded = self.parallel_focus().filter(|_| self.parallel_shown()).and_then(|(host, head)| {
            let bands = band_rows(self.project.rack(host), head);
            let band = bands.iter().position(|band| rows.first().is_some_and(|row| band.contains(row)))?;
            rows.iter().all(|row| bands[band].contains(row)).then_some(band)
        });
        let column = banded.map_or(Column::Rack, Column::Band);
        self.sync_bands();
        self.unpick_others(column);
        let (rack, entries) = self.column_parts(column);
        rack.pick(entries, rows);
    }

    pub(super) fn refocus(&mut self, was: Option<(Host, usize)>) {
        let focus = self.parallel_focus();
        if focus != was {
            self.parallel.reset();
        }
        let (Some((host, _)), Some((_, row))) = (focus, self.shown()) else {
            return;
        };
        match chained(self.project.rack(host), row) {
            Some((_, band)) => {
                self.parallel.tv.band = Some(band);
                self.sync_bands();
                self.parallel.racks[band].reveal(self.project.rack(host), row);
            }
            None => self.follow_bands(),
        }
    }

    pub(super) fn follow_bands(&mut self) {
        let Some((host, row)) = self.shown() else {
            return;
        };
        if let Row::Effect(slot) = &self.project.rack(host)[row]
            && slot.kind() == Kind::Parallel
        {
            slot.follow_picture(&self.parallel.tv, &mut self.face);
        }
    }

    pub(super) fn pick_band(&mut self, band: usize) -> bool {
        let Some((host, head)) = self.parallel_focus() else {
            return false;
        };
        self.parallel.tv.band = Some(band);
        if self.shown() != Some((host, head)) {
            self.rack_action(Action::Open(head));
        }
        self.follow_bands();
        true
    }

    fn shed_tv(&mut self, host: Host, head: usize, was: Option<[usize; CHAINS]>) {
        let moved = self.parallel.tv.take_rebanded();
        self.shed(host, head, was, moved);
        if self.parallel_focus() != Some((host, head)) {
            self.reopen_head(head);
        }
    }

    pub(super) fn bands_dragging(&self) -> bool {
        self.parallel.tv.dragging()
    }

    pub(super) fn bands_down(&mut self, x: i32, y: i32, clicks: i32) -> bool {
        let Some((host, head)) = self.parallel_focus() else {
            return false;
        };
        let (inner, shift) = (face::interior(self.bands_rect()), self.shift);
        let was = self.project.rack(host)[head].chains();
        let before = self.parallel.tv.band.take();
        let pressed = self.project.rack_mut(host)[head].effect_mut().is_some_and(|slot| self.parallel.tv.down(x, y, inner, slot, shift, clicks));
        let picked = std::mem::replace(&mut self.parallel.tv.band, before);
        self.shed_tv(host, head, was);
        if let Some(band) = picked {
            self.pick_band(band);
        }
        pressed
    }

    pub(super) fn bands_right(&mut self, x: i32, y: i32) -> bool {
        let Some((host, head)) = self.parallel_focus() else {
            return false;
        };
        let inner = face::interior(self.bands_rect());
        let before = self.parallel.tv.band.take();
        let pressed = self.project.rack_mut(host)[head].effect_mut().is_some_and(|slot| self.parallel.tv.right(x, y, inner, slot));
        let picked = std::mem::replace(&mut self.parallel.tv.band, before);
        if let Some(band) = picked.filter(|_| pressed) {
            self.pick_band(band);
        }
        pressed
    }

    pub(super) fn bands_moved(&mut self, x: i32, y: i32) -> bool {
        let Some((host, head)) = self.parallel_focus() else {
            return false;
        };
        let (inner, command, shift) = (face::interior(self.bands_rect()), self.command, self.shift);
        self.project.rack_mut(host)[head].effect_mut().is_some_and(|slot| self.parallel.tv.moved(x, y, inner, slot, command, shift))
    }

    pub(super) fn bands_up(&mut self) -> bool {
        if !self.parallel.tv.dragging() {
            return false;
        }
        let Some((host, head)) = self.parallel_focus() else {
            return self.parallel.tv.up(None);
        };
        let was = self.project.rack(host)[head].chains();
        let released = self.parallel.tv.up(self.project.rack_mut(host)[head].effect_mut());
        self.shed_tv(host, head, was);
        self.follow_bands();
        released
    }

    pub(super) fn draw_parallel(&mut self) {
        let Some((host, head)) = self.parallel_focus() else {
            return;
        };
        self.sync_bands();
        let tv = self.bands_rect();
        self.list.frame(tv, face::FRAME, Tone::Ink100);
        let scope = self.bands_scope(host, head);
        if let Row::Effect(slot) = self.displayed(host, head) {
            slot.draw_big(&mut self.list, face::interior(tv), &self.parallel.tv, readings(self.audio.as_ref(), host, head, self.ducks.deepest(), scope));
        }
        let (heard, curved, offer) = (self.heard_rack(host), self.curved_rows(host), self.column_offer(Column::Band(0)));
        let (open, picked) = (self.shown().map(|(_, row)| row), self.parallel.tv.band);
        for band in self.shown_bands() {
            let (heading, hovered) = (self.heading_rect(band), self.hover == Hover::Heading(band));
            face::draw_word_cell(&mut self.list, heading, &(band + 1).to_string(), picked == Some(band), hovered);
            let rect = self.chain_rect(band);
            self.list.transform((rect.x, rect.y), 1.0);
            self.parallel.racks[band].draw(&mut self.list, &heard, open, offer, None, &curved);
            self.list.transform((0, 0), 1.0);
        }
    }
}
