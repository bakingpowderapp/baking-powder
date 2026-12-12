use sdk::draw::{DrawList, Rect, Tone};
use sdk::face::LABEL_SCALE;
use sdk::font;
use crate::Params;
use crate::params::{FREAK_BANDS, Slot};
use super::freak::{BandState, Banded};

pub const STRIP_FLOOR_DB: f32 = -48.0;
pub const QUIET_STRIPS: [[f32; 2]; FREAK_BANDS] = [[0.0, STRIP_FLOOR_DB]; FREAK_BANDS];
pub(super) const METER_W: i32 = font::GLYPH_W * LABEL_SCALE;
const HALO: i32 = 1;

pub(super) fn draw_meter(list: &mut DrawList, lane: Rect, level_db: f32) {
    let share = ((level_db - STRIP_FLOOR_DB) / -STRIP_FLOOR_DB).clamp(0.0, 1.0);
    let lit = (f64::from(lane.h) * f64::from(share)).round() as i32;
    if lane.w <= 0 || lit <= 0 {
        return;
    }
    let bar = Rect::new(lane.x, lane.y + lane.h - lit, lane.w, lit);
    list.fill(Rect::new(bar.x - HALO, bar.y - HALO, bar.w + 2 * HALO, bar.h + 2 * HALO), Tone::Ground);
    list.fill(bar, Tone::Ink75);
}

fn heard<P: Banded>(p: &P) -> [bool; FREAK_BANDS] {
    let count = p.count();
    let soloing = (0..count).any(|band| p.state(band) == BandState::Solo);
    std::array::from_fn(|band| {
        band < count
            && match p.state(band) {
                BandState::Solo => true,
                BandState::On => !soloing,
                BandState::Mute | BandState::Off => false,
            }
    })
}

impl Slot {
    pub fn heard_bands(&self) -> [bool; FREAK_BANDS] {
        match &self.params {
            Params::Freak(p) => heard(p),
            Params::Chorus(p) => heard(p),
            Params::Flanger(p) => heard(p),
            Params::Phaser(p) => heard(p),
            Params::Parallel(p) => heard(p),
            Params::Suppressor(p) => heard(p),
            _ => [false; FREAK_BANDS],
        }
    }
}
