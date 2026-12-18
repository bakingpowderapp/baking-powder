use sdk::division::{self, Division};
use sdk::draw::{DrawList, Rect};
use sdk::face::{self, Act, Cell, Cells, Face, Faced, Format::*, Kind::*, Off, VALUE_SCALE, button, choice, choose, desc, field, flag, flat, held, inert, linear, off, open, page, paged, pick, refuses, saved, scaled, switch, tempo, title, toggle, trayed, unless, value, viewed, wide, widened, View};
use crate::{Kind, Params};
use sdk::keyboard::Key;
use std::any::Any;
use sdk::param::{Field, Param};
use crate::params::{self as params, FREAK_BANDS, BandStereo, Channel, Chorus, ChorusMode, ChorusStage, Compressor, Curve, DelayMode, Delay, Eq, EqBand, Filtered, Flanger, FlangerShape, FlangerStage, Freak, FreakSlope, Gate, Lookahead, LookaheadCurve, DetectMode, DetectSlope, DetectStereo, Parallel, Pass, Phaser, PhaserShape, PhaserStage, Repeat, RepeatStyle, Reverb, RippleShape, Routing, STAGES, STAGE_LABELS, Shape, Sidechain, Signal, Slope, Slot, Space, Suppressor, Tank, Time, Transient, Utility, VolumeLfo, EQ_BANDS, PASS_BANDS, FLIP_LABELS};
use crate::picture::{draw_banded, draw_curve, draw_duck, draw_filter, draw_duck_tv, draw_ramp, draw_reduction, draw_roll, draw_shape, draw_space, draw_suppress};
use crate::picture::Picture;
use sdk::spectrum::{CURVE, Spectrum};

const DIVISIONS: &[&str] = &division::LABELS;

const fn rate<P>(hertz: Cell<P>, sync: Field<P>, division: Field<P>) -> [Cell<P>; 3] {
    face::rate_square(hertz, sync, division, params::RATE_MAX_HZ)
}

const fn time<P>(millis: Cell<P>, sync: Field<P>, division: Field<P>, names: [&'static str; 2]) -> [Cell<P>; 3] {
    face::time_square(millis, sync, division, names, params::LONGEST_TIME_DIVISION)
}

#[derive(Clone, Copy)]
pub struct Readings<'a> {
    pub gauge: f32,
    pub deepest: f32,
    pub signal: f32,
    pub strips: [[f32; 2]; FREAK_BANDS],
    pub spectrum: Option<&'a Spectrum>,
    pub cuts: [f32; CURVE],
}

macro_rules! filter_cells {
    ($tray:expr, $band:literal, $site:literal, $params:expr, $($unit:tt)+) => {
        trayed(
            [
                desc(toggle(-1, 0, "ON", $band, "ON", flag!($($unit)+.on)), "Filter on"),
                desc(switch(-1, 1, Pass::LABELS, $band, "TYPE", choose!(Pass::ALL, $($unit)+.pass)), "Low-pass, high-pass or band-pass"),
                desc(switch(-1, 2, Slope::LABELS, $band, "SLOPE", choose!(Slope::ALL, $($unit)+.slope)), "Slope in dB per octave"),
                desc(wide(value(Rise, -1, 3, "FREQ", $params.freq, Hertz), 2), concat!("Cutoff; filters ", $site)),
                desc(unless(toggle(-1, 5, "RES", $band, "RESONANT", flag!($($unit)+.resonant)), |p| p.$($unit)+.pass == Pass::Band || p.$($unit)+.slope == Slope::Six), "Resonant cut shaped by Q; needs 12 or 24"),
                desc(unless(value(Rise, -1, 6, "Q", $params.q, TwoPlaces), |p| !p.$($unit)+.peaked()), "Resonance, or band width; 0.71 is flat"),
            ],
            $tray,
        )
    };
}

macro_rules! source {
    ($row:literal, $about:literal) => {
        desc(pick($row, 2, 4, "SIGNAL", "SOURCE", field!(|p| p.signal.source, |p, v| p.signal.source = v.round()), &[]), $about)
    };
}

