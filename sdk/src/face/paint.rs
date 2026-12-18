use super::*;
use crate::draw::{DrawList, Rect, Tone};

const GRIP_LINE_W: i32 = 13;
const GRIP_LINES: [i32; 3] = [10, 14, 18];
const ARROW_W: i32 = 5;
const ARROW_RISE: i32 = 6;
const STEP_W: i32 = 4;
const STEP_H: i32 = 2 * STEP_W - 1;
const STEP_INSET: i32 = 2 * FRAME;
const STEP_CLEAR: i32 = 3;
const STEP_LANE: i32 = STEP_INSET + STEP_W + STEP_CLEAR;
const BRACKET: i32 = 5;
const BRACKET_INSET: i32 = 2;
const TITLE_INSET: i32 = 3;
const TITLE_RISE: i32 = 4;
const LABEL_GLYPHS: i32 = 8;
const NO_BAND: (i32, i32) = (0, 0);
const STRIP_CLEAR_ROWS: i32 = 2;

pub fn draw_dot(list: &mut DrawList, x: i32, y: i32) {
    list.fill(Rect::new(x - 1, y - 1, DOT + 2, DOT + 2), Tone::Ground);
    list.fill(Rect::new(x, y, DOT, DOT), Tone::Ink100);
}

pub fn cell_rect<P>(cell: &Cell<P>, rows: i32) -> Rect {
    Rect::new(cell.column * PITCH, (rows + cell.row) * PITCH, cell.span * PITCH + FRAME, cell.height * PITCH + FRAME)
}

pub fn area<P>(cell: &Cell<P>, rows: i32) -> Rect {
    part_rect(cell_rect(cell, rows), place(cell))
}

fn part_rect(rect: Rect, place: Option<Place>) -> Rect {
    match place {
        None => rect,
        Some(Place::Main) => Rect::new(rect.x, rect.y, rect.w, rect.h - CELL + FRAME),
        Some(Place::Strip) => Rect::new(rect.x, rect.y + rect.h - CELL, rect.w, CELL),
    }
}

pub(super) fn slot_of<P>(cell: &Cell<P>) -> (i32, i32, i32, i32, Option<Place>) {
    (cell.row, cell.column, cell.span, cell.height, place(cell))
}

pub(super) fn label_scale(rect: Rect) -> i32 {
    let rows = (rect.h - FRAME) / PITCH;
    let across = interior(rect).w / (LABEL_GLYPHS * font::ADVANCE);
    (rows * LABEL_SCALE).min(across).max(LABEL_SCALE)
}

fn clear_scale(h: i32) -> i32 {
    h / (font::GLYPH_H + 2 * STRIP_CLEAR_ROWS)
}

fn strip_scale(strip: Rect, most: i32) -> i32 {
    clear_scale(interior(strip).h).min(most).max(LABEL_SCALE)
}

pub fn readout_rect(rows: i32) -> Rect {
    Rect::new(0, 0, W, rows * PITCH + FRAME)
}

pub(super) fn grid_rect(rows: i32) -> Rect {
    Rect::new(0, rows * PITCH, W, (ROWS - rows) * PITCH + FRAME)
}

pub fn interior(rect: Rect) -> Rect {
    Rect::new(rect.x + FRAME, rect.y + FRAME, rect.w - 2 * FRAME, rect.h - 2 * FRAME)
}

struct Lines {
    x: i32,
    top: i32,
    value_y: i32,
    hint_y: i32,
    fit: usize,
    room: usize,
}

fn hint_top(inner: Rect) -> i32 {
    inner.y + inner.h - READOUT_PAD - HINT_LINES as i32 * HINT_LINE + LEADING
}

fn headings(rows: i32) -> i32 {
    let inner = interior(readout_rect(rows));
    let stacked = inner.y + READOUT_PAD + 2 * READOUT_LINE;
    if hint_top(inner) - stacked < font::GLYPH_H * VALUE_SCALE { 1 } else { 2 }
}

