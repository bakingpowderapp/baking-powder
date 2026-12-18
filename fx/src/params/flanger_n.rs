use super::*;

params!(FlangerN {
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.4, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=1.0;
    number center_ms = 3.0, "centerMs", FlangerN::MIN_CENTER_MS..=FlangerN::MAX_CENTER_MS;
    number spread = 0.5, "spread", 0.0..=1.0;
    lead feedback = 0.45, "feedback", -1.0..=1.0;
    number low_cut_hz = 20.0, "lowCutHz", FlangerN::MIN_LOW_CUT_HZ..=FlangerN::MAX_LOW_CUT_HZ;
    pick low_cut_slope: Slope = Slope::Six, "lowCutSlopeDb";
    number high_cut_hz = 10_000.0, "highCutHz", FlangerN::MIN_HIGH_CUT_HZ..=FlangerN::MAX_HIGH_CUT_HZ;
    pick high_cut_slope: Slope = Slope::Six, "highCutSlopeDb";
});

impl FlangerN {
    pub const MIN_CENTER_MS: f64 = 0.1;
    pub const MAX_CENTER_MS: f64 = 15.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;

    pub fn reacts(&self) -> bool {
        self.feedback != 0.0
    }

    pub fn cuts_lows(&self) -> bool {
        self.low_cut_hz > FlangerN::MIN_LOW_CUT_HZ
    }

    pub fn keeps_lows(&self) -> bool {
        !self.cuts_lows()
    }
}

table! {
    pub PARAMS: FlangerN {
        RATE = "FLANGER N", "RATE", field!(rate_hz), RATE_HZ;
        DEPTH = "FLANGER N", "DEPTH", field!(depth), UNIT;
        CENTER = "FLANGER N", "CENTER", field!(center_ms), log(FlangerN::MIN_CENTER_MS, FlangerN::MAX_CENTER_MS);
        SPREAD = "FLANGER N", "SPREAD", field!(spread), UNIT;
        FEEDBACK = "FLANGER N", "FEEDBACK", field!(feedback), BIPOLAR;
        LOW_CUT = "FLANGER N", "LOW CUT", field!(low_cut_hz), log(FlangerN::MIN_LOW_CUT_HZ, FlangerN::MAX_LOW_CUT_HZ);
        HIGH_CUT = "FLANGER N", "HIGH CUT", field!(high_cut_hz), log(FlangerN::MIN_HIGH_CUT_HZ, FlangerN::MAX_HIGH_CUT_HZ);
    }
}
