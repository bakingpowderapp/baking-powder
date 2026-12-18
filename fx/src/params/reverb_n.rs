use super::*;

choice!(pub ReverbNTank { Plate = "PLATE" / "plate", Hall = "HALL" / "hall" });

params!(ReverbN {
    lead pre_delay_ms = 20.0, "preDelayMs", 0.0..=ReverbN::MAX_PRE_DELAY_MS;
    lead size = 1.0, "sizeTimes", ReverbN::MIN_SIZE..=ReverbN::MAX_SIZE;
    pick tank: ReverbNTank = ReverbNTank::Plate, "tank";
    lead decay_s = 1.8, "decayS", ReverbN::MIN_DECAY_S..=ReverbN::MAX_DECAY_S;
    lead damping_hz = 20_000.0, "dampingHz", ReverbN::MIN_DAMPING_HZ..=ReverbN::MAX_DAMPING_HZ;
    lead low_cut_hz = 20.0, "lowCutHz", ReverbN::MIN_LOW_CUT_HZ..=ReverbN::MAX_LOW_CUT_HZ;
    pick low_cut_slope: Slope = Slope::Twelve, "lowCutSlopeDb";
    lead high_cut_hz = 20_000.0, "highCutHz", ReverbN::MIN_HIGH_CUT_HZ..=ReverbN::MAX_HIGH_CUT_HZ;
    pick high_cut_slope: Slope = Slope::Twelve, "highCutSlopeDb";
    lead diffusion = 0.5, "diffusion", 0.0..=ReverbN::MAX_DIFFUSION;
    lead mod_depth_ms = 4.0 / 48.0, "modDepthMs", 0.0..=ReverbN::MAX_MOD_DEPTH_MS;
    number forward = 1.0, "forwardLevel", 0.0..=1.0;
    number reverse = 0.0, "reverseLevel", 0.0..=1.0;
});

impl ReverbN {
    pub const MAX_PRE_DELAY_MS: f64 = 500.0;
    pub const MIN_SIZE: f64 = 0.1;
    pub const MAX_SIZE: f64 = 2.0;
    pub const MIN_DECAY_S: f64 = 0.03;
    pub const MAX_DECAY_S: f64 = 60.0;
    pub const MIN_DAMPING_HZ: f64 = 1000.0;
    pub const MAX_DAMPING_HZ: f64 = 20_000.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;
    pub const MAX_DIFFUSION: f64 = 0.7;
    pub const MAX_MOD_DEPTH_MS: f64 = 2.0;
}

table! {
    pub PARAMS: ReverbN {
        PRE = "REVERB N", "PRE", field!(pre_delay_ms), linear(0.0, ReverbN::MAX_PRE_DELAY_MS);
        SIZE = "REVERB N", "SIZE", field!(size), log(ReverbN::MIN_SIZE, ReverbN::MAX_SIZE);
        DECAY = "REVERB N", "DECAY", field!(decay_s), log(ReverbN::MIN_DECAY_S, ReverbN::MAX_DECAY_S);
        DAMP = "REVERB N", "DAMP", field!(damping_hz), log(ReverbN::MIN_DAMPING_HZ, ReverbN::MAX_DAMPING_HZ);
        LOW_CUT = "REVERB N", "LOW CUT", field!(low_cut_hz), log(ReverbN::MIN_LOW_CUT_HZ, ReverbN::MAX_LOW_CUT_HZ);
        HIGH_CUT = "REVERB N", "HIGH CUT", field!(high_cut_hz), log(ReverbN::MIN_HIGH_CUT_HZ, ReverbN::MAX_HIGH_CUT_HZ);
        DIFFUSE = "REVERB N", "DIFFUSE", field!(diffusion), linear(0.0, ReverbN::MAX_DIFFUSION);
        MOD = "REVERB N", "MOD", field!(mod_depth_ms), skewed(0.0, ReverbN::MAX_MOD_DEPTH_MS, 4.0);
        FORWARD = "REVERB N", "FORWARD", field!(forward), UNIT;
        REVERSE = "REVERB N", "REVERSE", field!(reverse), UNIT;
    }
}
