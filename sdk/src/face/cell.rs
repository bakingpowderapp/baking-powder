use super::*;
use crate::division::{self, Division};
use crate::json::Json;
use crate::param::{Knob, Scale, Slope, high_cut_off, joined, knobs, low_cut_off};
use Format::*;
use Kind::*;

const MOST_SHOWING: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Rise,
    Centre,
    Pan,
    Toggle,
    Switch,
    Pick,
    Button(Act),
    Page(usize),
    Open(usize, usize),
    Title,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Flatten,
    Match,
}

pub struct Menu<P: 'static> {
    pub get: fn(&P) -> f64,
    pub set: fn(&mut P, f64),
    pub options: &'static [&'static str],
    pub offered: fn(&P, usize) -> bool,
}

impl<P> Menu<P> {
    pub const fn of(field: Field<P>, options: &'static [&'static str], offered: fn(&P, usize) -> bool) -> Menu<P> {
        Menu { get: field.get, set: field.set, options, offered }
    }
}

impl<P> Clone for Menu<P> {
    fn clone(&self) -> Menu<P> {
        *self
    }
}

impl<P> Copy for Menu<P> {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Free,
    Division,
    Sync,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Measure {
    Hertz { fastest: f64 },
    Millis,
}

pub struct Rate<P: 'static> {
    pub part: Part,
    pub sync: Field<P>,
    pub division: Field<P>,
    pub divisions: &'static [Division],
    pub measure: Measure,
}

impl<P> Clone for Rate<P> {
    fn clone(&self) -> Rate<P> {
        *self
    }
}

impl<P> Copy for Rate<P> {}

pub struct Off<P: 'static> {
    pub by: fn(&P) -> f64,
    pub at: fn(f64) -> bool,
}

impl<P> Clone for Off<P> {
    fn clone(&self) -> Off<P> {
        *self
    }
}

impl<P> Copy for Off<P> {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Main,
    Strip,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shows {
    Name,
    Value,
    Headed,
}

impl<P> Rate<P> {
    pub fn synced(&self, patch: &P) -> bool {
        (self.sync.get)(patch) >= 0.5
    }

    pub fn division(&self, patch: &P) -> Division {
        crate::param::choice(self.divisions, (self.division.get)(patch))
    }

    pub fn tempo(&self, patch: &P, bpm: f64) -> f64 {
        let division = self.division(patch);
        match self.measure {
            Measure::Hertz { fastest } => division.hz(bpm).min(fastest),
            Measure::Millis => division.ms(bpm),
        }
    }
}

pub struct Cell<P: 'static> {
    pub row: i32,
    pub column: i32,
    pub span: i32,
    pub height: i32,
    pub kind: Kind,
    pub label: &'static str,
    pub named: Option<fn(&P) -> &'static str>,
    pub menu: Option<Menu<P>>,
    pub param: Param<P>,
    pub scaled: Option<fn(&P) -> Scale>,
    pub format: Format,
    pub options: &'static [&'static str],
    pub printed: &'static [&'static str],
    pub inert: fn(&P) -> bool,
    pub refuses: fn(&P) -> bool,
    pub off: Option<Off<P>>,
    pub icon: Option<Icon>,
    pub tempo: Option<fn(&mut P, f64)>,
    pub rate: Option<Rate<P>>,
    pub place: Option<(Place, Shows)>,
    pub desc: &'static str,
    pub page: Option<usize>,
    pub pages: usize,
    pub held: bool,
    pub tray: Option<usize>,
}

impl<P> Clone for Cell<P> {
    fn clone(&self) -> Cell<P> {
        *self
    }
}

impl<P> Copy for Cell<P> {}

impl<P> Cell<P> {
    pub(super) fn icon_w(&self) -> i32 {
        if self.icon.is_some() { ICON_W + OPTION_PAD } else { 0 }
    }

    pub(super) fn label_of(&self, patch: &P) -> &'static str {
        self.named.map_or(self.label, |named| named(patch))
    }

    pub(super) fn name_of(&self, patch: &P) -> &'static str {
        self.named.map_or(self.param.name, |named| named(patch))
    }

    pub(super) fn called(&self, patch: &P) -> &'static str {
        match self.label_of(patch) {
            "" => self.param.name,
            label => label,
        }
    }

    pub(super) fn scale_of(&self, patch: &P) -> Scale {
        self.scaled.map_or(self.param.scale, |scaled| scaled(patch))
    }

    pub(super) fn switched_off(&self, patch: &P) -> bool {
        self.off.is_some_and(|off| (off.at)((off.by)(patch)))
    }

    pub fn refused(&self, patch: &P) -> bool {
        (self.refuses)(patch) || self.switched_off(patch)
    }
}

