use crate::arp::MidiRow;
use sdk::draw::{DrawList, Rect, Tone};
use sdk::face::{self, CELL, FRAME, PITCH};
use fx::Kind;
use crate::grid;
use sdk::keyboard::Key;
use sdk::typed::Typed;
use crate::project::{BUSES, Cores, RACK_ROWS, Row, RowKind, band_rows, group, idle_rows, level, set_level, shown as window, split, taken, top_of, tops};

pub const H: i32 = face::H;
pub const SHOWN: usize = face::ROWS as usize;
const MASTER: usize = 0;
const HEAD: usize = 2;
const TABS_Y: i32 = 0;
const MASTER_Y: i32 = PITCH;
const ARM: i32 = 4;
const THROW: f64 = 100.0;
const SEARCH: &str = "Search";
const PICKS: [(Pick, &str); Kind::ALL.len() + 3] = {
    let mut picks = [(Pick::Paste, "PASTE"); Kind::ALL.len() + 3];
    picks[1] = (Pick::Midi, MidiRow::LABEL);
    picks[2] = (Pick::Core, "Core");
    let mut index = 0;
    while index < Kind::ALL.len() {
        picks[index + 3] = (Pick::Effect(Kind::ALL[index]), Kind::ALL[index].label());
        index += 1;
    }
    picks
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Nothing,
    Grip(usize),
    Name(usize),
    Solo(usize),
    Bypass(usize),
    Bus(usize),
    Add,
    Option(usize),
    Panel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Paste,
    Midi,
    Core,
    Effect(Kind),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Offer {
    pub cores: Cores,
    pub paste: bool,
    pub chained: bool,
}

impl Offer {
    fn tracked(self) -> bool {
        self.cores != Cores::Refused
    }

    fn lists(self, pick: Pick) -> bool {
        match pick {
            Pick::Paste => self.paste,
            Pick::Midi | Pick::Core => self.cores.holds(RowKind::Notes, self.chained),
            Pick::Effect(kind) if !kind.offered() => false,
            Pick::Effect(Kind::Parallel) => self.cores.holds(RowKind::Parallel, self.chained),
            Pick::Effect(_) => self.cores.holds(RowKind::Effect, self.chained),
        }
    }

    fn picks(self) -> impl Iterator<Item = (Pick, &'static str)> {
        PICKS.into_iter().filter(move |(pick, _)| self.lists(*pick))
    }

    fn matched(self, text: &str) -> Vec<(Pick, &'static str)> {
        let text = text.to_ascii_lowercase();
        let mut matched: Vec<(Pick, &'static str)> = self.picks().filter(|(_, label)| label.to_ascii_lowercase().contains(&text)).collect();
        matched.sort_by_key(|(_, label)| !label.to_ascii_lowercase().starts_with(&text));
        matched
    }

    fn labels(self, text: &str) -> Vec<&'static str> {
        self.matched(text).into_iter().map(|(_, label)| label).collect()
    }

    fn pick(self, text: &str, option: usize) -> Option<Pick> {
        self.matched(text).get(option).map(|(pick, _)| *pick)
    }
}

#[derive(Clone, Copy)]
struct Mix {
    row: usize,
    origin_y: i32,
    origin: f64,
    moved: bool,
}

#[derive(Clone, Copy)]
struct Level {
    bus: usize,
    origin_y: i32,
    origin: f64,
    moved: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bound {
    Here,
    Send,
    Column,
    Track(usize),
    Away,
}

#[derive(Clone, Copy)]
struct Grip {
    row: usize,
    grab: i32,
    origin_y: i32,
    at: (i32, i32),
    armed: bool,
    removable: bool,
    bound: Bound,
    pinned: bool,
}

#[derive(Clone)]
struct Marquee {
    origin: (i32, i32),
    at: (i32, i32),
    armed: bool,
    hit: Option<usize>,
    before: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Listing {
    Rack,
    Band(usize, usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Open(usize),
    Mix(usize),
    Restore(usize),
    Insert(Pick),
    Move(usize, usize),
    Remove(usize),
    RemovePicked,
    Land(usize),
    Board(usize, usize),
    Solo(usize),
    Times(usize),
}

#[derive(Clone)]
struct Panel {
    pressed: Option<usize>,
    text: Typed,
    chosen: usize,
    scroll: usize,
    wheel: i32,
}

impl Panel {
    fn new() -> Panel {
        Panel { pressed: None, text: Typed::default(), chosen: 0, scroll: 0, wheel: 0 }
    }

    fn first(&self, found: usize, sight: usize) -> usize {
        self.scroll.min(found.saturating_sub(sight))
    }
}

pub struct Rack {
    w: i32,
    rows: usize,
    hover: Hit,
    mix: Option<Mix>,
    level: Option<Level>,
    grip: Option<Grip>,
    marquee: Option<Marquee>,
    panel: Option<Panel>,
    picked: Vec<usize>,
    guest: Option<(usize, i32)>,
    scroll: usize,
    wheel: i32,
    bus: usize,
    lead: usize,
    listing: Listing,
    listed: Vec<usize>,
    room: bool,
    cores: usize,
}

fn fixed(rows: &[Row], row: usize) -> bool {
    row == MASTER && rows.first().is_some_and(Row::is_midi)
}

fn removable(rows: &[Row], row: usize, offer: Offer, cores: usize) -> bool {
    !fixed(rows, row) && (!rows[row].is_core() || offer.cores != Cores::Required || cores > 1)
}

fn numbered(times: usize, hovered: bool, lifted: bool) -> bool {
    times > 1 || (hovered && !lifted)
}

fn touching(a: Rect, b: Rect) -> bool {
    let shared = a.intersect(b);
    shared.w.min(shared.h) > 0 && shared.w.max(shared.h) > 2 * FRAME
}

impl Rack {
    pub fn new(w: i32, rows: usize) -> Rack {
        Rack { w, rows, hover: Hit::Nothing, mix: None, level: None, grip: None, marquee: None, panel: None, picked: Vec::new(), guest: None, scroll: 0, wheel: 0, bus: 0, lead: 0, listing: Listing::Rack, listed: Vec::new(), room: true, cores: 0 }
    }

    pub fn close(&mut self) {
        *self = Rack { scroll: self.scroll, bus: self.bus, listing: self.listing, ..Rack::new(self.w, self.rows) };
    }

    pub fn list(&mut self, listing: Listing) {
        self.listing = listing;
    }

    pub fn fit(&mut self, w: i32) {
        self.w = w;
    }

    fn racked(&self) -> bool {
        self.listing == Listing::Rack
    }

    fn lists(&self, rows: &[Row], row: usize) -> usize {
        if self.racked() { top_of(rows, row) } else { row }
    }

    pub fn rewind(&mut self) {
        self.scroll = 0;
        self.wheel = 0;
        self.bus = 0;
    }

    pub fn bus(&self) -> usize {
        self.bus
    }

    fn frame(&mut self, rows: &[Row]) {
        let tabbed = self.racked() && fixed(rows, MASTER);
        self.listed = match self.listing {
            Listing::Rack => {
                let window = if tabbed { window(rows, self.bus) } else { 0..rows.len() };
                tops(rows).into_iter().filter(|row| window.contains(row)).collect()
            }
            Listing::Band(head, band) => band_rows(rows, head).get(band).cloned().map_or_else(Vec::new, |band| band.collect()),
        };
        self.lead = if tabbed { HEAD } else { 0 };
        self.room = taken(rows) < RACK_ROWS;
        self.cores = rows.iter().filter(|row| row.is_core()).count();
    }

    fn turn(&mut self, bus: usize) {
        if bus != self.bus {
            self.bus = bus;
            self.picked.retain(|picked| *picked == MASTER);
            self.scroll = 0;
            self.wheel = 0;
        }
    }

    fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w, self.rows as i32 * PITCH + FRAME)
    }

    fn slots(&self) -> usize {
        self.rows - self.lead
    }

    fn slot_y(&self, slot: usize) -> i32 {
        (slot + self.lead) as i32 * PITCH
    }

    fn place(&self, row: usize) -> Option<usize> {
        self.listed.iter().position(|listed| *listed == row)
    }

    fn row_y(&self, row: usize) -> i32 {
        self.slot_y(self.place(row).unwrap_or(0).saturating_sub(self.top()))
    }

    fn tabs(&self) -> impl Iterator<Item = (usize, Rect)> {
        let edge = |bus: usize| bus as i32 * (self.w - FRAME) / BUSES as i32;
        (0..BUSES).filter(|_| self.lead > 0).map(move |bus| (bus, Rect::new(edge(bus), TABS_Y, edge(bus + 1) + FRAME - edge(bus), CELL)))
    }

    fn grip_cell(&self, y: i32) -> Rect {
        Rect::new(0, y, CELL, CELL)
    }

    fn name_cell(&self, y: i32) -> Rect {
        Rect::new(PITCH, y, self.w - 2 * PITCH, CELL)
    }

    fn square_cell(&self, y: i32) -> Rect {
        Rect::new(self.w - CELL, y, CELL, CELL)
    }

    fn row_cells(&self, y: i32) -> [Rect; 3] {
        [self.grip_cell(y), self.name_cell(y), self.square_cell(y)]
    }

    fn row_rect(&self, y: i32) -> Rect {
        Rect::new(0, y, self.w, CELL)
    }

    fn master(&self) -> Option<(usize, i32)> {
        (self.lead > 0).then_some((MASTER, MASTER_Y))
    }

    fn max_scroll(&self) -> usize {
        (self.listed.len() + usize::from(self.room)).saturating_sub(self.slots())
    }

    fn top(&self) -> usize {
        self.scroll.min(self.max_scroll())
    }

    fn shown(&self) -> &[usize] {
        let top = self.top().min(self.listed.len());
        &self.listed[top..(top + self.slots()).min(self.listed.len())]
    }

    fn placed(&self) -> impl Iterator<Item = (usize, i32)> {
        self.master().into_iter().chain(self.shown().iter().enumerate().map(|(slot, &row)| (row, self.slot_y(slot))))
    }

    fn add_slot(&self) -> Option<usize> {
        self.room.then(|| self.listed.len().checked_sub(self.top())).flatten().filter(|&slot| slot < self.slots())
    }

    fn add_cell(&self) -> Option<Rect> {
        self.add_slot().map(|slot| self.name_cell(self.slot_y(slot)))
    }

    fn slot_at(&self, top: i32) -> usize {
        (top - self.slot_y(0) + PITCH / 2).div_euclid(PITCH).clamp(0, self.slots() as i32 - 1) as usize
    }

    fn drop_row(&self, grip: Grip) -> usize {
        let slot = self.slot_at(grip.at.1 - grip.grab);
        self.listed.get((slot + self.top()).min(self.listed.len().saturating_sub(1))).copied().unwrap_or(grip.row)
    }

    fn guest_place(&self, top: i32) -> usize {
        (self.slot_at(top) + self.top()).min(self.listed.len())
    }

    fn start(&self, rows: &[Row]) -> usize {
        match self.listing {
            Listing::Rack if self.lead > 0 => window(rows, self.bus).start,
            Listing::Rack => 0,
            Listing::Band(head, band) => band_rows(rows, head).get(band).map_or(head + 1, |rows| rows.start),
        }
    }

    fn inside(&self, x: i32, y: i32) -> bool {
        self.bounds().contains(x, y)
    }

    fn discards(&self, x: i32, y: i32) -> bool {
        !self.inside(x, y) || self.add_cell().is_some_and(|cell| cell.contains(x, y))
    }

    fn grouped(&self, row: usize) -> bool {
        self.picked.contains(&row)
    }

    fn text(&self) -> &str {
        self.panel.as_ref().map_or("", |panel| panel.text.as_str())
    }

    fn search_cell(&self) -> Rect {
        self.row_rect(0)
    }

    fn menu_rect(&self) -> Rect {
        self.bounds()
    }

    fn sight(&self) -> usize {
        self.rows - 1
    }

    fn option_cell(&self, place: usize) -> Rect {
        self.row_rect((1 + place) as i32 * PITCH)
    }

    pub fn typing(&self) -> bool {
        self.panel.is_some()
    }

    pub fn typed_mut(&mut self) -> Option<&mut Typed> {
        self.panel.as_mut().map(|panel| &mut panel.text)
    }

    pub fn search(&mut self, rows: &[Row]) -> bool {
        self.frame(rows);
        if !self.room {
            return false;
        }
        self.panel = Some(Panel::new());
        true
    }

    pub fn type_key(&mut self, key: Key, shift: bool, command: bool, offer: Offer) -> (bool, Option<Action>) {
        let limit = face::entry_glyphs(self.w - 2 * PITCH);
        let sight = self.sight();
        let Some(panel) = &mut self.panel else {
            return (false, None);
        };
        let found = offer.matched(&panel.text).len();
        match key {
            Key::Escape => {
                self.panel = None;
                (true, None)
            }
            Key::Return => {
                let pick = offer.pick(&panel.text, panel.chosen);
                self.panel = None;
                (true, pick.map(Action::Insert))
            }
            Key::Up | Key::Down => {
                let chosen = if key == Key::Up { panel.chosen.saturating_sub(1) } else { (panel.chosen + 1).min(found.saturating_sub(1)) };
                let scroll = panel.first(found, sight).clamp((chosen + 1).saturating_sub(sight), chosen);
                let changed = chosen != panel.chosen || scroll != panel.scroll;
                (panel.chosen, panel.scroll) = (chosen, scroll);
                (changed, None)
            }
            Key::Delete => {
                (panel.chosen, panel.scroll) = (0, 0);
                (panel.text.pop().is_some(), None)
            }
            Key::Char(c) if !command && panel.text.chars().count() < limit => {
                panel.text.push(if shift { c.to_ascii_uppercase() } else { c });
                (panel.chosen, panel.scroll) = (0, 0);
                (true, None)
            }
            Key::Char(_) | Key::Space | Key::Tab | Key::Left | Key::Right => (false, None),
        }
    }

    pub fn dragging(&self) -> bool {
        self.mix.is_some() || self.level.is_some() || self.grip.is_some() || self.marquee.is_some()
    }

    pub fn by_travel(&self) -> bool {
        self.mix.is_some() || self.level.is_some()
    }

    pub fn panel_open(&self) -> bool {
        self.panel.is_some()
    }

    pub fn close_panel(&mut self) -> bool {
        self.panel.take().is_some()
    }

    pub fn on_panel(&self, x: i32, y: i32) -> bool {
        self.panel.is_some() && self.menu_rect().contains(x, y)
    }

    pub fn held(&self) -> Option<(usize, i32)> {
        self.lifting().map(|grip| (grip.row, grip.grab))
    }

    fn lifting(&self) -> Option<Grip> {
        self.grip.filter(|grip| !grip.pinned)
    }

    pub fn handled(&self) -> Option<usize> {
        match self.hover {
            Hit::Grip(row) if self.lifting().is_none_or(|grip| !grip.armed) => Some(row),
            _ => None,
        }
    }

    pub fn landing(&self) -> Option<usize> {
        self.grip.filter(|grip| grip.armed && grip.bound == Bound::Send).map(|grip| grip.row)
    }

    pub fn boarding(&self) -> Option<usize> {
        match self.lifting().filter(|grip| grip.armed)?.bound {
            Bound::Track(track) => Some(track),
            Bound::Here | Bound::Send | Bound::Column | Bound::Away => None,
        }
    }

    pub fn expect(&mut self, guest: Option<(usize, i32)>) -> bool {
        let changed = guest != self.guest;
        self.guest = guest;
        changed
    }

    pub fn arrival(&mut self, rows: &[Row]) -> Option<(usize, usize)> {
        self.frame(rows);
        let (_, top) = self.guest?;
        let place = self.guest_place(top);
        let at = match self.listed.get(place) {
            Some(&row) => row,
            None => self.listed.last().map_or_else(|| self.start(rows), |&last| group(rows, last).end),
        };
        Some((place, at))
    }

    pub fn picked(&self) -> Vec<usize> {
        let mut picked = self.picked.clone();
        picked.sort_unstable();
        picked
    }

    pub fn pick(&mut self, rows: &[Row], picked: Vec<usize>) {
        let mut listed: Vec<usize> = Vec::new();
        for row in picked.into_iter().map(|row| self.lists(rows, row)) {
            if !listed.contains(&row) {
                listed.push(row);
            }
        }
        if let Some(&first) = listed.iter().filter(|&&row| !fixed(rows, row)).min() {
            self.reveal(rows, first);
        }
        self.picked = listed;
    }

    pub fn reveal(&mut self, rows: &[Row], row: usize) {
        let row = self.lists(rows, row);
        if self.racked() && fixed(rows, MASTER) && row != MASTER && split(rows) != Some(row) {
            self.turn(usize::from(split(rows).is_some_and(|at| row > at)));
        }
        self.frame(rows);
        if let Some(place) = self.place(row) {
            self.scroll_to(place);
        }
    }

    fn scroll_to(&mut self, place: usize) {
        if place < self.scroll {
            self.scroll = place;
        } else if place >= self.scroll + self.slots() {
            self.scroll = place + 1 - self.slots();
        }
    }

    pub fn wheel(&mut self, dy: i32, rows: &[Row], offer: Offer) -> bool {
        self.frame(rows);
        let sight = self.sight();
        if let Some(panel) = &mut self.panel {
            let found = offer.matched(&panel.text).len();
            panel.wheel += dy;
            let steps = panel.wheel / PITCH;
            panel.wheel -= steps * PITCH;
            let most = found.saturating_sub(sight) as i32;
            let scroll = (panel.first(found, sight) as i32 - steps).clamp(0, most) as usize;
            let changed = scroll != panel.scroll;
            panel.scroll = scroll;
            return changed;
        }
        self.wheel += dy;
        let steps = self.wheel / PITCH;
        self.wheel -= steps * PITCH;
        let scroll = (self.top() as i32 - steps).clamp(0, self.max_scroll() as i32) as usize;
        let changed = scroll != self.scroll;
        self.scroll = scroll;
        changed
    }

    pub fn pick_all(&mut self, rows: &[Row]) -> bool {
        self.frame(rows);
        self.picked = self.master().map(|(row, _)| row).into_iter().chain(self.listed.iter().copied()).collect();
        !self.picked.is_empty()
    }

    pub fn unpick(&mut self) -> bool {
        let had = !self.picked.is_empty();
        self.picked.clear();
        had
    }

    pub fn remap(&mut self, map: impl Fn(usize) -> Option<usize>) {
        self.picked = self.picked.iter().filter_map(|&picked| map(picked)).collect();
    }

    fn hit(&self, x: i32, y: i32, rows: &[Row], offer: Offer) -> Hit {
        if let Some(panel) = &self.panel {
            if !self.menu_rect().contains(x, y) {
                return Hit::Nothing;
            }
            let (found, sight) = (offer.matched(&panel.text).len(), self.sight());
            let first = panel.first(found, sight);
            return (0..sight).find(|&place| self.option_cell(place).contains(x, y)).map(|place| first + place).filter(|&option| option < found).map_or(Hit::Panel, Hit::Option);
        }
        if let Some((bus, _)) = self.tabs().find(|(_, cell)| cell.contains(x, y)) {
            return Hit::Bus(bus);
        }
        for (row, line) in self.placed() {
            if self.grip_cell(line).contains(x, y) {
                return Hit::Grip(row);
            }
            if self.square_cell(line).contains(x, y) {
                return match (rows[row].is_core(), offer.tracked()) {
                    (true, true) => Hit::Solo(row),
                    (true, false) => Hit::Nothing,
                    (false, _) => Hit::Bypass(row),
                };
            }
            if self.name_cell(line).contains(x, y) {
                return Hit::Name(row);
            }
        }
        if self.add_cell().is_some_and(|cell| cell.contains(x, y)) {
            return Hit::Add;
        }
        Hit::Nothing
    }

    pub fn name_at(&mut self, x: i32, y: i32, rows: &[Row], offer: Offer) -> Option<usize> {
        self.frame(rows);
        match self.hit(x, y, rows, offer) {
            Hit::Name(row) => Some(row),
            _ => None,
        }
    }

    pub fn hover(&mut self, point: Option<(i32, i32)>, rows: &[Row], offer: Offer) -> bool {
        self.frame(rows);
        let hit = point.map_or(Hit::Nothing, |(x, y)| self.hit(x, y, rows, offer));
        let changed = hit != self.hover;
        self.hover = hit;
        changed
    }

    pub fn down(&mut self, x: i32, y: i32, clicks: i32, shift: bool, offer: Offer, rows: &mut Vec<Row>) -> (bool, Option<Action>) {
        self.frame(rows);
        let hit = self.hit(x, y, rows, offer);
        self.hover = hit;
        if let Some(panel) = &mut self.panel {
            match hit {
                Hit::Option(index) => panel.pressed = Some(index),
                Hit::Panel => panel.pressed = None,
                _ => self.panel = None,
            }
            return (true, None);
        }
        if let Hit::Bus(bus) = hit {
            if clicks >= 2 {
                return (set_level(rows, bus, 1.0), None);
            }
            self.level = Some(Level { bus, origin_y: y, origin: level(rows, bus), moved: false });
            return (false, None);
        }
        if shift {
            let hit = match hit {
                Hit::Grip(row) | Hit::Name(row) => Some(row),
                _ => None,
            };
            self.marquee = Some(Marquee { origin: (x, y), at: (x, y), armed: false, hit, before: self.picked.clone() });
            return (false, None);
        }
        match hit {
            Hit::Grip(row) if fixed(rows, row) => {
                self.picked = vec![row];
                self.grip = Some(Grip { row, grab: y - MASTER_Y, origin_y: y, at: (x, y), armed: false, removable: false, bound: Bound::Here, pinned: true });
                (true, None)
            }
            Hit::Grip(row) => {
                let lifts = |picked: usize| picked < rows.len() && removable(rows, picked, offer, self.cores);
                let removable = if self.grouped(row) { self.picked.iter().any(|&picked| lifts(picked)) } else { removable(rows, row, offer, self.cores) };
                self.grip = Some(Grip { row, grab: y - self.row_y(row), origin_y: y, at: (x, y), armed: false, removable, bound: Bound::Here, pinned: false });
                (false, None)
            }
            Hit::Name(row) if !rows[row].mixes() => {
                self.picked = vec![row];
                (true, Some(Action::Open(row)))
            }
            Hit::Name(row) => {
                if clicks >= 2 {
                    return (false, Some(Action::Restore(row)));
                }
                self.mix = Some(Mix { row, origin_y: y, origin: rows[row].mix(), moved: false });
                (false, Some(Action::Mix(row)))
            }
            Hit::Solo(row) => (true, Some(Action::Solo(row))),
            Hit::Bypass(row) => {
                let (bypass, grouped) = (!rows[row].bypassed(), self.grouped(row));
                for (_, entry) in rows.iter_mut().enumerate().filter(|(at, _)| *at == row || (grouped && self.grouped(*at))) {
                    entry.set_bypass(bypass);
                }
                (true, None)
            }
            Hit::Add => {
                self.panel = Some(Panel::new());
                (true, None)
            }
            Hit::Nothing => (self.unpick(), None),
            Hit::Option(_) | Hit::Panel | Hit::Bus(_) => (false, None),
        }
    }

    pub fn moved(&mut self, x: i32, y: i32, offer: Offer, rows: &mut Vec<Row>, bound: Bound) -> bool {
        if let Some(level) = &mut self.level {
            let dy = level.origin_y - y;
            if !level.moved && dy.abs() < ARM {
                return false;
            }
            level.moved = true;
            return set_level(rows, level.bus, (level.origin + f64::from(dy) / THROW).clamp(0.0, 1.0));
        }
        self.frame(rows);
        if let Some(mix) = &mut self.mix {
            let dy = mix.origin_y - y;
            if !mix.moved && dy.abs() < ARM {
                return false;
            }
            mix.moved = true;
            let amount = (mix.origin + f64::from(dy) / THROW).clamp(0.0, 1.0);
            let changed = rows[mix.row].mix() != amount;
            rows[mix.row].set_mix(amount);
            return changed;
        }
        let outside = !self.inside(x, y);
        if let Some(grip) = &mut self.grip {
            grip.at = (x, y);
            grip.armed |= (y - grip.origin_y).abs() >= ARM || outside;
            grip.bound = bound;
            return grip.armed;
        }
        if let Some(mut marquee) = self.marquee.take() {
            marquee.at = (x, y);
            marquee.armed |= (x - marquee.origin.0).abs() >= ARM || (y - marquee.origin.1).abs() >= ARM;
            if marquee.armed {
                let sweep = grid::marquee(marquee.origin, marquee.at);
                let mut picked = marquee.before.clone();
                for (row, _) in self.placed().filter(|&(_, line)| self.row_rect(line).overlaps(sweep)) {
                    if !picked.contains(&row) {
                        picked.push(row);
                    }
                }
                self.picked = picked;
            }
            let armed = marquee.armed;
            self.marquee = Some(marquee);
            return armed;
        }
        self.hover(Some((x, y)), rows, offer)
    }

    pub fn up(&mut self, x: i32, y: i32, rows: &[Row], offer: Offer) -> (bool, Option<Action>) {
        if let Some(level) = self.level.take() {
            if !level.moved {
                self.turn(level.bus);
            }
            self.frame(rows);
            self.hover = self.hit(x, y, rows, offer);
            return (true, None);
        }
        self.frame(rows);
        if let Some(mix) = self.mix.take() {
            self.hover = self.hit(x, y, rows, offer);
            if mix.moved {
                return (true, None);
            }
            self.picked = vec![mix.row];
            return (true, Some(Action::Open(mix.row)));
        }
        if let Some(grip) = self.grip.take() {
            self.hover = self.hit(x, y, rows, offer);
            if !grip.armed {
                self.picked = vec![grip.row];
                return (true, (self.hover == Hit::Grip(grip.row)).then_some(Action::Times(grip.row)));
            }
            if grip.pinned {
                return (true, None);
            }
            match grip.bound {
                Bound::Track(track) => return (true, Some(Action::Board(grip.row, track))),
                Bound::Away => return (true, None),
                Bound::Send | Bound::Column => return (true, Some(Action::Land(grip.row))),
                Bound::Here => {}
            }
            if grip.removable && self.discards(x, y) {
                return (true, Some(if self.grouped(grip.row) { Action::RemovePicked } else { Action::Remove(grip.row) }));
            }
            let to = self.drop_row(grip);
            return (true, (to != grip.row).then_some(Action::Move(grip.row, to)));
        }
        if let Some(marquee) = self.marquee.take() {
            self.hover = self.hit(x, y, rows, offer);
            if marquee.armed {
                return (true, None);
            }
            let Some(pressed) = marquee.hit else {
                return (false, None);
            };
            match self.picked.iter().position(|picked| *picked == pressed) {
                Some(at) => {
                    self.picked.remove(at);
                }
                None => self.picked.push(pressed),
            }
            return (true, None);
        }
        let Some(pressed) = self.panel.as_ref().and_then(|panel| panel.pressed) else {
            return (false, None);
        };
        let action = if self.hit(x, y, rows, offer) == Hit::Option(pressed) {
            let pick = offer.pick(self.text(), pressed);
            self.panel = None;
            pick.map(Action::Insert)
        } else {
            if let Some(panel) = &mut self.panel {
                panel.pressed = None;
            }
            None
        };
        self.hover = self.hit(x, y, rows, offer);
        (true, action)
    }

    pub fn draw(&mut self, list: &mut DrawList, rows: &[Row], open: Option<usize>, offer: Offer, solo: Option<(usize, bool)>, curved: &[bool]) {
        self.frame(rows);
        let open = open.map(|open| self.lists(rows, open));
        let tracked = offer.tracked();
        let idle = idle_rows(rows);
        let lifted = self.lifting().filter(|grip| grip.armed);
        let bound = lifted.map_or(Bound::Here, |grip| grip.bound);
        let staying = matches!(bound, Bound::Away | Bound::Track(_));
        let landing = matches!(bound, Bound::Send | Bound::Column);
        let discarding = bound == Bound::Here && lifted.is_some_and(|grip| grip.removable && self.discards(grip.at.0, grip.at.1));
        let leaving = landing || discarding;
        let mut order: Vec<usize> = self.listed.clone();
        if let Some(grip) = lifted.filter(|_| !staying) {
            if discarding && self.grouped(grip.row) {
                order.retain(|&row| !(self.grouped(row) && removable(rows, row, offer, self.cores)));
            } else {
                let to = self.place(self.drop_row(grip));
                order.retain(|&row| row != grip.row);
                if let Some(to) = to.filter(|_| !leaving) {
                    order.insert(to.min(order.len()), grip.row);
                }
            }
        }
        if let Some((row, top)) = self.guest {
            order.insert(self.guest_place(top).min(order.len()), row);
        }
        let top = self.top();
        let last = (top + self.slots()).min(order.len());
        let resting = &order[top.min(last)..last];
        let mut lit: Vec<Rect> = Vec::new();
        for (row, y) in self.master().into_iter().chain(resting.iter().enumerate().map(|(slot, &row)| (row, self.slot_y(slot)))) {
            let cells = self.row_cells(y);
            if lifted.is_some_and(|grip| grip.row == row) || self.guest.is_some_and(|(guest, _)| guest == row) {
                for cell in cells {
                    list.frame(cell, FRAME, Tone::Ink100);
                }
                continue;
            }
            self.draw_row(list, cells, row, &rows[row], open == Some(row), solo, curved.get(row) == Some(&true), tracked, idle[row]);
            lit.extend(self.lit(cells, row, &rows[row], open == Some(row), solo, tracked));
        }
        for slot in resting.len()..self.slots() {
            let [grip, name, square] = self.row_cells(self.slot_y(slot));
            list.frame(grip, FRAME, Tone::Ink100);
            list.frame(square, FRAME, Tone::Ink100);
            if self.add_slot() != Some(slot) {
                list.frame(name, FRAME, Tone::Ink100);
            } else if lifted.is_some_and(|grip| grip.removable) {
                face::draw_word_cell(list, name, "X", discarding, false);
                lit.extend(discarding.then_some(name));
            } else {
                face::draw_word_cell(list, name, "+", self.panel.is_some(), self.hover == Hit::Add);
                lit.extend(self.panel.is_some().then_some(name));
            }
        }
        for (bus, cell) in self.tabs() {
            let dragged = self.level.is_some_and(|level| level.bus == bus && level.moved);
            let amount = level(rows, bus);
            let label = if dragged { format!("{:.0}%", amount * 100.0) } else { (bus + 1).to_string() };
            if bus == self.bus && !dragged {
                face::draw_word_cell(list, cell, &label, true, false);
            } else {
                face::draw_value_cell(list, cell, false, amount, &label, dragged || self.hover == Hit::Bus(bus));
            }
        }
        lit.sort_by_key(|cell| (cell.y, cell.x));
        for (at, &cell) in lit.iter().enumerate() {
            for &next in lit[at + 1..].iter().filter(|next| touching(cell, **next)) {
                list.divide(cell, next, FRAME);
            }
        }
        let floating = match lifted {
            Some(grip) if !leaving && !staying => Some((grip.row, grip.at.1 - grip.grab)),
            Some(grip) if bound != Bound::Column => {
                list.frame(self.row_rect(grip.at.1 - grip.grab), FRAME, Tone::Ink25);
                None
            }
            _ => None,
        };
        for (row, lift) in floating.into_iter().chain(self.guest) {
            let cells = self.row_cells(lift);
            for cell in cells {
                list.fill(cell, Tone::Ground);
            }
            self.draw_row(list, cells, row, &rows[row], open == Some(row), solo, curved.get(row) == Some(&true), tracked, idle[row]);
        }
        if let Some(marquee) = self.marquee.as_ref().filter(|marquee| marquee.armed) {
            grid::draw_marquee(list, grid::marquee(marquee.origin, marquee.at).intersect(self.bounds()));
        }
        if let Some(panel) = &self.panel {
            let hovered = match self.hover {
                Hit::Option(index) => Some(index),
                _ => None,
            };
            let (labels, sight) = (offer.labels(&panel.text), self.sight());
            let first = panel.first(labels.len(), sight);
            list.fill(self.menu_rect(), Tone::Ground);
            face::draw_entry_cell(list, self.search_cell(), &panel.text, SEARCH);
            let mut lit: Vec<Rect> = Vec::new();
            for place in 0..sight {
                let cell = self.option_cell(place);
                let Some(label) = labels.get(first + place) else {
                    list.frame(cell, FRAME, Tone::Ink100);
                    continue;
                };
                let index = first + place;
                let on = panel.chosen == index || panel.pressed == Some(index);
                face::draw_word_row(list, cell, label, on, hovered == Some(index));
                lit.extend(on.then_some(cell));
            }
            for pair in lit.windows(2).filter(|pair| touching(pair[0], pair[1])) {
                list.divide(pair[0], pair[1], FRAME);
            }
        }
    }

    fn lit(&self, cells: [Rect; 3], row: usize, entry: &Row, open: bool, soloed: Option<(usize, bool)>, tracked: bool) -> impl Iterator<Item = Rect> {
        let square = if entry.is_core() { tracked && soloed.is_some_and(|(soloed, _)| soloed == row) } else { entry.bypassed() };
        cells.into_iter().zip([self.grouped(row), open, square]).filter(|(_, on)| *on).map(|(cell, _)| cell)
    }

    fn draw_row(&self, list: &mut DrawList, [grip, name, square]: [Rect; 3], row: usize, entry: &Row, open: bool, soloed: Option<(usize, bool)>, curved: bool, tracked: bool, idle: bool) {
        let dragging = self.mix.is_some_and(|mix| mix.row == row && mix.moved);
        let label = if dragging { format!("{:.0}%", entry.mix() * 100.0) } else { String::from(entry.label()) };
        if entry.is_midi() {
            face::draw_word_row(list, name, &label, open, !open && self.hover == Hit::Name(row));
        } else if open {
            face::draw_word_row(list, name, &label, true, false);
        } else {
            face::draw_value_row(list, name, entry.mix(), &label, self.hover == Hit::Name(row) || dragging);
        }
        if curved {
            let inner = face::interior(name);
            face::draw_dot(list, inner.x + inner.w - face::DOT_INSET - face::DOT, inner.y + face::DOT_INSET);
        }
        if entry.is_core() && !tracked {
            face::draw_word_cell(list, square, "", false, false);
        } else if entry.is_core() {
            let state = soloed.filter(|(soloed, _)| *soloed == row);
            face::draw_word_cell(list, square, "S", state.is_some(), self.hover == Hit::Solo(row));
            if state.is_some_and(|(_, fx)| fx) {
                let inner = face::interior(square);
                list.frame(Rect::new(inner.x + FRAME, inner.y + FRAME, inner.w - 2 * FRAME, inner.h - 2 * FRAME), FRAME, Tone::Ground);
            }
        } else if idle && !entry.bypassed() && self.hover != Hit::Bypass(row) {
            list.frame(square, FRAME, Tone::Ink100);
            let inner = face::interior(square);
            list.fill(inner, Tone::Ink50);
            list.text_centered(inner, "B", Tone::Ground, face::LABEL_SCALE);
        } else {
            face::draw_word_cell(list, square, "B", entry.bypassed(), self.hover == Hit::Bypass(row));
        }
        let held = self.grip.is_some_and(|grip| grip.row == row);
        let lifted = self.lifting().is_some_and(|grip| grip.row == row && grip.armed);
        let hovered = held || self.hover == Hit::Grip(row);
        let (inner, ink) = face::lit(list, grip, self.grouped(row), hovered);
        if numbered(entry.times(), hovered, lifted) {
            list.text_centered(inner, &entry.times().to_string(), ink, face::LABEL_SCALE);
        } else {
            face::draw_grip(list, inner, ink);
        }
    }
}
