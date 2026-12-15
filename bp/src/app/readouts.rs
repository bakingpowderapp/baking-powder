use super::*;
use super::files::{COPY_ID, DELAY};
use super::pool::{Landing, Peek, Score};
use super::presets::stocked;
use super::files::spanned;
use super::purge::purged;

const NOT_PRESET: &str = "Not a preset this app can read";
const NOT_FILE: &str = "Not a preset or project";
const SCORE_ROWS: i32 = 7;
const SCORE_ROW_H: f32 = 6.0;
const NOTE_GAP: i32 = 1;
const PLAYHEAD_HALO: i32 = 1;
const SKIP_LINE_W: i32 = 1;
const SKIP_H: i32 = 9;
const SKIP_TIP_W: i32 = (SKIP_H + 1) / 2;
const SKIP_BAR_W: i32 = 2;
const SKIP_GAP: i32 = 1;
const SKIP_PAD: i32 = 2;

fn draw_overview(list: &mut DrawList, area: Rect, wave: &Wave, progress: Option<f64>, skip: Option<i32>) {
    let half = area.h / 2;
    let middle = area.y + half;
    list.fill(Rect::new(area.x, middle, area.w, 1), Tone::Ink25);
    let per_column = wave.frames() as f64 / f64::from(area.w.max(1));
    for column in 0..area.w {
        let from = f64::from(column) * per_column;
        let h = grid::wave_height(wave.peak(from, from + per_column), 1.0, half);
        if h > 0 {
            list.fill(Rect::new(area.x + column, middle - h, 1, 2 * h), Tone::Ink100);
        }
    }
    let seconds = format!("{:.2} s", wave.seconds());
    list.text(area.x + area.w - font::width(&seconds, face::LABEL_SCALE), area.y, &seconds, Tone::Ink50, face::LABEL_SCALE);
    if let Some(progress) = progress {
        draw_playhead(list, area, area.x + (progress * f64::from(area.w)) as i32);
    }
    if let Some(column) = skip {
        draw_skip(list, area, area.x + column);
    }
}

fn draw_skip(list: &mut DrawList, area: Rect, x: i32) {
    let x = x.clamp(area.x, area.x + area.w - SKIP_LINE_W);
    list.fill(Rect::new(x - PLAYHEAD_HALO, area.y, SKIP_LINE_W + 2 * PLAYHEAD_HALO, area.h), Tone::Ground);
    list.fill(Rect::new(x, area.y, SKIP_LINE_W, area.h), Tone::Ink50);
    let (w, h) = (SKIP_TIP_W + SKIP_GAP + SKIP_BAR_W + 2 * SKIP_PAD, SKIP_H + 2 * SKIP_PAD);
    let right = x + SKIP_LINE_W + PLAYHEAD_HALO;
    let left = if right + w <= area.x + area.w { right } else { x - PLAYHEAD_HALO - w };
    let top = area.y + area.h - h;
    list.fill(Rect::new(left, top, w, h), Tone::Ground);
    for row in 0..SKIP_H {
        list.fill(Rect::new(left + SKIP_PAD, top + SKIP_PAD + row, row.min(SKIP_H - 1 - row) + 1, 1), Tone::Ink100);
    }
    list.fill(Rect::new(left + SKIP_PAD + SKIP_TIP_W + SKIP_GAP, top + SKIP_PAD, SKIP_BAR_W, SKIP_H), Tone::Ink100);
}

fn draw_score(list: &mut DrawList, area: Rect, score: &Score, beat: Option<f64>) {
    let length = score.beats();
    let x_of = |beat: f64| area.x + ((beat / length * f64::from(area.w)).round() as i32).clamp(0, area.w);
    let (lo, hi) = score.pitch_range();
    let span = i32::from(hi) - i32::from(lo) + 1;
    let rows = span.max(SCORE_ROWS);
    let row_h = (area.h as f32 / rows as f32).min(SCORE_ROW_H);
    let top = area.y + ((area.h as f32 - row_h * rows as f32) / 2.0).round() as i32;
    let bottom_pitch = i32::from(lo) - (rows - span) / 2;
    let h = ((row_h - NOTE_GAP as f32).round() as i32).max(1);
    for note in &score.notes {
        let row = rows - 1 - (i32::from(note.pitch) - bottom_pitch);
        let y = top + (row as f32 * row_h).round() as i32;
        let (x0, x1) = (x_of(note.start), x_of(note.end));
        list.fill(Rect::new(x0, y, (x1 - x0 - NOTE_GAP).max(1), h), Tone::Ink100);
    }
    if let Some(beat) = beat {
        draw_playhead(list, area, x_of(beat));
    }
}