pub fn never<P>(_: &P) -> bool {
    false
}

pub fn always<P>(_: &P) -> bool {
    true
}

pub const fn value<P>(kind: Kind, row: i32, column: i32, label: &'static str, param: Param<P>, format: Format) -> Cell<P> {
    Cell { row, column, span: 1, height: 1, kind, label, named: None, menu: None, param, scaled: None, format, options: &[], printed: &[], inert: never, refuses: never, off: None, icon: None, tempo: None, rate: None, place: None, desc: "", page: None, pages: 1, held: false, tray: None }
}

pub const fn toggle<P>(row: i32, column: i32, label: &'static str, band: &'static str, param: &'static str, field: Field<P>) -> Cell<P> {
    Cell { row, column, span: 1, height: 1, kind: Kind::Toggle, label, named: None, menu: None, param: Param::new(band, param, field, Scale::Steps(&OFF_ON)), scaled: None, format: Format::Percent, options: &[], printed: &[], inert: never, refuses: never, off: None, icon: None, tempo: None, rate: None, place: None, desc: "", page: None, pages: 1, held: false, tray: None }
}

pub const fn switch<P>(row: i32, column: i32, words: &'static [&'static str], band: &'static str, param: &'static str, field: Field<P>) -> Cell<P> {
    Cell { row, column, span: 1, height: 1, kind: Kind::Switch, label: "", named: None, menu: None, param: Param::new(band, param, field, Scale::Steps(worded(words))), scaled: None, format: Format::Percent, options: words, printed: &[], inert: never, refuses: never, off: None, icon: None, tempo: None, rate: None, place: None, desc: "", page: None, pages: 1, held: false, tray: None }
}

const fn worded(words: &'static [&'static str]) -> &'static [&'static str] {
    if words.len() > 1 { words } else { &OFF_ON }
}

const fn chosen(options: &'static [&'static str]) -> Scale {
    if options.len() > 1 { Scale::Steps(options) } else { UNIT }
}

pub const fn pick<P>(row: i32, column: i32, span: i32, band: &'static str, param: &'static str, field: Field<P>, options: &'static [&'static str]) -> Cell<P> {
    Cell { row, column, span, height: 1, kind: Kind::Pick, label: "", named: None, menu: None, param: Param::new(band, param, field, chosen(options)), scaled: None, format: Format::Integer, options, printed: &[], inert: never, refuses: never, off: None, icon: None, tempo: None, rate: None, place: None, desc: "", page: None, pages: 1, held: false, tray: None }
}

pub const fn counted<P>(row: i32, column: i32, span: i32, param: Param<P>, options: &'static [&'static str]) -> Cell<P> {
    Cell { span, options, ..value(Kind::Pick, row, column, "", param, Format::Integer) }
}

pub const fn button<P>(row: i32, column: i32, label: &'static str, band: &'static str, param: &'static str, act: Act) -> Cell<P> {
    Cell { row, column, span: 1, height: 1, kind: Kind::Button(act), label, named: None, menu: None, param: Param::new(band, param, field!(zero, ignore), UNIT), scaled: None, format: Format::Percent, options: &[], printed: &[], inert: never, refuses: never, off: None, icon: None, tempo: None, rate: None, place: None, desc: "", page: None, pages: 1, held: false, tray: None }
}

pub const fn page<P>(row: i32, column: i32, label: &'static str, band: &'static str, param: &'static str, index: usize) -> Cell<P> {
    Cell { row, column, span: 1, height: 1, kind: Kind::Page(index), label, named: None, menu: None, param: Param::new(band, param, field!(zero, ignore), UNIT), scaled: None, format: Format::Percent, options: &[], printed: &[], inert: never, refuses: never, off: None, icon: None, tempo: None, rate: None, place: None, desc: "", page: None, pages: 1, held: false, tray: None }
}

pub const fn open<P>(row: i32, column: i32, label: &'static str, band: &'static str, param: &'static str, first: usize, count: usize) -> Cell<P> {
    Cell { kind: Kind::Open(first, count), ..page(row, column, label, band, param, 0) }
}

pub const fn title<P>(row: i32, column: i32, label: &'static str) -> Cell<P> {
    Cell { kind: Kind::Title, ..page(row, column, label, "", "", 0) }
}

