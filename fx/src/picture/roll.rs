use std::f64::consts::TAU;
use sdk::division::Division;
use sdk::draw::{DrawList, Rect, Tone};
use sdk::face::Cell;
use crate::params::Repeat;
use crate::params::repeat::POSITION;
use crate::repeat::{Pass, Window, passes, sliced};
use super::{footed, labelled};

const GUTTER: i32 = 12;
const RIM: f64 = 6.0;
const TICK: f64 = 0.75;
const TICK_ROOM: f64 = 4.0;
const WEDGE_ARC: f64 = 4.0;
const SEAM: f64 = 1.0;
const SEAM_ROOM: f64 = 4.0;
const HAND: f64 = 1.0;
const HALO: f64 = 1.0;
const PLAYHEAD: i32 = 2;
const SPLIT_W: i32 = 3;
const STAIRS: i32 = 4;
const STAIRS_W: i32 = 8;
const MUTED_H: i32 = 3;
const LEAST_H: i32 = 2;
const NEAR: f64 = 1e-6;

fn named(beats: f64) -> String {
    if let Some(division) = Division::ALL.into_iter().find(|division| (division.beats() - beats).abs() < NEAR) {
        return String::from(division.name());
    }
    let straight = 4.0 / beats;
    if (straight - straight.round()).abs() < NEAR { format!("1/{straight:.0}") } else { format!("1/{:.0}.", 6.0 / beats) }
}

struct Dial<'a> {
    radius: f64,
    wedge: (f64, f64),
    steps: f64,
    slots: f64,
    dense: bool,
    passes: &'a [Pass],
    hand: Option<(f64, f64)>,
}

impl Dial<'_> {
    fn pass(&self, share: f64, reach: f64) -> Tone {
        let at = self.passes.partition_point(|pass| pass.until <= share).min(self.passes.len() - 1);
        let pass = &self.passes[at];
        let arc = (self.wedge.1 - self.wedge.0) * TAU * reach;
        if at > 0 && (pass.until - pass.from) * arc >= SEAM_ROOM && (share - pass.from) * arc < SEAM {
            return Tone::Ink25;
        }
        match (pass.live, pass.shape) {
            (true, _) => Tone::Ink50,
            (false, Some(_)) => Tone::Ink100,
            (false, None) => Tone::Ground,
        }
    }

    fn rim(&self, turn: f64, reach: f64) -> Tone {
        if self.dense {
            return Tone::Ink50;
        }
        let back = (1.0 - turn) * self.steps;
        let off = (back - back.round().min(self.slots)).abs().min(turn * self.steps);
        if off / self.steps * TAU * reach <= TICK { Tone::Ink75 } else { Tone::Ink25 }
    }

    fn tone(&self, dx: f64, dy: f64) -> Option<Tone> {
        let reach = dx.hypot(dy);
        if let Some((across, down)) = self.hand {
            let along = dx * across + dy * down;
            let off = if along < 0.0 { reach } else if along > self.radius { (dx - across * self.radius).hypot(dy - down * self.radius) } else { (dx * down - dy * across).abs() };
            if off <= HAND {
                return Some(Tone::Ink100);
            }
            if off <= HAND + HALO {
                return Some(Tone::Ground);
            }
        }
        if reach > self.radius {
            return None;
        }
        let turn = (dx.atan2(-dy) / TAU).rem_euclid(1.0);
        if reach > self.radius - RIM {
            return Some(self.rim(turn, reach));
        }
        let (from, until) = self.wedge;
        Some(if turn >= from && turn < until { self.pass((turn - from) / (until - from), reach) } else { Tone::Ink25 })
    }
}

