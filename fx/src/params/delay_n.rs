use super::*;

choice!(pub DelayNRouting { Stereo = "STEREO" / "stereo", PingPong = "PINGPONG" / "pingpong" });

params!(DelayN {
    switch left_sync = true, "leftSync";
    custom left_division: Division = DelayN::DIVISION, "leftDivision", DelayN::divisions(), |p, d, f| f.lead("leftDivision", Json::String(String::from(p.left_division.name())), p.left_division == d.left_division), |json, d| DelayN::offered(name(json, "leftDivision"), d.left_division);
    lead left_time_ms = 375.0, "leftTimeMs", DelayN::MIN_TIME_MS..=DelayN::MAX_TIME_MS;
    switch right_sync = true, "rightSync";
    custom right_division: Division = DelayN::DIVISION, "rightDivision", DelayN::divisions(), |p, d, f| f.lead("rightDivision", Json::String(String::from(p.right_division.name())), p.right_division == d.right_division), |json, d| DelayN::offered(name(json, "rightDivision"), d.right_division);
    lead right_time_ms = 500.0, "rightTimeMs", DelayN::MIN_TIME_MS..=DelayN::MAX_TIME_MS;
    lead feedback = 0.35, "feedback", 0.0..=1.0;
    pick routing: DelayNRouting = DelayNRouting::Stereo, "routing";
    number width = 1.0, "width", 0.0..=1.0;
    number low_cut_hz = 80.0, "lowCutHz", DelayN::MIN_LOW_CUT_HZ..=DelayN::MAX_LOW_CUT_HZ;
    pick low_cut_slope: Slope = Slope::Six, "lowCutSlopeDb";
    number high_cut_hz = 16_000.0, "highCutHz", DelayN::MIN_HIGH_CUT_HZ..=DelayN::MAX_HIGH_CUT_HZ;
    pick high_cut_slope: Slope = Slope::Six, "highCutSlopeDb";
    number wow = 0.0, "wow", 0.0..=1.0;
    number forward = 1.0, "forwardLevel", 0.0..=1.0;
    number reverse = 0.0, "reverseLevel", 0.0..=1.0;
});

impl DelayN {
    pub const MIN_TIME_MS: f64 = 1.0;
    pub const MAX_TIME_MS: f64 = 4000.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;
    const DIVISION: Division = Division::Quarter;

    fn divisions() -> Json {
        one_of(Division::labels_no_longer_than(LONGEST_TIME_DIVISION), DelayN::DIVISION.name())
    }

    fn offered(named: Option<&str>, kept: Division) -> Division {
        match named.and_then(Division::from_name) {
            Some(division) if TIME_DIVISIONS.contains(&division) => division,
            Some(_) => LONGEST_TIME_DIVISION,
            None => kept,
        }
    }
}

table! {
    pub PARAMS: DelayN {
        LEFT_TIME = "DELAY N", "L TIME", field!(left_time_ms), log(DelayN::MIN_TIME_MS, DelayN::MAX_TIME_MS);
        RIGHT_TIME = "DELAY N", "R TIME", field!(right_time_ms), log(DelayN::MIN_TIME_MS, DelayN::MAX_TIME_MS);
        FEEDBACK = "DELAY N", "FEEDBACK", field!(feedback), UNIT;
        WIDTH = "DELAY N", "WIDTH", field!(width), UNIT;
        LOW_CUT = "DELAY N", "LOW CUT", field!(low_cut_hz), log(DelayN::MIN_LOW_CUT_HZ, DelayN::MAX_LOW_CUT_HZ);
        HIGH_CUT = "DELAY N", "HIGH CUT", field!(high_cut_hz), log(DelayN::MIN_HIGH_CUT_HZ, DelayN::MAX_HIGH_CUT_HZ);
        WOW = "DELAY N", "WOW", field!(wow), UNIT;
        FORWARD = "DELAY N", "FORWARD", field!(forward), UNIT;
        REVERSE = "DELAY N", "REVERSE", field!(reverse), UNIT;
    }
}