pub const fn blank<P>() -> Cell<P> {
    Cell { inert: always, refuses: always, ..title(0, 0, "") }
}

pub const fn desc<P>(cell: Cell<P>, desc: &'static str) -> Cell<P> {
    Cell { desc, ..cell }
}

pub const fn saved<P>(cell: Cell<P>, path: &'static str) -> Cell<P> {
    Cell { param: cell.param.saved(path), ..cell }
}

pub const fn named<P>(cell: Cell<P>, named: fn(&P) -> &'static str) -> Cell<P> {
    Cell { named: Some(named), ..cell }
}

pub const fn menu<P>(cell: Cell<P>, menu: Menu<P>) -> Cell<P> {
    Cell { menu: Some(menu), ..cell }
}

pub const fn printed<P>(cell: Cell<P>, printed: &'static [&'static str]) -> Cell<P> {
    Cell { printed, ..cell }
}

pub const fn unless<P>(cell: Cell<P>, off: fn(&P) -> bool) -> Cell<P> {
    Cell { inert: off, refuses: off, ..cell }
}

pub const fn inert<P>(cell: Cell<P>, inert: fn(&P) -> bool) -> Cell<P> {
    Cell { inert, ..cell }
}

pub const fn refuses<P>(cell: Cell<P>, refuses: fn(&P) -> bool) -> Cell<P> {
    Cell { refuses, ..cell }
}

pub const fn off<P>(cell: Cell<P>, off: Off<P>) -> Cell<P> {
    Cell { off: Some(off), ..cell }
}

pub const fn scaled<P>(cell: Cell<P>, scaled: fn(&P) -> Scale) -> Cell<P> {
    Cell { scaled: Some(scaled), ..cell }
}

pub const fn icon<P>(cell: Cell<P>, icon: Icon) -> Cell<P> {
    Cell { icon: Some(icon), ..cell }
}

pub const fn tempo<P>(cell: Cell<P>, tempo: fn(&mut P, f64)) -> Cell<P> {
    Cell { tempo: Some(tempo), ..cell }
}

pub const fn paged<P>(cell: Cell<P>, page: usize) -> Cell<P> {
    Cell { page: Some(page), ..cell }
}

pub const fn wide<P>(cell: Cell<P>, span: i32) -> Cell<P> {
    Cell { span, ..cell }
}

const fn choosing<P>(cell: Cell<P>) -> Cell<P> {
    match cell.kind {
        Kind::Toggle => Cell { kind: Kind::Pick, format: Format::Integer, options: &OFF_ON, ..cell },
        Kind::Switch => Cell { kind: Kind::Pick, format: Format::Integer, options: worded(cell.options), ..cell },
        _ => cell,
    }
}

const fn beside<P>(main: &Cell<P>, cell: Cell<P>, shows: Shows) -> Cell<P> {
    Cell { place: Some((Place::Strip, shows)), row: main.row, column: main.column, span: main.span, height: main.height, page: main.page, pages: main.pages, tray: main.tray, ..cell }
}

pub const fn pair<P>(main: Cell<P>, main_shows: Shows, companion: Cell<P>, strip_shows: Shows) -> [Cell<P>; 2] {
    [Cell { place: Some((Place::Main, main_shows)), ..choosing(main) }, beside(&main, choosing(companion), strip_shows)]
}

pub const fn rate_square<P>(hertz: Cell<P>, sync: Field<P>, division: Field<P>, fastest: f64) -> [Cell<P>; 3] {
    let band = hertz.param.band;
    let beat = desc(pick(0, 0, 1, band, "DIVISION", division, &division::LABELS), "Synced LFO division");
    let lock = desc(toggle(0, 0, "SYNC", band, "SYNC", sync), "Use tempo division instead of RATE");
    synced(hertz, beat, lock, Rate { part: Part::Free, sync, division, divisions: &Division::ALL, measure: Measure::Hertz { fastest } })
}