fn draw_playhead(list: &mut DrawList, area: Rect, x: i32) {
    let x = x.clamp(area.x, area.x + area.w - grid::PLAYHEAD_W);
    list.fill(Rect::new(x - PLAYHEAD_HALO, area.y, grid::PLAYHEAD_W + 2 * PLAYHEAD_HALO, area.h), Tone::Ground);
    list.fill(Rect::new(x, area.y, grid::PLAYHEAD_W, area.h), Tone::Ink100);
}

impl App {
    pub(super) fn draw_square_readout(&mut self) {
        let dragged = self.browser_shown().then(|| self.browser.lifted()).flatten().map(|(lifted, at)| {
            let rect = self.browser_rect();
            let (x, y) = (rect.x + at.0, rect.y + at.1);
            match lifted {
                Lifted::Preset { name, preset } => {
                    let mut shown = String::from(name);
                    let outcome = match (self.site_at(x, y), preset) {
                        (None, _) => (String::new(), ""),
                        (Some(_), None) => (String::from(UNREADABLE), NOT_PRESET),
                        (Some(site), Some(preset)) => match self.plan(site, preset, false) {
                            Err(denial) => {
                                shown = turned_away(name, denial);
                                (String::from(denial.reason()), "")
                            }
                            Ok(plan) => (String::from(planned(plan)), ""),
                        },
                    };
                    ("PRESET", shown, outcome)
                }
                Lifted::Project { name } => ("PROJECT", String::from(name), (String::new(), "")),
                Lifted::Wave { name } => (AUDIO, String::from(name), (String::from(landing_word(self.landing_at(x, y, browser::Kind::Wave))), "")),
                Lifted::Midi { name } => (MIDI, String::from(name), (String::from(landing_word(self.landing_at(x, y, browser::Kind::Midi))), "")),
            }
        });
        let rows = self.readout_rows();
        if let Some((band, name, (value, error))) = dragged {
            face::show_readout(&mut self.list, rows, band, &name, &value, error);
            return;
        }
        let lit = |on: bool| String::from(if on { "ON" } else { "OFF" });
        let held = self.audition_held();
        let glimpsed = self.glimpsed(held);
        let shown: Option<(&str, String, String, &str)> = match self.hover {
            Hover::Button(Button::Save) => Some(("PRESET", String::from("SAVE"), String::new(), "")),
            Hover::Load => Some(("PRESET", String::from("LOAD"), String::new(), "")),
            Hover::Button(Button::Stock) => self.stock_kind().map(|kind| ("PRESET", String::from("FACTORY"), counted(stocked(kind).count() as i32, "PRESET"), "")),
            Hover::StockOption(index) => self.stock.and_then(|panel| stocked(panel.kind).nth(index)).map(|entry| ("PRESET", entry.name.clone(), entry.kind.label().to_uppercase(), entry.description.as_str())),
            Hover::Button(Button::Show(Aside::Spectrum)) => Some(("SPECTRUM", String::from("SHOW"), lit(self.view.aside == Aside::Spectrum), "")),
            Hover::Button(Button::Show(Aside::Browser)) => Some(("BROWSER", String::from("SHOW"), lit(self.view.aside == Aside::Browser), "")),
            Hover::Button(Button::Show(Aside::Wave)) => Some((AUDIO, String::from("SHOW"), lit(self.view.aside == Aside::Wave), "")),
            Hover::Button(Button::Show(Aside::Pattern)) => Some(("PATTERN", String::from("SHOW"), lit(self.view.aside == Aside::Pattern), "")),
            Hover::Button(Button::Show(Aside::Picture)) => Some(("PICTURE", String::from("BIG"), lit(self.view.aside == Aside::Picture), "")),
            Hover::Button(Button::Show(Aside::Parallel)) => Some(("PARALLEL", String::from("SHOW"), lit(self.view.aside == Aside::Parallel), "")),
            Hover::Clear(lane) => self.automations().get(lane).map(|(_, armed)| {
                let (band, param) = armed.aim.words();
                ("AUTOMATION", String::from("CLEAR"), format!("{band} {param}"), "")
            }),
            Hover::Roll => self.edited_clip().and_then(|(track, index)| self.roll.under(&self.project.tracks[track].clips[index])).map(|under| match under {
                roll::Under::Keys(keys) => ("ROLL", String::from("KEYS"), keys, ""),
                roll::Under::Zoom(bars) => ("ROLL", String::from("ZOOM"), bars, ""),
                roll::Under::Big(on) => ("ROLL", String::from("BIG"), lit(on), ""),
                roll::Under::Save => ("ROLL", String::from("SAVE"), String::new(), ""),
                roll::Under::Preview(on) => ("ROLL", String::from("PREVIEW"), lit(on), ""),
                roll::Under::Guide(on) => ("ROLL", String::from("GUIDE"), lit(on), ""),
                roll::Under::InKey(on) => ("ROLL", String::from("IN KEY"), lit(on), ""),
                roll::Under::Fold(on) => ("ROLL", String::from("FOLD"), lit(on), ""),
                roll::Under::Loop => ("ROLL", String::from("LOOP"), String::new(), ""),
                roll::Under::Fit => ("ROLL", String::from("FIT"), String::new(), ""),
                roll::Under::Chords => ("ROLL", String::from("CHORDS"), String::new(), ""),
                roll::Under::Double => ("ROLL", String::from("×2"), String::new(), ""),
                roll::Under::Halve => ("ROLL", String::from("/2"), String::new(), ""),
                roll::Under::Reverse => ("ROLL", String::from("REV"), String::new(), ""),
                roll::Under::Up => ("ROLL", String::from("+OCT"), String::new(), ""),
                roll::Under::Down => ("ROLL", String::from("−OCT"), String::new(), ""),
                roll::Under::Tie(picked, join) => ("TIE", counted(picked as i32, "NOTE"), join.map_or_else(String::new, |join| String::from(join.spell())), ""),
                roll::Under::Dial(dial, picked, value) => (dial.label(), counted(picked as i32, "NOTE"), value.map_or_else(String::new, |value| face::spell(dial.format(), value)), ""),
                roll::Under::Note(note) => ("NOTE", roll::name(note.pitch), articulated(&note), ""),
            }),
            Hover::Lanes => self
                .shown_arp()
                .and_then(|arp| self.lanes.under(arp))
                .map(|under| match under {
                    lanes::Under::Length(length) => ("STEPS", counted(length as i32, "STEP"), String::new(), ""),
                    lanes::Under::Count(count) => ("STEPS", counted(count as i32, "STEP"), String::new(), ""),
                    lanes::Under::Rests(rests) => ("REST", counted(rests as i32, "REST"), String::new(), ""),
                    lanes::Under::Rest(index, rested) => ("REST", format!("STEP {}", index + 1), lit(rested), ""),
                    lanes::Under::Ties(ties) => ("TIE", counted(ties as i32, "TIE"), String::new(), ""),
                    lanes::Under::Tie(index, join) => ("TIE", format!("STEP {}", index + 1), String::from(join.spell()), ""),
                    lanes::Under::Lane(lane) => (arp::Lane::LABELS[lane.index()], String::new(), String::new(), ""),
                    lanes::Under::Velocity(fixed) => ("VEL", String::from(if fixed { "FIXED" } else { "FOLLOWS KEY" }), String::new(), ""),
                    lanes::Under::Step(lane, index, value) => (arp::Lane::LABELS[lane.index()], format!("STEP {}", index + 1), lane.spell(value), ""),
                }),
            Hover::Browser => self.browser.under().and_then(|under| Some(match under {
                Under::Add => ("BROWSER", String::from("ADD FOLDER"), String::new(), ""),
                Under::Search { text, found, scope } => {
                    let value = match found {
                        Some(found) => counted(found as i32, "FILE"),
                        None if text.is_empty() => String::new(),
                        None => String::from("SCANNING"),
                    };
                    let name = match scope {
                        _ if !text.is_empty() => String::from(text),
                        Some(scope) => format!("SEARCH {scope}"),
                        None => String::from("SEARCH"),
                    };
                    ("BROWSER", name, value, "")
                }
                Under::Clear => ("BROWSER", String::from("SEARCH"), String::from("CLEAR"), ""),
                Under::Refresh => ("BROWSER", String::from("FOLDERS"), String::from("REFRESH"), ""),
                Under::Big => ("BROWSER", String::from("BIG"), lit(self.view.browser_big), ""),
                Under::Locate => return self.pool.auditioned().map(|path| ("BROWSER", stem_of(path), String::from("FIND"), "")),
                Under::Collapse => ("BROWSER", String::from("FOLDERS"), String::from("CLOSE ALL"), ""),
                Under::Hearts(on) => ("BROWSER", String::from("HEARTED"), lit(on), ""),
                Under::Heart { name, on } => ("HEART", String::from(name), lit(on), ""),
                Under::Remove { name } => ("FOLDER", String::from(name), String::from("REMOVE"), ""),
                Under::Reveal { name } => ("BROWSER", String::from(name), String::from("OPEN"), ""),
                Under::Copy { name, done } => ("BROWSER", String::from(name), String::from(if done { "COPIED" } else { "COPY" }), ""),
                Under::Grip { name } => ("FOLDER", String::from(name), String::from("MOVE"), ""),
                Under::Folder { name, open } => ("FOLDER", String::from(name), lit(open), ""),
                Under::Preset { name, preset, author, about } => ("PRESET", byline(name, author), preset.name().to_uppercase(), about),
                Under::Project { name, tracks, length } => ("PROJECT", format!("{name} \u{b7} {}", counted(bars(length), "BAR")), counted(tracks as i32, "TRACK"), ""),
                Under::Unreadable { name } => ("FILE", String::from(name), String::from(UNREADABLE), NOT_FILE),
                Under::Wave { name, path } if self.pool.auditioning(path) => (AUDIO, String::from(name), String::from("PLAYING"), ""),
                Under::Wave { name, .. } => (AUDIO, String::from(name), String::from("WAV"), ""),
                Under::Midi { name, path, .. } if self.pool.auditioning(path) => (MIDI, String::from(name), String::from("PLAYING"), ""),
                Under::Midi { name, extension, .. } => (MIDI, String::from(name), extension.trim_start_matches('.').to_ascii_uppercase(), ""),
            })),
            Hover::Button(Button::Send(slot)) => {
                let send = self.send_ordinal(slot);
                match self.landing_row() {
                    Some(row) => {
                        let label = self.project.rack(self.host())[row].label();
                        let short = self.send_short(send, row);
                        let state = if short == 0 { "JOINS" } else { "FULL" };
                        Some(("SEND", lacking(&format!("{} \u{b7} {label}", SEND_NAMES[send]), short, ROW), String::from(state), ""))
                    }
                    None => {
                        let state = if self.soloed == Some(send) {
                            "SOLO SEND"
                        } else if self.monitored == Some(Host::Send(send)) {
                            "ON"
                        } else {
                            "OFF"
                        };
                        Some(("SEND", String::from(SEND_NAMES[send]), String::from(state), ""))
                    }
                }
            }
            Hover::Trim => Some(("MASTER", String::from("MIX"), String::new(), "")),
            Hover::Button(Button::Swell) => self.swell_target().map(|(track, index)| ("SWELL", spanned(self.project.tracks[track].clips[index].length).to_uppercase(), String::new(), "")),
            Hover::Button(Button::Purge) => Some(purged(&self.project).len()).filter(|&doomed| doomed > 0).map(|doomed| ("PURGE", counted(doomed as i32, TRACK), String::new(), "")),
            Hover::Item(index) => self.menu.and_then(|menu| match (self.delay_bar(menu, index), self.copy_id_item(menu, index)) {
                (Some(track), _) => Some((TRACK, String::from(DELAY), milliseconds(self.project.tracks[track].delay_ms), "")),
                (None, Some(track)) => Some((TRACK, String::from(COPY_ID), self.project.tracks[track].address(), "")),
                (None, None) => None,
            }),
            Hover::Rack | Hover::Chain(_) => self.handled_row().and_then(|row| self.project.rack(self.host()).get(row)).map(|entry| (entry.label(), String::from("TIMES"), format!("{}\u{d7}", entry.times()), "")),
            _ => None,
        };
        let rows = self.readout_rows();
        let audio = self.audio.as_ref();
        match glimpsed {
            Some((name, Peek::Wave(wave), playing)) => {
                let progress = playing.then(|| audio.and_then(Audio::preview_progress)).flatten();
                let skip = match self.hover {
                    Hover::Audition(column) if held => column,
                    _ => None,
                };
                face::show_pictured(&mut self.list, rows, AUDIO, &name, |list, area| draw_overview(list, area, &wave, progress, skip));
            }
            Some((name, Peek::Score(score), playing)) => {
                let beat = playing.then(|| audio.and_then(Audio::rehearsal_beat)).flatten();
                face::show_pictured(&mut self.list, rows, MIDI, &name, |list, area| draw_score(list, area, &score, beat));
            }
            None => {
                if let Some((band, param, value, about)) = shown {
                    face::show_readout(&mut self.list, rows, band, &param, &value, about);
                }
            }
        }
    }

