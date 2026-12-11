use super::*;

choice!(pub RepeatStyle { Stutter = "Stutter" / "stutter", Build = "Build" / "build", Fade = "Fade" / "fade", Drop = "Drop" / "drop", Reverse = "Reverse" / "reverse", Chop = "Chop" / "chop" });

pub const RATES: &[Division] = Division::ALL.split_at(Division::Bar as usize).1;

pub const RATE_LABELS: &[&str] = sdk::division::LABELS.split_at(sdk::division::LABELS.len() - RATES.len()).1;

params!(Repeat {
    pick every: Division = Division::Bar, "every";
    pick length: Division = Division::Quarter, "length";
    whole offset: usize = 0, "offset", 0.0..=Repeat::OFFSETS;
    own rate: Division = Division::Sixteenth, "rate", |p, d, key, f| f.lead(key, Json::from(p.rate.name()), p.rate == d.rate), |json, d, key| name(json, key).and_then(Division::from_name).filter(|rate| RATES.contains(rate)).unwrap_or(d.rate), |d, key, about, f| f.manual(key, one_of(RATE_LABELS, d.rate.name()), about);
    pick style: RepeatStyle = RepeatStyle::Stutter, "style";
    lead dice = 0.0, "dice", 0.0..=1.0;
});

impl Repeat {
    pub const OFFSETS: f64 = 15.0;
}

table! {
    pub PARAMS: Repeat {
        OFFSET = "ROLL", "OFFSET", int!(offset), linear(0.0, Repeat::OFFSETS);
        DICE = "ROLL", "DICE", field!(dice), UNIT;
    }
}