pub const fn time_square<P>(millis: Cell<P>, sync: Field<P>, division: Field<P>, names: [&'static str; 2], longest: Division) -> [Cell<P>; 3] {
    let (band, [beat_name, lock_name]) = (millis.param.band, names);
    let beat = desc(pick(0, 0, 1, band, beat_name, division, Division::labels_no_longer_than(longest)), "The time as a division of the beat; picking one syncs the time to tempo");
    let lock = desc(toggle(0, 0, "SYNC", band, lock_name, sync), "Use the division instead of the free time");
    synced(millis, beat, lock, Rate { part: Part::Free, sync, division, divisions: Division::no_longer_than(longest), measure: Measure::Millis })
}

const fn synced<P>(free: Cell<P>, beat: Cell<P>, lock: Cell<P>, rate: Rate<P>) -> [Cell<P>; 3] {
    let [free, beat] = pair(Cell { rate: Some(rate), ..free }, Shows::Value, Cell { rate: Some(Rate { part: Part::Division, ..rate }), inert: free.inert, refuses: free.refuses, ..beat }, Shows::Value);
    [free, beat, beside(&free, Cell { rate: Some(Rate { part: Part::Sync, ..rate }), inert: free.inert, refuses: free.refuses, ..held(lock) }, Shows::Value)]
}

const STEEPNESS: [&str; Slope::ALL.len()] = ["6 DB", "12 DB", "24 DB"];

pub const fn low_cut<P>(hertz: Cell<P>, slope: Field<P>) -> [Cell<P>; 2] {
    cut(hertz, slope, "LOW CUT SLOPE", "How steeply LOW CUT falls: 6, 12 or 24 dB per octave, flat with no bump at any; reads OFF while LOW CUT is off", low_cut_off)
}

pub const fn high_cut<P>(hertz: Cell<P>, slope: Field<P>) -> [Cell<P>; 2] {
    cut(hertz, slope, "HIGH CUT SLOPE", "How steeply HIGH CUT falls: 6, 12 or 24 dB per octave, flat with no bump at any; reads OFF while HIGH CUT is off", high_cut_off)
}

const fn cut<P>(hertz: Cell<P>, slope: Field<P>, name: &'static str, about: &'static str, off: fn(f64) -> bool) -> [Cell<P>; 2] {
    let steepness = desc(pick(0, 0, 1, hertz.param.band, name, slope, &STEEPNESS), about);
    pair(hertz, Shows::Name, Cell { inert: hertz.inert, refuses: hertz.refuses, off: Some(Off { by: hertz.param.get, at: off }), ..steepness }, Shows::Value)
}

const fn leads<P>(cell: &Cell<P>) -> bool {
    !matches!(cell.place, Some((Place::Strip, _)))
}

const fn squares<P, const N: usize>(mut cells: [Cell<P>; N], across: i32, span: i32) -> [Cell<P>; N] {
    let height = (ROWS - READOUT_ROWS) / 2;
    let left = (COLUMNS - across * span) / 2;
    let mut square = -1;
    let mut i = 0;
    while i < N {
        if leads(&cells[i]) {
            square += 1;
        }
        cells[i].row = (square / across) * height;
        cells[i].column = left + (square % across) * span;
        cells[i].span = span;
        cells[i].height = height;
        i += 1;
    }
    cells
}

pub const fn four_by_two<P, const N: usize>(cells: [Cell<P>; N]) -> [Cell<P>; N] {
    squares(cells, 4, COLUMNS / 4)
}

pub const fn four_by_three<P, const N: usize>(cells: [Cell<P>; N]) -> [Cell<P>; N] {
    squares(cells, 4, COLUMNS / 4)
}

pub(super) fn covers<P>(cell: &Cell<P>, row: i32, column: i32) -> bool {
    row >= cell.row && row < cell.row + cell.height && column >= cell.column && column < cell.column + cell.span
}

pub const fn held<P>(cell: Cell<P>) -> Cell<P> {
    Cell { held: true, ..cell }
}

pub const fn viewed<P, const N: usize>(mut cells: [Cell<P>; N], page: usize) -> [Cell<P>; N] {
    let mut i = 0;
    while i < N {
        cells[i].page = Some(page);
        i += 1;
    }
    cells
}

pub const fn trayed<P, const N: usize>(mut cells: [Cell<P>; N], tray: usize) -> [Cell<P>; N] {
    let mut i = 0;
    while i < N {
        cells[i].tray = Some(tray);
        i += 1;
    }
    cells
}

pub const fn widened<P, const N: usize>(mut cells: [Cell<P>; N], span: i32) -> [Cell<P>; N] {
    let mut i = 0;
    while i < N {
        cells[i].column *= span;
        cells[i].span = span;
        i += 1;
    }
    cells
}

pub const fn spanned<P, const N: usize>(mut cells: [Cell<P>; N], page: usize, pages: usize) -> [Cell<P>; N] {
    let mut i = 0;
    while i < N {
        cells[i].page = Some(page);
        cells[i].pages = pages;
        i += 1;
    }
    cells
}

fn words<P>(cell: &Cell<P>) -> f64 {
    cell.options.len().max(2) as f64
}

pub(super) fn next_word<P>(cell: &Cell<P>, value: f64) -> f64 {
    if words(cell) > 2.0 { stepped_word(cell, value, 1) } else { (value.round() + 1.0) % 2.0 }
}

pub(super) fn stuck<P>(cell: &Cell<P>, patch: &P) -> bool {
    let value = (cell.param.get)(patch);
    matches!(cell.kind, Toggle | Switch) && next_word(cell, value) == value
}

pub(super) fn stepped_word<P>(cell: &Cell<P>, value: f64, direction: i32) -> f64 {
    (value.round() + f64::from(direction)).clamp(0.0, words(cell) - 1.0)
}

pub(super) fn word<P>(cell: &Cell<P>, value: f64) -> &'static str {
    match cell.kind {
        Switch => choice(cell.options, value),
        _ => OFF_ON[usize::from(value >= 0.5)],
    }
}