fn lines(rows: i32) -> Lines {
    let inner = interior(readout_rect(rows));
    let x = inner.x + READOUT_PAD;
    let width = inner.w - 2 * READOUT_PAD;
    let top = inner.y + READOUT_PAD + headings(rows) * READOUT_LINE;
    let hint_y = hint_top(inner);
    let value_y = top + (hint_y - top - font::GLYPH_H * VALUE_SCALE) / 2;
    Lines { x, top, value_y, hint_y, fit: font::glyphs_in(width, LABEL_SCALE), room: font::glyphs_in(width, VALUE_SCALE) }
}

fn readout_lines(list: &mut DrawList, rows: i32, band: &str, param: &str) -> Lines {
    let rect = readout_rect(rows);
    let inner = interior(rect);
    list.fill(inner, Tone::Ground);
    list.frame(rect, FRAME, Tone::Ink100);
    let lines = lines(rows);
    let heading = font::glyphs_in(inner.w - 2 * READOUT_PAD, READOUT_SCALE);
    let band = font::shortened(band, heading);
    list.text(lines.x, inner.y + READOUT_PAD, &band, Tone::Ink50, READOUT_SCALE);
    if headings(rows) == 2 {
        list.text(lines.x, inner.y + READOUT_PAD + READOUT_LINE, &font::shortened(param, heading), Tone::Ink75, READOUT_SCALE);
        return lines;
    }
    let after = if band.is_empty() { lines.x } else { lines.x + font::width(&band, READOUT_SCALE) + (font::ADVANCE + 1) * READOUT_SCALE };
    list.text(after, inner.y + READOUT_PAD, &font::shortened(param, font::glyphs_in(inner.x + inner.w - READOUT_PAD - after, READOUT_SCALE)), Tone::Ink75, READOUT_SCALE);
    lines
}

fn show_hint(list: &mut DrawList, lines: &Lines, hint: &str) {
    for (index, line) in font::fitted(hint, lines.fit, HINT_LINES).iter().enumerate() {
        list.text(lines.x, lines.hint_y + index as i32 * HINT_LINE, line, Tone::Ink75, LABEL_SCALE);
    }
}

pub fn show_sound(list: &mut DrawList, rows: i32, name: &str, description: &str) {
    if name.is_empty() {
        return;
    }
    let lines = lines(rows);
    list.text(lines.x, lines.value_y, &font::shortened(name, lines.room), Tone::Ink75, VALUE_SCALE);
    for (index, line) in font::fitted(description, lines.fit, HINT_LINES).iter().enumerate() {
        list.text(lines.x, lines.hint_y + index as i32 * HINT_LINE, line, Tone::Ink50, LABEL_SCALE);
    }
}

pub fn show_value(list: &mut DrawList, rows: i32, band: &str, param: &str, value: &str) {
    let lines = readout_lines(list, rows, band, param);
    list.text(lines.x, lines.value_y, &font::shortened(value, lines.room), Tone::Ink100, VALUE_SCALE);
}

pub fn show_readout(list: &mut DrawList, rows: i32, band: &str, param: &str, value: &str, hint: &str) {
    show_value(list, rows, band, param, value);
    show_hint(list, &lines(rows), hint);
}

pub fn pictured_rect(rows: i32) -> Rect {
    let lines = lines(rows);
    let inner = interior(readout_rect(rows));
    Rect::new(lines.x, lines.top, inner.w - 2 * READOUT_PAD, inner.y + inner.h - READOUT_PAD - lines.top)
}

pub fn show_pictured(list: &mut DrawList, rows: i32, band: &str, param: &str, picture: impl FnOnce(&mut DrawList, Rect)) {
    readout_lines(list, rows, band, param);
    picture(list, pictured_rect(rows));
}