fn draw_dial(list: &mut DrawList, face: Rect, window: &Window, passes: &[Pass], phase: Option<f32>) {
    let radius = f64::from(face.w) / 2.0;
    let (start, end) = window.span(1);
    let least = WEDGE_ARC / (TAU * (radius - RIM));
    let (from, until) = (start / window.period, end / window.period);
    let wedge = if until - from < least { ((until - least).max(0.0), (until - least).max(0.0) + least) } else { (from, until) };
    let steps = window.period / window.length;
    let hand = phase.map(|phase| (f64::from(phase) * TAU).sin_cos()).map(|(sin, cos)| (sin, -cos));
    let dial = Dial { radius, wedge, steps, slots: window.slots as f64, dense: TAU * radius / steps < TICK_ROOM, passes, hand };
    let spill = (HAND + HALO).ceil() as i32;
    for y in -spill..face.h + spill {
        let mut run: Option<(i32, Tone)> = None;
        for x in -spill..=face.w + spill {
            let tone = if x < face.w + spill { dial.tone(f64::from(x) + 0.5 - radius, f64::from(y) + 0.5 - radius) } else { None };
            if run.map(|(_, tone)| tone) == tone {
                continue;
            }
            if let Some((began, tone)) = run {
                list.fill(Rect::new(face.x + began, face.y + y, x - began, 1), tone);
            }
            run = tone.map(|tone| (x, tone));
        }
    }
}

fn draw_lane(list: &mut DrawList, lane: Rect, passes: &[Pass], through: Option<f32>) {
    let floor = lane.y + lane.h - 1;
    let tall = lane.h - 1;
    let across = |share: f64| lane.x + (share * f64::from(lane.w)).round() as i32;
    let mut drawn = lane.x;
    for pass in passes {
        let (left, right) = (across(pass.from).max(drawn), across(pass.until));
        let split = right - across(pass.from) >= SPLIT_W;
        let w = right - left - i32::from(split);
        if w <= 0 {
            continue;
        }
        drawn = right;
        let Some(shape) = pass.shape else {
            list.fill(Rect::new(left, floor - MUTED_H, w, MUTED_H), Tone::Ink50);
            continue;
        };
        let h = ((f64::from(tall) * f64::from(shape.level)).round() as i32).clamp(LEAST_H, tall);
        if pass.live {
            list.fill(Rect::new(left, floor - tall, w, tall), Tone::Ink50);
        } else if shape.reversed && w >= STAIRS_W {
            for stair in 0..STAIRS {
                let (x, next) = (left + w * stair / STAIRS, left + w * (stair + 1) / STAIRS);
                let rise = (h * (stair + 1) / STAIRS).max(LEAST_H);
                list.fill(Rect::new(x, floor - rise, next - x, rise), Tone::Ink100);
            }
        } else {
            list.fill(Rect::new(left, floor - h, w, h), Tone::Ink100);
        }
    }
    list.fill(Rect::new(lane.x, floor, lane.w, 1), Tone::Ink50);
    if let Some(through) = through {
        let x = lane.x + (f64::from(through) * f64::from(lane.w - PLAYHEAD)).round() as i32;
        list.fill(Rect::new(x - 1, lane.y, PLAYHEAD + 2, lane.h), Tone::Ground);
        list.fill(Rect::new(x, lane.y, PLAYHEAD, lane.h), Tone::Ink100);
    }
}

pub(crate) fn draw_roll(list: &mut DrawList, inner: Rect, p: &Repeat, caption: Option<(&Cell<Repeat>, &str)>, phase: f32, through: f32) {
    let window = Window::of(p);
    let slot = format!("{} OF {}", window.slots - window.back, window.slots);
    let area = match caption {
        Some((cell, value)) => labelled(list, inner, [cell.param.band, cell.param.name], if cell.param.name == POSITION.name { &slot } else { value }),
        None => {
            footed(list, inner, &format!("EVERY {}  LENGTH {}  RATE {}", p.every.name(), named(window.length), named(sliced(p, window.length).0)));
            labelled(list, inner, [POSITION.band, POSITION.name], &slot)
        }
    };
    let passes: Vec<Pass> = passes(p).collect();
    let playing = phase.is_finite().then_some(phase);
    let size = area.h.min(area.w / 2);
    draw_dial(list, Rect::new(area.x, area.y + (area.h - size) / 2, size, size), &window, &passes, playing);
    draw_lane(list, Rect::new(area.x + size + GUTTER, area.y, area.w - size - GUTTER, area.h), &passes, playing.map(|_| through).filter(|through| *through >= 0.0));
}