pub const fn flat<P, const N: usize>(parts: &[&[Cell<P>]]) -> [Cell<P>; N] {
    joined(parts, value(Rise, 0, 0, "", Param::new("", "", field!(zero, ignore), UNIT), Percent))
}

pub const EMPTY: [Cell<()>; 0] = [];

fn stepped<P>(cell: &Cell<P>) -> bool {
    matches!(cell.kind, Toggle | Switch | Pick) && cell.param.scale.steps() > 1
}

fn counts<P>(cell: &Cell<P>) -> bool {
    cell.kind == Pick && cell.param.scale.steps() == 0 && cell.options.len() > 1
}

pub fn armable<P>(cell: &Cell<P>) -> bool {
    !cell.held && (matches!(cell.kind, Rise | Centre | Pan) || stepped(cell) || counts(cell))
}

fn first_value<P>(cell: &Cell<P>) -> f64 {
    cell.param.scale.value(0.0)
}

pub(super) fn option_of_value<P>(cell: &Cell<P>, value: f64) -> usize {
    (value - first_value(cell)).round().max(0.0) as usize
}

pub(super) fn value_of_option<P>(cell: &Cell<P>, option: usize) -> f64 {
    first_value(cell) + option as f64
}

fn switching<P>(cell: &Cell<P>) -> bool {
    !cell.held && stepped(cell)
}

pub fn holds<P>(cells: &[Cell<P>], band: &str, param: &str) -> bool {
    cells.iter().any(|cell| cell.held && cell.param.band == band && cell.param.name == param)
}

pub fn automatable<'a, P>(cells: &'a [Cell<P>], band: &str, param: &str) -> Option<&'a Cell<P>> {
    cells.iter().find(|cell| armable(cell) && cell.param.band == band && cell.param.name == param)
}

pub fn switched<'a, P>(cells: &'a [Cell<P>], band: &str, param: &str) -> Option<&'a Cell<P>> {
    cells.iter().find(|cell| switching(cell) && cell.param.band == band && cell.param.name == param)
}

fn earlier_named<P>(cells: &[Cell<P>], index: usize, among: fn(&Cell<P>) -> bool) -> bool {
    let cell = &cells[index];
    cells[..index].iter().any(|earlier| among(earlier) && earlier.param.band == cell.param.band && earlier.param.name == cell.param.name)
}

fn knob<P>(cell: &Cell<P>) -> bool {
    matches!(cell.kind, Rise | Centre | Pan | Toggle | Switch | Pick)
}

pub fn switches<P>(cells: &[Cell<P>]) -> impl Iterator<Item = Param<P>> + '_ {
    (0..cells.len()).filter(|&index| switching(&cells[index]) && !earlier_named(cells, index, switching)).map(|index| cells[index].param)
}

pub fn knobs_of<P: Copy>(cells: &[Cell<P>], default: P, spell: impl Fn(&P, &P) -> Json) -> Vec<Knob> {
    let params: Vec<Param<P>> = (0..cells.len()).filter(|&index| knob(&cells[index]) && !earlier_named(cells, index, knob)).map(|index| cells[index].param).collect();
    knobs(&params, default, spell)
}

pub fn menus_of<P: Copy>(cells: &[Cell<P>], default: P, spell: impl Fn(&P, &P) -> Json) -> Vec<Knob> {
    let params: Vec<Param<P>> = cells.iter().filter_map(|cell| cell.menu.as_ref().map(|menu| Param::new(cell.param.band, cell.param.name, Field { get: menu.get, set: menu.set }, Scale::Steps(menu.options)))).collect();
    knobs(&params, default, spell)
}