macro_rules! tap {
    ($row:literal, $span:literal) => {
        desc(wide(saved(switch($row, 6, &["POST", "PRE"], "SIGNAL", "TAP", flag!(signal.pre)), Signal::PRE_EFFECTS), $span), "PRE before source effects; POST at source output")
    };
}

const TAPPED: [&str; 2] = ["POST FX", "PRE FX"];

pub(crate) mod bands;
pub(crate) mod chorus;
pub(crate) mod chorus_n;
pub(crate) mod compressor;
pub(crate) mod delay;
pub(crate) mod delay_n;
pub(crate) mod eq;
pub(crate) mod filter;
pub(crate) mod flanger;
pub(crate) mod flanger_n;
pub(crate) mod freak;
pub(crate) mod gate;
pub(crate) mod parallel;
pub(crate) mod phaser;
pub(crate) mod phaser_n;
pub(crate) mod repeat;
pub(crate) mod reverb;
pub(crate) mod reverb_n;
pub(crate) mod sidechain;
pub(crate) mod space;
pub(crate) mod suppressor;
pub(crate) mod time;
pub(crate) mod transient;
pub(crate) mod utility;
pub(crate) mod volume_lfo;

pub(super) use eq::soloed;

macro_rules! each {
    ($params:expr, |$p:ident| $body:expr) => {
        each!($params, |_cells, $p| $body)
    };
    ($params:expr, |$cells:ident, $p:ident| $body:expr) => {
        match $params {
            Params::Chorus($p) => { let $cells: &[Cell<Chorus>] = &chorus::CELLS; $body }
            Params::ChorusN($p) => { let $cells: &[Cell<params::ChorusN>] = &chorus_n::CELLS; $body }
            Params::Compressor($p) => { let $cells: &[Cell<Compressor>] = &compressor::CELLS; $body }
            Params::Delay($p) => { let $cells: &[Cell<Delay>] = &delay::CELLS; $body }
            Params::DelayN($p) => { let $cells: &[Cell<params::DelayN>] = &delay_n::CELLS; $body }
            Params::Eq($p) => { let $cells: &[Cell<Eq>] = &eq::CELLS; $body }
            Params::Filter($p) => { let $cells: &[Cell<params::Filter>] = &filter::CELLS; $body }
            Params::Flanger($p) => { let $cells: &[Cell<Flanger>] = &flanger::CELLS; $body }
            Params::FlangerN($p) => { let $cells: &[Cell<params::FlangerN>] = &flanger_n::CELLS; $body }
            Params::Freak($p) => { let $cells: &[Cell<Freak>] = &freak::CELLS; $body }
            Params::Gate($p) => { let $cells: &[Cell<Gate>] = &gate::CELLS; $body }
            Params::Parallel($p) => { let $cells: &[Cell<Parallel>] = &parallel::CELLS; $body }
            Params::Phaser($p) => { let $cells: &[Cell<Phaser>] = &phaser::CELLS; $body }
            Params::PhaserN($p) => { let $cells: &[Cell<params::PhaserN>] = &phaser_n::CELLS; $body }
            Params::Repeat($p) => { let $cells: &[Cell<Repeat>] = &repeat::CELLS; $body }
            Params::Reverb($p) => { let $cells: &[Cell<Reverb>] = &reverb::CELLS; $body }
            Params::ReverbN($p) => { let $cells: &[Cell<params::ReverbN>] = &reverb_n::CELLS; $body }
            Params::Sidechain($p) => { let $cells: &[Cell<Sidechain>] = &sidechain::CELLS; $body }
            Params::Space($p) => { let $cells: &[Cell<Space>] = &space::CELLS; $body }
            Params::Suppressor($p) => { let $cells: &[Cell<Suppressor>] = &suppressor::CELLS; $body }
            Params::Time($p) => { let $cells: &[Cell<Time>] = &time::CELLS; $body }
            Params::Transient($p) => { let $cells: &[Cell<Transient>] = &transient::CELLS; $body }
            Params::Utility($p) => { let $cells: &[Cell<Utility>] = &utility::CELLS; $body }
            Params::VolumeLfo($p) => { let $cells: &[Cell<VolumeLfo>] = &volume_lfo::CELLS; $body }
        }
    };
}