    pub(super) fn readout_free(&self) -> bool {
        !(self.face.typing() || self.face.panel_open() || self.rack.panel_open() || self.parallel.panel_open() || self.lfo_face.panel_open())
    }

    pub(super) fn audition_hover_at(&self, x: i32, y: i32) -> Option<Hover> {
        if !self.readout_free() || !self.pool.auditioning_wave() {
            return None;
        }
        let (face, rows) = (self.face_rect(), self.readout_rows());
        let (fx, fy) = self.face_point(x, y);
        let beside = Rect::new(face.w, 0, tile_inner(self.aside_cell()).x - face::FRAME - face.x - face.w, face.h);
        if !face::readout_rect(rows).contains(fx, fy) && !beside.contains(fx, fy) {
            return None;
        }
        let wave = face::pictured_rect(rows);
        Some(Hover::Audition(wave.contains(fx, fy).then_some(fx - wave.x)))
    }

    pub(super) fn skip_to(&mut self, column: Option<i32>) -> bool {
        let Some(column) = column else {
            return false;
        };
        let width = face::pictured_rect(self.readout_rows()).w.max(1);
        self.skip_audition((f64::from(column) + 0.5) / f64::from(width))
    }

    fn audition_held(&self) -> bool {
        let beside = matches!(self.hover, Hover::Audition(_) | Hover::Load | Hover::Button(Button::Show(_) | Button::Stock | Button::Save));
        beside && self.readout_free() && self.pool.sounding().is_some()
    }