fn hides<P>(cells: &[Cell<P>], cell: &Cell<P>, patch: &P) -> bool {
    let closed = |tray: usize| {
        let mut openers = cells.iter().filter(|other| matches!(other.kind, Open(first, count) if (first..first + count).contains(&tray))).peekable();
        openers.peek().is_some() && openers.all(|opener| (opener.inert)(patch))
    };
    (cell.inert)(patch) || cell.switched_off(patch) || idle(cell, patch) || (cell.row < 0 && cell.tray.is_some_and(closed))
}

pub(super) fn part<P>(cell: &Cell<P>) -> Option<Part> {
    cell.rate.map(|rate| rate.part)
}

pub(super) fn place<P>(cell: &Cell<P>) -> Option<Place> {
    cell.place.map(|(place, _)| place)
}

pub(super) fn steps_at_ends<P>(cell: &Cell<P>) -> bool {
    cell.kind == Pick && cell.span >= 2
}

pub(super) fn square_of<P>(cell: &Cell<P>) -> (i32, i32, i32, i32) {
    (cell.row, cell.column, cell.span, cell.height)
}

pub(super) fn idle<P>(cell: &Cell<P>, patch: &P) -> bool {
    match cell.rate {
        Some(rate) if rate.part == Part::Free => rate.synced(patch),
        Some(rate) if rate.part == Part::Division => !rate.synced(patch),
        _ => false,
    }
}

pub(super) fn speed<P>(cell: &Cell<P>, patch: &P, bpm: f64) -> f64 {
    match cell.rate {
        Some(rate) if rate.part == Part::Free && rate.synced(patch) => rate.tempo(patch, bpm),
        _ => (cell.param.get)(patch),
    }
}

fn engage<P>(cell: &Cell<P>, patch: &mut P) {
    match cell.rate {
        Some(rate) if rate.part == Part::Free => (rate.sync.set)(patch, 0.0),
        Some(rate) if rate.part == Part::Division => (rate.sync.set)(patch, 1.0),
        _ => {}
    }
}

pub(super) fn grab<P>(cell: &Cell<P>, patch: &mut P, bpm: f64) {
    if idle(cell, patch) && part(cell) == Some(Part::Free) {
        let shown = speed(cell, patch, bpm);
        (cell.param.set)(patch, clamped(cell, patch, shown));
    }
    engage(cell, patch);
}

fn tries<P>(cell: &Cell<P>, factory: &P, patch: &P) -> Vec<f64> {
    let others: Vec<f64> = match cell.kind {
        Toggle | Switch => (0..words(cell) as usize).map(|step| step as f64).collect(),
        Pick => (0..cell.options.len()).map(|option| value_of_option(cell, option)).collect(),
        _ => [0.0, 1.0].into_iter().map(|end| cell.scale_of(patch).value(end)).collect(),
    };
    std::iter::once((cell.param.get)(factory)).chain(others).collect()
}

pub fn unheard<P: Copy + Patch>(cells: &[Cell<P>], knobs: &[Knob], patch: &P, path: &str, spell: impl Fn(&P, &P) -> Json) -> Option<Vec<(String, Json)>> {
    let named: Vec<(&str, &str)> = knobs.iter().filter(|knob| knob.path == path).map(|knob| (knob.band, knob.name)).collect();
    let owns = |cell: &Cell<P>| named.contains(&(cell.param.band, cell.param.name));
    let carrying: Vec<&Cell<P>> = cells.iter().filter(|cell| knob(cell) && owns(cell)).collect();
    let hidden = |patch: &P| carrying.iter().all(|cell| hides(cells, cell, patch));
    if carrying.is_empty() || !hidden(patch) {
        return None;
    }
    let factory = patch.factory();
    let shows = |index: usize| {
        let cell = &cells[index];
        let now = (cell.param.get)(patch);
        let tried = tries(cell, &factory, patch).into_iter().filter(|value| *value != now).find_map(|value| {
            let mut tried = *patch;
            assign(cell, &mut tried, value);
            (!hidden(&tried)).then_some(tried)
        })?;
        let (after, before) = (spell(&tried, patch), spell(patch, &tried));
        let own = knobs.iter().find(|knob| knob.band == cell.param.band && knob.name == cell.param.name).map(|knob| knob.path.clone());
        let key = own.filter(|key| after.at(key).is_some()).or_else(|| after.changed(&before))?;
        let value = after.at(&key)?.clone();
        Some((key, value))
    };
    let others = (0..cells.len()).filter(|&index| knob(&cells[index]) && !owns(&cells[index]) && !earlier_named(cells, index, knob));
    Some(others.filter_map(shows).take(MOST_SHOWING).collect())
}