pub(crate) const fn readout_rows(kind: Kind) -> i32 {
    match kind {
        Kind::Freak => freak::READOUT_ROWS,
        Kind::Utility => utility::READOUT_ROWS,
        _ => face::READOUT_ROWS,
    }
}

pub(super) fn param_of<P: Cells>(table: &'static [Param<P>], band: &str, name: &str) -> Option<&'static Param<P>> {
    if face::holds(P::CELLS, band, name) {
        return None;
    }
    face::param_of(table, band, name)
}

pub(super) fn params_of<P: Cells>(table: &[Param<P>]) -> Vec<Param<P>> {
    table.iter().copied().filter(|param| !face::holds(P::CELLS, param.band, param.name)).chain(face::switches(P::CELLS)).collect()
}

impl Faced for Slot {
    fn readout_rows(&self) -> i32 {
        each!(&self.params, |p| p.readout_rows())
    }

    fn hover(&self, face: &mut Face, point: Option<(i32, i32)>) -> bool {
        each!(&self.params, |p| p.hover(face, point))
    }

    fn patch(&self) -> &dyn Any {
        self
    }

    fn down(&mut self, face: &mut Face, x: i32, y: i32, bpm: f64, drawn: &dyn Faced) -> bool {
        let Some(drawn) = drawn.patch().downcast_ref::<Slot>() else {
            return false;
        };
        each!(&mut self.params, |p| p.down(face, x, y, bpm, drawn.faced()))
    }

    fn moved(&mut self, face: &mut Face, x: i32, y: i32) -> bool {
        each!(&mut self.params, |p| p.moved(face, x, y))
    }

    fn wheel(&mut self, face: &mut Face, x: i32, y: i32, turn: face::Turn, coarse: bool, bpm: f64, drawn: &dyn Faced) -> bool {
        let Some(drawn) = drawn.patch().downcast_ref::<Slot>() else {
            return false;
        };
        each!(&mut self.params, |p| p.wheel(face, x, y, turn, coarse, bpm, drawn.faced()))
    }

    fn up(&mut self, face: &mut Face, x: i32, y: i32) -> bool {
        each!(&mut self.params, |p| p.up(face, x, y))
    }

    fn begin(&self, face: &mut Face, first: Option<char>) -> bool {
        each!(&self.params, |p| p.begin(face, first))
    }

    fn key(&mut self, face: &mut Face, key: Key, command: bool, bpm: f64) -> bool {
        each!(&mut self.params, |p| p.key(face, key, command, bpm))
    }

    fn nudge(&mut self, face: &mut Face, direction: i32, coarse: bool, bpm: f64, drawn: &dyn Faced) -> bool {
        let Some(drawn) = drawn.patch().downcast_ref::<Slot>() else {
            return false;
        };
        each!(&mut self.params, |p| p.nudge(face, direction, coarse, bpm, drawn.faced()))
    }

    fn index_at(&self, x: i32, y: i32, view: View) -> Option<usize> {
        each!(&self.params, |p| p.index_at(x, y, view))
    }

    fn setting_of(&self, cell: usize) -> Option<(&'static str, &'static str, f64)> {
        each!(&self.params, |p| p.setting_of(cell))
    }

    fn assign(&mut self, band: &str, param: &str, value: f64) -> Option<usize> {
        each!(&mut self.params, |p| p.assign(band, param, value))
    }

    fn pick_setting(&self, face: &mut Face, cell: usize) {
        each!(&self.params, |p| p.pick_setting(face, cell))
    }

    fn restore(&mut self, cell: usize, drawn: &dyn Faced) -> Option<(&'static str, &'static str)> {
        let drawn = drawn.patch().downcast_ref::<Slot>()?;
        each!(&mut self.params, |p| p.restore(cell, drawn.faced()))
    }

    fn armable(&self, cell: usize) -> Option<(&'static str, &'static str)> {
        each!(&self.params, |p| p.armable(cell))
    }

    fn armable_at(&self, x: i32, y: i32, view: View) -> Option<(&'static str, &'static str)> {
        each!(&self.params, |p| p.armable_at(x, y, view))
    }

    fn stuck_at(&self, face: &Face, x: i32, y: i32) -> bool {
        each!(&self.params, |p| p.stuck_at(face, x, y))
    }

    fn on_panel(&self, face: &Face, x: i32, y: i32) -> bool {
        each!(&self.params, |p| p.on_panel(face, x, y))
    }

    fn panel_refused(&self, face: &Face) -> bool {
        each!(&self.params, |p| p.panel_refused(face))
    }

    fn automatable_of(&self, band: &str, param: &str) -> Option<(usize, &'static str, &'static str)> {
        each!(&self.params, |p| p.automatable_of(band, param))
    }

    fn spelling(&self, band: &str, param: &str, travel: f64) -> Option<String> {
        each!(&self.params, |p| p.spelling(band, param, travel))
    }

    fn automated_rect(&self, band: &str, param: &str, view: View) -> Option<Rect> {
        each!(&self.params, |p| p.automated_rect(band, param, view))
    }

    fn keep(&self, face: &mut Face, kept: face::Kept) {
        each!(&self.params, |p| p.keep(face, kept))
    }
}

fn draw_filtered<P: Filtered>(face: &Face, list: &mut DrawList, rows: i32, cells: &[Cell<P>], patch: &P, open: usize) {
    let shown = face.shown_value(cells, patch).or_else(|| face::opener(cells, open).map(|index| (index, face::spelled(&cells[index], patch))));
    let site = patch.site(open);
    face.draw_pictured(list, rows, cells, patch, |list, inner| {
        if let Some((index, value)) = &shown {
            draw_filter(list, inner, &site, open, &cells[*index], value);
        }
    });
}

impl Slot {
    fn faced(&self) -> &dyn Faced {
        each!(&self.params, |p| p)
    }

    pub fn goes_big(&self) -> bool {
        matches!(self.params, Params::Eq(_) | Params::VolumeLfo(_))
    }

    pub fn pictured(&self) -> bool {
        !matches!(self.params, Params::Parallel(_))
    }

    pub fn views(&self) -> usize {
        match self.params {
            Params::Delay(_) => 3,
            Params::Freak(_) => 3,
            Params::Reverb(_) => 2,
            _ => 1,
        }
    }

    fn band_of(&self, cell: usize) -> Option<usize> {
        match self.params {
            Params::Eq(_) if cell < EQ_BANDS * eq::BAND_CELLS => Some(cell / eq::BAND_CELLS),
            Params::Freak(_) => freak::CELLS.get(cell).and_then(|cell| cell.page).map(|page| page / self.views()),
            Params::Chorus(_) => chorus::CELLS.get(cell).and_then(|cell| cell.page),
            Params::Flanger(_) => flanger::CELLS.get(cell).and_then(|cell| cell.page),
            Params::Phaser(_) => phaser::CELLS.get(cell).and_then(|cell| cell.page),
            Params::PhaserN(_) => phaser_n::CELLS.get(cell).and_then(|cell| cell.page),
            Params::Parallel(_) => parallel::CELLS.get(cell).and_then(|cell| cell.page),
            Params::Suppressor(_) => suppressor::CELLS.get(cell).and_then(|cell| cell.page),
            _ => None,
        }
    }

    fn page_of(&self, picture: &Picture, page: usize) -> usize {
        let views = self.views();
        match &self.params {
            Params::Freak(p) => picture.band.unwrap_or(0).min(p.count() - 1) * views + page % views,
            Params::Chorus(p) => picture.band.unwrap_or(0).min(p.count() - 1),
            Params::Flanger(p) => picture.band.unwrap_or(0).min(p.count() - 1),
            Params::Phaser(p) => picture.band.unwrap_or(0).min(p.count() - 1),
            Params::PhaserN(p) => picture.band.unwrap_or(0).min(p.count() - 1),
            Params::Parallel(p) => picture.band.unwrap_or(0).min(p.count() - 1),
            Params::Suppressor(p) => picture.band.unwrap_or(0).min(p.count() - 1),
            Params::Eq(_) => page,
            _ => 0,
        }
    }

    pub fn press_picture(&mut self, picture: &mut Picture, face: &mut Face, x: i32, y: i32, inner: Rect, shift: bool, clicks: i32) -> bool {
        if let Some(open) = face.view().tray {
            return self.press_filter(picture, face, open, x, y, inner);
        }
        let pressed = picture.down(x, y, inner, self, shift, clicks);
        if pressed {
            self.follow_picture(picture, face);
        }
        pressed
    }

    fn press_filter(&self, picture: &mut Picture, face: &mut Face, open: usize, x: i32, y: i32, inner: Rect) -> bool {
        let Some(filtered) = self.params.filtered() else {
            return false;
        };
        if let Some(unit) = picture.down_filter(x, y, inner, &filtered.site(open))
            && let Some(index) = each!(&self.params, |cells, _p| face::opener(cells, unit))
        {
            face.open(index, unit);
        }
        true
    }

    pub fn right_picture(&mut self, picture: &mut Picture, face: &mut Face, x: i32, y: i32, inner: Rect) -> bool {
        if face.view().tray.is_some() {
            return false;
        }
        let pressed = picture.right(x, y, inner, self);
        if pressed {
            self.follow_picture(picture, face);
        }
        pressed
    }

    pub fn release_picture(&mut self, picture: &mut Picture, face: &mut Face) -> bool {
        let released = picture.up(Some(self));
        if released {
            self.follow_picture(picture, face);
        }
        released
    }

    pub fn follow_picture(&self, picture: &Picture, face: &mut Face) {
        face.turn(self.page_of(picture, face.page()));
    }

    pub fn follow_face(&self, face: &Face, picture: &mut Picture) {
        if let Some(band) = face.picked().and_then(|cell| self.band_of(cell)) {
            picture.band = Some(band);
        }
    }

    pub fn draw_big(&self, list: &mut DrawList, inner: Rect, picture: &Picture, readings: Readings) {
        let Readings { gauge, strips, spectrum, .. } = readings;
        match &self.params {
            Params::Eq(p) => draw_curve(list, inner, p, picture.band, spectrum),
            Params::VolumeLfo(p) => draw_shape(list, inner, p, picture.sketch.node, gauge),
            Params::Parallel(p) => draw_banded(list, inner, p, strips, spectrum, picture.marks(p), |_, _| {}),
            _ => {}
        }
    }

    pub fn draw_plain(&self, face: &Face, list: &mut DrawList, picture: &Picture) {
        let rows = self.readout_rows();
        each!(&self.params, |cells, p| face.draw(list, rows, cells, p, |_, _| {}));
        if let Params::Eq(p) = &self.params {
            eq::draw_held(face, list, rows, p, picture);
        }
    }

    pub fn draw(&self, face: &Face, list: &mut DrawList, picture: &Picture, readings: Readings) {
        let Readings { gauge, deepest, signal, strips, spectrum, cuts } = readings;
        let rows = self.readout_rows();
        match (face.view().tray, &self.params) {
            (Some(open), Params::Delay(p)) => return draw_filtered(face, list, rows, &delay::CELLS, p, open),
            (Some(open), Params::Freak(p)) => return draw_filtered(face, list, rows, &freak::CELLS, p, open),
            (Some(open), Params::Chorus(p)) => return draw_filtered(face, list, rows, &chorus::CELLS, p, open),
            _ => {}
        }
        match &self.params {
            Params::Eq(p) => {
                face.draw(list, rows, &eq::CELLS, p, |list, inner| draw_curve(list, inner, p, picture.band, spectrum));
                eq::draw_held(face, list, rows, p, picture);
            }
            Params::VolumeLfo(p) => face.draw(list, rows, &volume_lfo::CELLS, p, |list, inner| draw_shape(list, inner, p, picture.sketch.node, gauge)),
            Params::Compressor(p) => face.draw(list, rows, &compressor::CELLS, p, |list, inner| draw_reduction(list, inner, gauge)),
            Params::Suppressor(p) => face.draw(list, rows, &suppressor::CELLS, p, |list, inner| draw_suppress(list, inner, p, strips, spectrum, picture.marks(p), &cuts)),
            Params::Freak(p) => face.draw(list, rows, &freak::CELLS, p, |list, inner| draw_banded(list, inner, p, strips, spectrum, picture.marks(p), |_, _| {})),
            Params::Chorus(p) => face.draw(list, rows, &chorus::CELLS, p, |list, inner| draw_banded(list, inner, p, strips, spectrum, picture.marks(p), |_, _| {})),
            Params::Flanger(p) => face.draw(list, rows, &flanger::CELLS, p, |list, inner| draw_banded(list, inner, p, strips, spectrum, picture.marks(p), |_, _| {})),
            Params::Phaser(p) => face.draw(list, rows, &phaser::CELLS, p, |list, inner| draw_banded(list, inner, p, strips, spectrum, picture.marks(p), |_, _| {})),
            Params::PhaserN(p) => face.draw(list, rows, &phaser_n::CELLS, p, |list, inner| draw_banded(list, inner, p, strips, spectrum, picture.marks(p), |_, _| {})),
            Params::Sidechain(p) => {
                let shown = face.shown_value(&sidechain::CELLS, p);
                face.draw_pictured(list, rows, &sidechain::CELLS, p, |list, inner| match &shown {
                    Some((index, value)) => draw_duck_tv(list, inner, signal, gauge, deepest, p.threshold_db as f32, &sidechain::CELLS[*index], value),
                    None => draw_duck(list, inner, signal, gauge, deepest, p.threshold_db as f32, VALUE_SCALE),
                });
            }
            Params::Space(p) => {
                let shown = face.shown_value(&space::CELLS, p);
                face.draw_pictured(list, rows, &space::CELLS, p, |list, inner| draw_space(list, inner, p, gauge, signal, spectrum, &cuts, shown.as_ref().map(|(index, value)| (&space::CELLS[*index], value.as_str()))));
            }
            Params::Gate(p) => {
                let shown = face.shown_value(&gate::CELLS, p);
                face.draw_pictured(list, rows, &gate::CELLS, p, |list, inner| match &shown {
                    Some((index, value)) => draw_duck_tv(list, inner, signal, gauge, gauge, p.threshold_db as f32, &gate::CELLS[*index], value),
                    None => draw_duck(list, inner, signal, gauge, gauge, p.threshold_db as f32, VALUE_SCALE),
                });
            }
            Params::Time(p) => {
                let shown = face.shown_value(&time::CELLS, p);
                let caption = shown.as_ref().map(|(index, value)| (&time::CELLS[*index], value.as_str()));
                face.draw_pictured(list, rows, &time::CELLS, p, |list, inner| draw_ramp(list, inner, caption, p, gauge, signal));
            }
            Params::Repeat(p) => {
                let shown = face.shown_value(&repeat::CELLS, p);
                let caption = shown.as_ref().map(|(index, value)| (&repeat::CELLS[*index], value.as_str()));
                face.draw_pictured(list, rows, &repeat::CELLS, p, |list, inner| draw_roll(list, inner, p, caption, signal, gauge));
            }
            _ => self.draw_plain(face, list, picture),
        }
    }
}