    fn glimpsed(&self, held: bool) -> Option<(String, Peek, bool)> {
        if held {
            let (path, wave) = self.pool.sounding()?;
            return Some((stem_of(path), Peek::Wave(Arc::clone(wave)), true));
        }
        if self.hover != Hover::Browser {
            return None;
        }
        let (name, path) = match self.browser.under()? {
            Under::Wave { name, path } | Under::Midi { name, path, .. } => (name, path),
            _ => return None,
        };
        Some((String::from(name), self.pool.peeked(path)?, self.pool.auditioning(path)))
    }
}

fn byline(name: &str, author: &str) -> String {
    if author.is_empty() { String::from(name) } else { format!("{name} by {author}") }
}

fn planned(plan: Plan) -> &'static str {
    match plan {
        Plan::Palette | Plan::Replaces => "REPLACES",
        Plan::Cores => "CORES",
        Plan::Joins => "JOINS",
    }
}

fn landing_word(landing: Option<Landing>) -> &'static str {
    match landing {
        Some(Landing { track: Some(_), .. }) => "JOINS",
        Some(_) => "NEW TRACK",
        None => "",
    }
}

fn articulated(note: &Note) -> String {
    let articulation = note.articulation;
    let mut parts = vec![format!("VEL {}", note.velocity)];
    if articulation.cents != 0.0 {
        parts.push(face::spell(Format::SignedCents, f64::from(articulation.cents)));
    }
    if let Some(modulation) = articulation.modulation {
        parts.push(format!("MOD {}", face::spell(Format::SignedPercent, f64::from(modulation))));
    }
    if articulation.shift != 0 {
        parts.push(face::spell(Format::Semitones, f64::from(articulation.shift)));
    }
    if articulation.join != arp::Join::Play {
        parts.push(String::from(articulation.join.spell()));
    }
    parts.join(" \u{b7} ")
}
