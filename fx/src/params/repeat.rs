use super::*;

choice!(pub RepeatStyle { Stutter = "Stutter" / "stutter", Build = "Build" / "build", Fade = "Fade" / "fade", Drop = "Drop" / "drop", Reverse = "Reverse" / "reverse", Chop = "Chop" / "chop" });

pub const RATES: &[Division] = Division::ALL.split_at(Division::Bar as usize).1;

pub const RATE_LABELS: &[&str] = sdk::division::LABELS.split_at(sdk::division::LABELS.len() - RATES.len()).1;

params!(Repeat {
    pick every: Division = Division::Bar, "every";
    pick length: Division = Division::Quarter, "length";
    custom position: usize = 0, "position", "whole number from 1, default the last slot", |p, d, f| f.number("position", p.position as f64, d.position as f64), |json, d| number(json, "position", d.position as f64).round().max(0.0) as usize;
    own rate: Division = Division::Sixteenth, "rate", |p, d, key, f| f.lead(key, Json::from(p.rate.name()), p.rate == d.rate), |json, d, key| name(json, key).and_then(Division::from_name).map_or(d.rate, |rate| if RATES.contains(&rate) { rate } else { RATES[0] }), |d, key, about, f| f.manual(key, one_of(RATE_LABELS, d.rate.name()), about);
    pick style: RepeatStyle = RepeatStyle::Stutter, "style";
    lead dice = 0.0, "dice", 0.0..=1.0;
});

const EDGE: f64 = 1e-9;

impl Repeat {
    pub const LANE_LAST: f64 = 16.0;

    pub fn slots(&self) -> usize {
        let period = self.every.beats();
        (period / self.length.beats().min(period) + EDGE).floor().max(1.0) as usize
    }

    pub fn slot(&self) -> usize {
        match self.position {
            0 => self.slots(),
            slot => slot.min(self.slots()),
        }
    }

    fn seat(&mut self, slot: f64) {
        let slot = slot.round().max(1.0) as usize;
        self.position = if slot >= self.slots() { 0 } else { slot };
    }

    fn laned(&self) -> f64 {
        match self.position {
            0 => Repeat::LANE_LAST,
            slot => (slot as f64).min(Repeat::LANE_LAST - 1.0),
        }
    }

    fn lane(&mut self, slot: f64) {
        let slot = slot.round().max(1.0);
        self.position = if slot >= Repeat::LANE_LAST { 0 } else { slot as usize };
    }
}

pub const POSITION: Param<Repeat> = Param::new("ROLL", "POSITION", field!(Repeat::laned, Repeat::lane), linear(1.0, Repeat::LANE_LAST)).saved("position");
pub const SLOT: Param<Repeat> = Param { get: |p| p.slot() as f64, set: Repeat::seat, ..POSITION };
pub const DICE: Param<Repeat> = Param::new("ROLL", "DICE", field!(dice), UNIT);
pub const PARAMS: &[Param<Repeat>] = &[POSITION, DICE];
