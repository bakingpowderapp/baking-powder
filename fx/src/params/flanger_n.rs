use super::*;

choice!(pub ThruZero { Off = "OFF" / "off", Notch = "NOTCH" / "notch", Peak = "PEAK" / "peak" });

params!(FlangerN {
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.4, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=1.0;
    number center_ms = 3.0, "centerMs", FlangerN::MIN_CENTER_MS..=FlangerN::MAX_CENTER_MS;
    number spread = 0.5, "spread", 0.0..=1.0;
    lead feedback = 0.45, "feedback", -1.0..=1.0;
    number low_cut_hz = 20.0, "lowCutHz", FlangerN::MIN_LOW_CUT_HZ..=FlangerN::MAX_LOW_CUT_HZ;
    pick low_cut_slope: Slope = Slope::Twelve, "lowCutSlopeDb";
    number high_cut_hz = 20_000.0, "highCutHz", FlangerN::MIN_HIGH_CUT_HZ..=FlangerN::MAX_HIGH_CUT_HZ;
    pick high_cut_slope: Slope = Slope::Twelve, "highCutSlopeDb";
    pick thru_zero: ThruZero = ThruZero::Off, "thruZero";
});

impl FlangerN {
    pub const MIN_CENTER_MS: f64 = 0.1;
    pub const MAX_CENTER_MS: f64 = 15.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;
    const ON_INPUT: [&'static str; 5] = ["FEEDBACK", "LOW CUT", "LOW CUT SLOPE", "HIGH CUT", "HIGH CUT SLOPE"];

    pub fn held_back(sample_rate: f64) -> usize {
        (FlangerN::MAX_CENTER_MS * 0.001 * sample_rate).ceil() as usize
    }

    pub fn latency(&self, sample_rate: f64) -> usize {
        if self.thru_zero == ThruZero::Off { 0 } else { FlangerN::held_back(sample_rate) }
    }

    pub fn depth_of(&self, name: &str, sample_rate: f64) -> usize {
        if FlangerN::ON_INPUT.contains(&name) { 0 } else { self.latency(sample_rate) }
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