pub fn described<P: Copy>(cells: &[Cell<P>], default: P, spell: impl Fn(&P, &P) -> Json) -> Vec<(String, String)> {
    let found = knobs_of(cells, default, spell).into_iter().filter(|knob| !knob.path.contains('[')).filter_map(|knob| {
        let cell = cells.iter().find(|cell| cell.param.band == knob.band && cell.param.name == knob.name)?;
        let text = if cell.desc.is_empty() { format!("{} {}", cell.param.band, cell.param.name) } else { String::from(cell.desc) };
        Some((knob.path, text))
    });
    found.collect()
}

pub fn description(described: &[(String, String)], path: &str) -> String {
    described.iter().find(|(known, _)| known == path).map_or_else(String::new, |(_, text)| text.clone())
}

pub fn value_cell_at<P>(cells: &[Cell<P>], rows: i32, x: i32, y: i32, view: View) -> Option<&Cell<P>> {
    cells.iter().find(|cell| seen(cell, view) && matches!(cell.kind, Rise | Centre | Pan) && area(cell, rows).contains(x, y))
}

pub(super) fn live_at<P>(cells: &[Cell<P>], patch: &P, view: View, index: usize) -> Option<usize> {
    let own = cells.get(index)?;
    let slot = slot_of(own);
    let at = |cell: &Cell<P>| seen(cell, view) && slot_of(cell) == slot;
    cells.iter().position(|cell| at(cell) && !cell.refused(patch)).or_else(|| at(own).then_some(index))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct View {
    pub page: usize,
    pub tray: Option<usize>,
}

pub fn on_page<P>(cell: &Cell<P>, page: usize) -> bool {
    cell.page.is_none_or(|own| page >= own && page < own + cell.pages)
}

pub fn seen<P>(cell: &Cell<P>, view: View) -> bool {
    on_page(cell, view.page) && (cell.row >= 0 || (cell.tray.is_some() && cell.tray == view.tray)) && part(cell) != Some(Part::Sync)
}

pub fn opener<P>(cells: &[Cell<P>], tray: usize) -> Option<usize> {
    cells.iter().position(|cell| cell.tray == Some(tray) && matches!(cell.kind, Rise | Centre | Pan))
}

pub fn pickable<P>(cell: &Cell<P>) -> bool {
    !matches!(cell.kind, Button(_) | Page(_) | Open(..) | Title)
}

pub(super) fn nudgeable<P>(cell: &Cell<P>, patch: &P) -> bool {
    pickable(cell) && !cell.refused(patch)
}

pub(super) fn can_pick<P>(cells: &[Cell<P>], patch: &P, view: View, index: usize) -> bool {
    cells.get(index).is_some_and(|cell| pickable(cell) && !cell.refused(patch)) && live_at(cells, patch, view, index) == Some(index)
}

pub fn index_of<P>(cells: &[Cell<P>], band: &str, param: &str) -> Option<usize> {
    cells.iter().position(|cell| cell.param.band == band && cell.param.name == param)
}

pub fn index_at<P>(cells: &[Cell<P>], patch: &P, rows: i32, x: i32, y: i32, view: View) -> Option<usize> {
    let index = cells.iter().position(|cell| seen(cell, view) && pickable(cell) && area(cell, rows).contains(x, y))?;
    live_at(cells, patch, view, index)
}

pub fn clamped<P>(cell: &Cell<P>, patch: &P, value: f64) -> f64 {
    let scale = cell.scale_of(patch);
    let (low, high) = (scale.value(0.0), scale.value(1.0));
    value.clamp(low.min(high), low.max(high))
}

pub fn assign<P>(cell: &Cell<P>, patch: &mut P, value: f64) {
    let value = match cell.kind {
        Rise | Centre | Pan => clamped(cell, patch, value),
        Toggle | Switch => value.round().clamp(0.0, words(cell) - 1.0),
        Pick => {
            let option = option_of_value(cell, value);
            value_of_option(cell, if cell.options.is_empty() { option } else { option.min(cell.options.len() - 1) })
        }
        Button(_) | Page(_) | Open(..) | Title => return,
    };
    (cell.param.set)(patch, value);
    engage(cell, patch);
}

pub fn restore<P: Patch>(cell: &Cell<P>, patch: &mut P) {
    (cell.param.set)(patch, (cell.param.get)(&patch.factory()));
    engage(cell, patch);
}

pub fn setting_at<P>(cells: &[Cell<P>], patch: &P, index: usize) -> Option<(&'static str, &'static str, f64)> {
    cells.get(index).filter(|cell| pickable(cell)).map(|cell| (cell.param.band, cell.param.name, (cell.param.get)(patch)))
}

pub fn assign_named<P>(cells: &[Cell<P>], patch: &mut P, band: &str, param: &str, value: f64) -> Option<usize> {
    let index = index_of(cells, band, param)?;
    assign(&cells[index], patch, value);
    Some(index)
}

pub fn restore_at<P: Patch>(cells: &[Cell<P>], drawn: &P, patch: &mut P, index: usize) -> Option<(&'static str, &'static str)> {
    let cell = cells.get(index).filter(|cell| nudgeable(cell, drawn))?;
    restore(cell, patch);
    Some((cell.param.band, cell.param.name))
}

pub fn armable_cell<P>(cells: &[Cell<P>], index: usize) -> Option<(&'static str, &'static str)> {
    cells.get(index).filter(|cell| armable(cell)).map(|cell| (cell.param.band, cell.param.name))
}

pub fn armable_at<P>(cells: &[Cell<P>], patch: &P, rows: i32, x: i32, y: i32, view: View) -> Option<(&'static str, &'static str)> {
    let cell = cells.iter().filter(|cell| seen(cell, view) && armable(cell) && area(cell, rows).contains(x, y)).find(|cell| !cell.refused(patch))?;
    Some((cell.param.band, cell.param.name))
}

pub fn automatable_of<P>(cells: &[Cell<P>], band: &str, param: &str) -> Option<(usize, &'static str, &'static str)> {
    let cell = automatable(cells, band, param)?;
    index_of(cells, cell.param.band, cell.param.name).map(|index| (index, cell.param.band, cell.param.name))
}

pub fn spelling<P>(cells: &[Cell<P>], band: &str, param: &str, travel: f64) -> Option<String> {
    automatable(cells, band, param).map(|cell| spelled_value(cell, cell.param.scale.value(travel)))
}

pub fn automated_rect<P>(cells: &[Cell<P>], rows: i32, band: &str, param: &str, view: View) -> Option<Rect> {
    cells.iter().find(|cell| armable(cell) && seen(cell, view) && cell.param.band == band && cell.param.name == param).map(|cell| area(cell, rows))
}

pub fn spelled<P>(cell: &Cell<P>, patch: &P) -> String {
    spelled_value(cell, (cell.param.get)(patch))
}

fn spelled_value<P>(cell: &Cell<P>, value: f64) -> String {
    match cell.kind {
        Rise | Centre | Pan => spell(cell.format, value),
        Toggle | Switch => String::from(word(cell, value)),
        Pick => String::from(cell.options.get(option_of_value(cell, value)).copied().unwrap_or("")),
        Button(_) | Page(_) | Open(..) | Title => String::from(cell.label),
    }
}

const UNITS: [f64; 7] = [0.001, 0.01, 0.1, 1.0, 10.0, 100.0, 1000.0];

fn unit(format: Format, value: f64, direction: f64) -> f64 {
    let shown = spell(format, value);
    UNITS.into_iter().find(|unit| spell(format, value + direction * unit) != shown).unwrap_or(1.0)
}

fn places(format: Format, coarse: bool) -> f64 {
    match (coarse, format) {
        (false, _) => 1.0,
        (true, Semitones) => 12.0,
        (true, _) => 10.0,
    }
}

pub(super) fn turn<P>(cell: &Cell<P>, patch: &mut P, direction: i32, coarse: bool) {
    let direction = f64::from(direction);
    let was = (cell.param.get)(patch);
    let shown = spell(cell.format, was);
    let unit = unit(cell.format, was, direction);
    let places = places(cell.format, coarse);
    let mut value = was;
    loop {
        value = ((value / unit).round() + direction * places) * unit;
        let (before, scale) = ((cell.param.get)(patch), cell.scale_of(patch));
        (cell.param.set)(patch, scale.value(scale.travel(value)));
        let now = (cell.param.get)(patch);
        if now == before || spell(cell.format, now) != shown {
            return;
        }
    }
}