pub fn show_entry(list: &mut DrawList, rows: i32, band: &str, param: &str, typed: &Typed, unit: &str, hint: &str) {
    let lines = readout_lines(list, rows, band, param);
    list.text(lines.x, lines.value_y, typed, Tone::Ink100, VALUE_SCALE);
    let end = lines.x + typed.chars().count() as i32 * font::ADVANCE * VALUE_SCALE;
    if typed.caret() {
        list.fill(Rect::new(end, lines.value_y, VALUE_SCALE, font::GLYPH_H * VALUE_SCALE), Tone::Ink100);
    }
    list.text(end + VALUE_SCALE, lines.value_y, unit, Tone::Ink50, VALUE_SCALE);
    show_hint(list, &lines, hint);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Popup {
    pub rect: Rect,
    rows: usize,
    scale: i32,
}

fn stacked(rows: usize, bounds: Rect) -> i32 {
    (rows as i32 * PITCH + FRAME).min(bounds.h)
}

fn inside(y: i32, h: i32, bounds: Rect) -> i32 {
    y.clamp(bounds.y, bounds.y + bounds.h - h)
}

fn opening(anchor: Rect, h: i32, bounds: Rect) -> i32 {
    let (drop, rise) = (anchor.y + anchor.h - FRAME, anchor.y + FRAME - h);
    let (past_bottom, past_top) = (drop + h - (bounds.y + bounds.h), bounds.y - rise);
    inside(if past_bottom <= past_top.max(0) { drop } else { rise }, h, bounds)
}

fn row_h(h: i32, rows: usize) -> i32 {
    (h - 2 * FRAME) / rows.max(1) as i32
}

fn needed_w(options: &[&str], icon_w: i32, scale: i32) -> i32 {
    options.iter().map(|option| font::width(option, scale)).max().unwrap_or(0) + icon_w + 2 * OPTION_PAD + 2 * FRAME
}

fn option_scale(options: &[&str], icon_w: i32, row_h: i32, most_w: i32, most: i32) -> i32 {
    (LABEL_SCALE..=most).rev().find(|&scale| font::GLYPH_H * scale <= row_h && needed_w(options, icon_w, scale) <= most_w).unwrap_or(LABEL_SCALE)
}

fn strip_print() -> i32 {
    clear_scale(CELL - 2 * FRAME).max(LABEL_SCALE)
}

pub fn drop_panel(anchor: Rect, options: &[&str], icon_w: i32, bounds: Rect) -> Popup {
    let (rows, h) = (options.len(), stacked(options.len(), bounds));
    let y = opening(anchor, h, bounds);
    let scale = option_scale(options, icon_w, row_h(h, rows), bounds.w, strip_print());
    let w = anchor.w.max(PANEL_MIN_W).max(needed_w(options, icon_w, scale)).min(bounds.w);
    Popup { rect: Rect::new(anchor.x.min(bounds.x + bounds.w - w).max(bounds.x), y, w, h), rows, scale }
}

pub(super) fn square_panel(square: Rect, options: &[&str], icon_w: i32, bounds: Rect) -> Popup {
    let (main, strip) = (part_rect(square, Some(Place::Main)), part_rect(square, Some(Place::Strip)));
    let (rows, h) = (options.len(), stacked(options.len(), bounds));
    let y = inside(strip.y + FRAME - h, h, bounds);
    let scale = option_scale(options, icon_w, row_h(h, rows), square.w, strip_scale(strip, label_scale(main)));
    Popup { rect: Rect::new(square.x, y, square.w, h), rows, scale }
}

pub fn option_rect(popup: Popup, index: usize) -> Rect {
    let inner = interior(popup.rect);
    let edge = |at: usize| inner.y + inner.h * at as i32 / popup.rows.max(1) as i32;
    Rect::new(inner.x, edge(index), inner.w, edge(index + 1) - edge(index))
}

pub fn option_at(popup: Popup, x: i32, y: i32) -> Option<usize> {
    (0..popup.rows).find(|&index| option_rect(popup, index).contains(x, y))
}

pub fn draw_options(list: &mut DrawList, popup: Popup, options: &[&str], current: Option<usize>, hovered: Option<usize>, pressed: Option<usize>, icon: Option<Icon>) {
    list.fill(popup.rect, Tone::Ground);
    let lead = if icon.is_some() { ICON_W + OPTION_PAD } else { 0 };
    for (index, option) in options.iter().enumerate().take(popup.rows) {
        let row = option_rect(popup, index);
        let ink = if current == Some(index) || pressed == Some(index) {
            list.fill(row, Tone::Ink100);
            Tone::Ground
        } else {
            if hovered == Some(index) {
                list.fill(row, Tone::Ink375);
            }
            Tone::Ink100
        };
        if let Some(icon) = icon {
            icon(list, index, row.x + OPTION_PAD, row.y + (row.h - ICON_H) / 2, ink);
        }
        let room = listed(Rect::new(row.x + lead, row.y, row.w - lead, row.h));
        let option = font::shortened(option, font::glyphs_in(room.w, popup.scale));
        list.text(room.x, room.y + (room.h - font::GLYPH_H * popup.scale) / 2, &option, ink, popup.scale);
    }
    list.frame(popup.rect, FRAME, Tone::Ink100);
}

pub const fn entry_glyphs(w: i32) -> usize {
    font::glyphs_in(w - 2 * FRAME - 2 * OPTION_PAD - LABEL_SCALE, LABEL_SCALE)
}

pub fn draw_entry_cell(list: &mut DrawList, rect: Rect, typed: &Typed, hint: &str) {
    let inner = interior(rect);
    list.fill(rect, Tone::Ground);
    list.frame(rect, FRAME, Tone::Ink100);
    let x = inner.x + OPTION_PAD;
    let y = inner.y + (inner.h - font::GLYPH_H * LABEL_SCALE) / 2;
    list.text(x, y, typed, Tone::Ink100, LABEL_SCALE);
    let end = x + typed.chars().count() as i32 * font::ADVANCE * LABEL_SCALE;
    if typed.caret() {
        list.fill(Rect::new(end, y, LABEL_SCALE, font::GLYPH_H * LABEL_SCALE), Tone::Ink100);
    }
    if typed.is_empty() {
        list.text(end + 2 * LABEL_SCALE, y, hint, Tone::Ink50, LABEL_SCALE);
    }
}

fn fill_rise(travel: f64, height: i32) -> Option<(i32, i32, i32)> {
    if travel < EPSILON {
        return None;
    }
    let h = ((travel * f64::from(height)).round() as i32).clamp(1, height);
    Some((height - h, height - 1, height - h))
}

fn fill_centre(travel: f64, height: i32) -> Option<(i32, i32, i32)> {
    let centre = height / 2;
    let offset = travel - 0.5;
    if offset.abs() < EPSILON {
        return None;
    }
    let h = ((offset.abs() * f64::from(2 * centre)).round() as i32).clamp(1, centre);
    Some(if offset > 0.0 { (centre - h, centre, centre - h) } else { (centre, centre + h, centre + h) })
}

pub(super) fn fill_rows(centre: bool, travel: f64, height: i32) -> Option<(i32, i32, i32)> {
    if centre { fill_centre(travel, height) } else { fill_rise(travel, height) }
}

fn draw_wedge(list: &mut DrawList, x: i32, y: i32, w: i32, band: (i32, i32), ink: Tone, scale: i32) {
    for row in 0..=w / 2 {
        for line in 0..scale {
            let top = y + row * scale + line;
            let tone = if top >= band.0 && top < band.1 { Tone::Ground } else { ink };
            list.fill(Rect::new(x + row * scale, top, (w - 2 * row) * scale, 1), tone);
        }
    }
}

pub(super) fn draw_arrow(list: &mut DrawList, inner: Rect, fill: Option<(i32, i32, i32)>, ink: Tone, scale: i32) {
    let band = fill.map_or(NO_BAND, |(lo, hi, _)| (inner.y + lo, inner.y + hi + 1));
    draw_wedge(list, inner.x + (inner.w - ARROW_W * scale) / 2, inner.y + inner.h - ARROW_RISE * scale, ARROW_W, band, ink, scale);
}

fn draw_step(list: &mut DrawList, x: i32, y: i32, direction: i32, ink: Tone) {
    for row in 0..STEP_H {
        let w = STEP_W - (row - STEP_H / 2).abs();
        let left = if direction < 0 { x + STEP_W - w } else { x };
        list.fill(Rect::new(left, y + row, w, 1), ink);
    }
}

fn draw_steps(list: &mut DrawList, inner: Rect, y: i32, moves: Moves, ink: Tone) {
    if moves.back {
        draw_step(list, inner.x + STEP_INSET, y, -1, ink);
    }
    if moves.forth {
        draw_step(list, inner.x + inner.w - STEP_INSET - STEP_W, y, 1, ink);
    }
}

fn between_steps(inner: Rect) -> Rect {
    Rect::new(inner.x + STEP_LANE, inner.y, inner.w - 2 * STEP_LANE, inner.h)
}

pub(super) fn draw_brackets(list: &mut DrawList, inner: Rect, ink: Tone, scale: i32) {
    let (inset, reach) = (BRACKET_INSET * scale, BRACKET * scale);
    let (left, top) = (inner.x + inset, inner.y + inset);
    let (right, bottom) = (inner.x + inner.w - inset, inner.y + inner.h - inset);
    for x in [left, right - reach] {
        list.fill(Rect::new(x, top, reach, scale), ink);
        list.fill(Rect::new(x, bottom - scale, reach, scale), ink);
    }
    for y in [top, bottom - reach] {
        list.fill(Rect::new(left, y, scale, reach), ink);
        list.fill(Rect::new(right - scale, y, scale, reach), ink);
    }
}

fn pan_centre(width: i32) -> (i32, i32) {
    ((width - 1) / 2, width / 2)
}

fn fill_pan(travel: f64, width: i32) -> Option<(i32, i32, i32)> {
    let offset = travel - 0.5;
    if offset.abs() < EPSILON {
        return None;
    }
    let (near, far) = pan_centre(width);
    let w = ((offset.abs() * f64::from(2 * near)).round() as i32).clamp(1, near.max(1));
    Some(if offset > 0.0 { (near, far + w, far + w) } else { (near - w, far, near - w) })
}

pub(super) fn draw_pan_cell(list: &mut DrawList, rect: Rect, travel: f64, label: &str, hovered: bool, scale: i32) {
    let inner = interior(rect);
    let label = &fit_scaled(label, inner.w, scale);
    list.frame(rect, FRAME, Tone::Ink100);
    if hovered {
        list.fill(inner, Tone::Ink375);
    }
    let (near, far) = pan_centre(inner.w);
    list.fill(Rect::new(inner.x + near, inner.y, far - near + 1, inner.h), Tone::Ink25);
    let x = inner.x + (inner.w - font::width(label, scale)) / 2;
    let y = inner.y + (inner.h - font::GLYPH_H * scale) / 2;
    match fill_pan(travel, inner.w) {
        Some((lo, hi, cap)) => {
            list.fill(Rect::new(inner.x + lo, inner.y, hi - lo + 1, inner.h), Tone::Ink75);
            list.fill(Rect::new(inner.x + cap, inner.y, 1, inner.h), Tone::Ink100);
            list.text_between(x, y, label, inner.x + lo, inner.x + hi + 1, Tone::Ground, Tone::Ink100, scale);
        }
        None => list.text(x, y, label, Tone::Ink100, scale),
    }
}

pub fn fit(label: &str, width: i32) -> String {
    fit_scaled(label, width, LABEL_SCALE)
}

fn fit_scaled(label: &str, width: i32, scale: i32) -> String {
    if font::width(label, scale) <= width {
        return String::from(label);
    }
    font::shortened(label.split(' ').next().unwrap_or(label), font::glyphs_in(width, scale))
}

pub fn draw_value_cell(list: &mut DrawList, rect: Rect, centre: bool, travel: f64, label: &str, hovered: bool) {
    scaled_value_cell(list, rect, centre, travel, label, hovered, LABEL_SCALE);
}

pub fn draw_value_row(list: &mut DrawList, rect: Rect, travel: f64, label: &str, hovered: bool) {
    value_cell(list, rect, false, travel, label, hovered, LABEL_SCALE, Align::Left);
}

pub(super) fn scaled_value_cell(list: &mut DrawList, rect: Rect, centre: bool, travel: f64, label: &str, hovered: bool, scale: i32) {
    value_cell(list, rect, centre, travel, label, hovered, scale, Align::Centre);
}

#[derive(Clone, Copy)]
enum Align {
    Centre,
    Left,
}

fn placed(inner: Rect, label: &str, scale: i32, align: Align) -> (String, i32) {
    match align {
        Align::Centre => {
            let label = fit_scaled(label, inner.w, scale);
            let x = inner.x + (inner.w - font::width(&label, scale)) / 2;
            (label, x)
        }
        Align::Left => {
            let room = listed(inner);
            (fit_scaled(label, room.w, scale), room.x)
        }
    }
}

fn listed(inner: Rect) -> Rect {
    Rect::new(inner.x + OPTION_PAD, inner.y, inner.w - 2 * OPTION_PAD, inner.h)
}

fn value_cell(list: &mut DrawList, rect: Rect, centre: bool, travel: f64, label: &str, hovered: bool, scale: i32, align: Align) {
    let inner = interior(rect);
    let (label, x) = placed(inner, label, scale, align);
    list.frame(rect, FRAME, Tone::Ink100);
    if hovered {
        list.fill(inner, Tone::Ink375);
    }
    if centre {
        list.fill(Rect::new(inner.x, inner.y + inner.h / 2, inner.w, 1), Tone::Ink25);
    }
    let fill = fill_rows(centre, travel, inner.h);
    let y = inner.y + (inner.h - font::GLYPH_H * scale) / 2;
    match fill {
        Some((lo, hi, cap)) => {
            list.fill(Rect::new(inner.x, inner.y + lo, inner.w, hi - lo + 1), Tone::Ink75);
            list.fill(Rect::new(inner.x, inner.y + cap, inner.w, 1), Tone::Ink100);
            list.text_band(x, y, &label, inner.y + lo, inner.y + hi + 1, Tone::Ground, Tone::Ink100, scale);
        }
        None => list.text(x, y, &label, Tone::Ink100, scale),
    }
}

fn draw_chevron(list: &mut DrawList, x: i32, y: i32, direction: i32, band: (i32, i32), ink: Tone, scale: i32) {
    for row in 0..CHEVRON_H {
        let reach = (row - CHEVRON_H / 2).abs();
        let column = if direction < 0 { reach } else { CHEVRON_W - 1 - reach };
        let top = y + row * scale;
        let tone = if top >= band.0 && top < band.1 { Tone::Ground } else { ink };
        list.fill(Rect::new(x + column * scale, top, scale, scale), tone);
    }
}

fn zone_rect(inner: Rect, zone: i32) -> Rect {
    let third = inner.w / 3;
    let (x, w) = match zone {
        -1 => (inner.x, third),
        1 => (inner.x + inner.w - third, third),
        _ => (inner.x + third, inner.w - 2 * third),
    };
    Rect::new(x, inner.y, w, inner.h)
}

fn draw_chevrons(list: &mut DrawList, inner: Rect, y: i32, moves: Moves, band: (i32, i32), scale: i32) {
    let inset = CHEVRON_INSET * scale;
    if moves.back {
        draw_chevron(list, inner.x + inset, y, -1, band, Tone::Ink100, scale);
    }
    if moves.forth {
        draw_chevron(list, inner.x + inner.w - inset - CHEVRON_W * scale, y, 1, band, Tone::Ink100, scale);
    }
}

pub(super) fn draw_pick_cell(list: &mut DrawList, rect: Rect, heading: Option<&str>, label: &str, zone: Option<i32>, moves: Moves, scale: i32) {
    let inner = interior(rect);
    list.frame(rect, FRAME, Tone::Ink100);
    if let Some(zone) = zone {
        list.fill(zone_rect(inner, zone), Tone::Ink375);
    }
    draw_words(list, inner, heading, label, Tone::Ink100, scale);
    draw_chevrons(list, inner, inner.y + CHEVRON_INSET * scale, moves, NO_BAND, scale);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Moves {
    pub back: bool,
    pub forth: bool,
}

impl Moves {
    pub(super) fn acts(self, zone: i32) -> bool {
        match zone.signum() {
            -1 => self.back,
            1 => self.forth,
            _ => true,
        }
    }
}

pub(super) struct Side {
    pub text: String,
    pub heading: Option<String>,
    pub dim: bool,
    pub level: Option<(i32, i32, i32)>,
    pub menu: bool,
    pub steps_at_ends: bool,
    pub steps: Option<Moves>,
    pub lit: bool,
}

pub(super) struct Room {
    pub side: Option<Side>,
    pub hovered: Option<i32>,
    pub picked: bool,
}

pub(super) fn draw_pair_cell(list: &mut DrawList, rect: Rect, main: Room, strip: Room) {
    let (upper, lower) = (part_rect(rect, Some(Place::Main)), part_rect(rect, Some(Place::Strip)));
    let scale = label_scale(upper);
    draw_room(list, upper, main, Place::Main, scale);
    draw_room(list, lower, strip, Place::Strip, strip_scale(lower, scale));
}

fn draw_room(list: &mut DrawList, rect: Rect, room: Room, place: Place, scale: i32) {
    let inner = interior(rect);
    list.frame(rect, FRAME, Tone::Ink100);
    let stepped = room.side.as_ref().is_some_and(|side| zoned(side, place));
    if let Some(zone) = room.hovered {
        list.fill(if stepped { zone_rect(inner, zone) } else { inner }, Tone::Ink375);
    }
    let lit = room.side.as_ref().is_some_and(|side| side.lit);
    if let Some(side) = room.side {
        draw_side(list, inner, side, place, scale);
    }
    if room.picked {
        list.frame(inner, FRAME, if lit { Tone::Ground } else { Tone::Ink100 });
    }
}

fn marker_fits(inner: Rect, scale: i32) -> bool {
    let text_h = font::GLYPH_H * scale;
    (inner.h - text_h) / 2 + text_h < inner.h - ARROW_RISE * scale
}

fn steps_beside(side: &Side, place: Place) -> bool {
    place == Place::Strip && side.steps_at_ends
}

fn zoned(side: &Side, place: Place) -> bool {
    side.steps_at_ends && (place == Place::Strip || side.heading.is_some())
}

fn draw_side(list: &mut DrawList, inner: Rect, side: Side, place: Place, scale: i32) {
    if side.lit {
        list.fill(inner, Tone::Ink100);
    }
    let ink = match (side.lit, side.dim) {
        (true, _) => Tone::Ground,
        (false, true) => Tone::Ink50,
        (false, false) => Tone::Ink100,
    };
    let (body, rim) = if side.dim { (Tone::Ink50, Tone::Ink75) } else { (Tone::Ink75, Tone::Ink100) };
    let band = match side.level {
        Some((lo, hi, cap)) => {
            list.fill(Rect::new(inner.x, inner.y + lo, inner.w, hi - lo + 1), body);
            list.fill(Rect::new(inner.x, inner.y + cap, inner.w, 1), rim);
            (inner.y + lo, inner.y + hi + 1)
        }
        None => NO_BAND,
    };
    if let Some(heading) = &side.heading {
        return draw_headed(list, inner, heading, &side, band, ink, scale);
    }
    let room = if steps_beside(&side, place) { between_steps(inner) } else { inner };
    let text = fit_scaled(&side.text, room.w, scale);
    let x = inner.x + (inner.w - font::width(&text, scale)) / 2;
    let y = inner.y + (inner.h - font::GLYPH_H * scale) / 2;
    list.text_band(x, y, &text, band.0, band.1, Tone::Ground, ink, scale);
    if place == Place::Main && side.menu && marker_fits(inner, scale) {
        draw_arrow(list, inner, side.level, ink, scale);
    }
    match (side.steps, place) {
        (Some(moves), Place::Strip) => draw_steps(list, inner, y + (font::GLYPH_H * scale - STEP_H) / 2, moves, ink),
        (Some(moves), Place::Main) => draw_chevrons(list, inner, inner.y + (inner.h - CHEVRON_H * scale) / 2, moves, band, scale),
        (None, _) => {}
    }
}

fn draw_headed(list: &mut DrawList, inner: Rect, heading: &str, side: &Side, band: (i32, i32), ink: Tone, scale: i32) {
    let half = inner.h / 2;
    let lower = Rect::new(inner.x, inner.y + half, inner.w, inner.h - half);
    for (rect, text) in [(Rect::new(inner.x, inner.y, inner.w, half), heading), (lower, side.text.as_str())] {
        let text = fit_scaled(text, rect.w, scale);
        let x = rect.x + (rect.w - font::width(&text, scale)) / 2;
        let y = rect.y + (rect.h - font::GLYPH_H * scale) / 2;
        list.text_band(x, y, &text, band.0, band.1, Tone::Ground, ink, scale);
    }
    if side.menu && marker_fits(lower, scale) {
        draw_arrow(list, inner, side.level, ink, scale);
    }
    if let Some(moves) = side.steps {
        draw_chevrons(list, inner, inner.y + (inner.h - CHEVRON_H * scale) / 2, moves, band, scale);
    }
}

pub fn lit(list: &mut DrawList, rect: Rect, on: bool, hovered: bool) -> (Rect, Tone) {
    let inner = interior(rect);
    list.frame(rect, FRAME, Tone::Ink100);
    let (wash, ink) = match (on, hovered) {
        (true, _) => (Some(Tone::Ink100), Tone::Ground),
        (false, true) => (Some(Tone::Ink375), Tone::Ink100),
        (false, false) => (None, Tone::Ink100),
    };
    if let Some(tone) = wash {
        list.fill(inner, tone);
    }
    (inner, ink)
}

pub fn draw_grip(list: &mut DrawList, inner: Rect, ink: Tone) {
    for line in GRIP_LINES {
        list.fill(Rect::new(inner.x + (inner.w - GRIP_LINE_W) / 2, inner.y + line, GRIP_LINE_W, 1), ink);
    }
}

pub(super) fn draw_title(list: &mut DrawList, rect: Rect, label: &str, scale: i32) {
    list.text(rect.x + FRAME + TITLE_INSET * scale, rect.y + rect.h - FRAME - (TITLE_RISE + font::GLYPH_H) * scale, label, Tone::Ink50, scale);
}

pub fn draw_word_cell(list: &mut DrawList, rect: Rect, label: &str, on: bool, hovered: bool) {
    scaled_word_cell(list, rect, None, label, on, hovered, LABEL_SCALE);
}

pub fn draw_word_row(list: &mut DrawList, rect: Rect, label: &str, on: bool, hovered: bool) {
    let (inner, ink) = lit(list, rect, on, hovered);
    let (label, x) = placed(inner, label, LABEL_SCALE, Align::Left);
    list.text(x, inner.y + (inner.h - font::GLYPH_H * LABEL_SCALE) / 2, &label, ink, LABEL_SCALE);
}

pub(super) fn scaled_word_cell(list: &mut DrawList, rect: Rect, heading: Option<&str>, label: &str, on: bool, hovered: bool, scale: i32) {
    let (inner, ink) = lit(list, rect, on, hovered);
    draw_words(list, inner, heading, label, ink, scale);
}

fn draw_words(list: &mut DrawList, inner: Rect, heading: Option<&str>, label: &str, ink: Tone, scale: i32) {
    let Some(heading) = heading else {
        list.text_centered(inner, &fit_scaled(label, inner.w, scale), ink, scale);
        return;
    };
    let half = inner.h / 2;
    list.text_centered(Rect::new(inner.x, inner.y, inner.w, half), &fit_scaled(heading, inner.w, scale), ink, scale);
    list.text_centered(Rect::new(inner.x, inner.y + half, inner.w, inner.h - half), &fit_scaled(label, inner.w, scale), ink, scale);
}

