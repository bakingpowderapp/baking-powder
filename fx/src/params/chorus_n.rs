use super::*;

params!(ChorusN {
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.5, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=1.0;
    lead center_ms = 3.5, "centerMs", ChorusN::MIN_CENTER_MS..=ChorusN::MAX_CENTER_MS;
    lead spread = 1.0, "spread", 0.0..=1.0;
    lead low_cut_hz = 20.0, "lowCutHz", ChorusN::MIN_LOW_CUT_HZ..=ChorusN::MAX_LOW_CUT_HZ;
    lead high_cut_hz = 6600.0, "highCutHz", ChorusN::MIN_HIGH_CUT_HZ..=ChorusN::MAX_HIGH_CUT_HZ;
});

impl ChorusN {
    pub const MIN_CENTER_MS: f64 = 1.0;
    pub const MAX_CENTER_MS: f64 = 40.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;
}

table! {
    pub PARAMS: ChorusN {
        RATE = "CHORUS", "RATE", field!(rate_hz), RATE_HZ;
        DEPTH = "CHORUS", "DEPTH", field!(depth), UNIT;
        CENTER = "CHORUS", "CENTER", field!(center_ms), log(ChorusN::MIN_CENTER_MS, ChorusN::MAX_CENTER_MS);
        SPREAD = "CHORUS", "SPREAD", field!(spread), UNIT;
        LOW_CUT = "CHORUS", "LOW CUT", field!(low_cut_hz), log(ChorusN::MIN_LOW_CUT_HZ, ChorusN::MAX_LOW_CUT_HZ);
        HIGH_CUT = "CHORUS", "HIGH CUT", field!(high_cut_hz), log(ChorusN::MIN_HIGH_CUT_HZ, ChorusN::MAX_HIGH_CUT_HZ);
    }
}
