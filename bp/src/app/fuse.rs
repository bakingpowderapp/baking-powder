use super::*;
use super::view::return_name;
use crate::audio::{Cause, TRIP_DB, Trip};

pub(super) const FUSE_TRIPPED: &str = "FUSE TRIPPED";
const OKAY: &str = "OK";

#[derive(Clone, Copy)]
pub(super) enum Halted {
    Playback,
    Export,
    Bounce,
    Flatten,
    Swell,
}

impl Halted {
    fn advice(self) -> String {
        let halted = match self {
            Halted::Playback => "Playback",
            Halted::Export => "Export",
            Halted::Bounce => "Bounce",
            Halted::Flatten => "Flatten",
            Halted::Swell => "Swell",
        };
        format!("{halted} stopped; turn its feedback or gain down")
    }
}

pub(super) struct Fused {
    name: String,
    reached: String,
    halted: Halted,
}

pub(super) fn bar_of(beat: f64) -> i64 {
    (beat / f64::from(BEATS_PER_BAR)).floor() as i64 + 1
}

impl App {
    fn driver_name(&self, host: Host) -> String {
        match host {
            Host::Track(track) => match self.project.tracks.get(track) {
                Some(found) if !found.name.is_empty() => found.name.clone(),
                Some(found) => format!("{} {}", found.kind(), track + 1),
                None => format!("{TRACK} {}", track + 1),
            },
            Host::Send(_) | Host::Master => return_name(host),
        }
    }

    pub(super) fn fuse_tripped(&mut self, trip: Trip, halted: Halted) {
        let at = trip.beat.map(|beat| format!(" at bar {}", bar_of(beat))).unwrap_or_default();
        let reached = match trip.cause {
            Cause::Level(level) => format!("Reached {}{at}, past the +{TRIP_DB}dB fuse", decibels(level)),
            Cause::Broken => format!("Put out a broken number{at}"),
        };
        self.fused = Some(Fused { name: self.driver_name(trip.host), reached, halted });
    }

    pub(super) fn tick_fuse(&mut self) -> bool {
        let Some(trip) = self.audio.as_mut().and_then(Audio::tripped) else {
            return false;
        };
        let taken = self.live.takes.is_some();
        self.stop();
        if taken {
            self.finish_edit();
        }
        self.tripped = Some(trip);
        self.fuse_tripped(trip, Halted::Playback);
        true
    }

    pub(super) fn draw_fuse(&mut self) {
        let Some((name, reached, advice)) = self.fused.as_ref().map(|fused| (fused.name.clone(), fused.reached.clone(), fused.halted.advice())) else {
            return;
        };
        let (rect, message) = (self.fuse_rect(), self.fuse_message());
        self.list.fill(rect, Tone::Ground);
        self.list.frame(message, BORDER, Tone::Ink100);
        let inner = tile_inner(message);
        let (x, mut y) = (inner.x + TEXT_PAD, inner.y + TEXT_PAD);
        self.list.text(x, y, FUSE_TRIPPED, Tone::Ink50, TEXT_SCALE);
        y += font::GLYPH_H * TEXT_SCALE + ASK_LEADING;
        self.list.text(x, y, &font::shortened(&name, font::glyphs_in(inner.w - 2 * TEXT_PAD, ASK_NAME_SCALE)), Tone::Ink100, ASK_NAME_SCALE);
        y += font::GLYPH_H * ASK_NAME_SCALE + ASK_LEADING;
        for line in [reached, advice] {
            self.list.text(x, y, &font::shortened(&line, font::glyphs_in(inner.w - 2 * TEXT_PAD, face::LABEL_SCALE)), Tone::Ink75, face::LABEL_SCALE);
            y += font::GLYPH_H * face::LABEL_SCALE + ASK_LEADING;
        }
        self.draw_control(self.fuse_button(), BORDER, OKAY, false, self.hover == Hover::Confirm, false);
    }
}
