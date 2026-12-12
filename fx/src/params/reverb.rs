use super::*;

choice!(pub Tank { Plate = "Plate" / "plate", Hall = "Hall" / "hall" });

params!(Cutoff {
    number hz = Filter::MIN_HZ, "cutoffHz", Filter::MIN_HZ..=Filter::MAX_HZ;
});

params!(Reverb {
    pick tank: Tank = Tank::Plate, "tank";
    lead pre_delay_ms = 20.0, "preDelayMs", 0.0..=Reverb::MAX_PRE_DELAY_MS;
    number gain_db = 0.0, "inputGainDb", -Reverb::MAX_GAIN_DB..=Reverb::MAX_GAIN_DB;
    number stereo = 1.0, "stereoInput", 0.0..=1.0;
    nested low_cut: Cutoff = Cutoff::DEFAULT, "filter1";
    nested high_cut: Cutoff = Cutoff { hz: Filter::MAX_HZ }, "filter2";
    number input_diffusion = 1.0, "inputDiffusion", 0.0..=1.0;
    lead size = 1.0, "sizeTimes", 0.1..=Reverb::MAX_SIZE;
    lead decay_s = 1.8, "decayS", Reverb::MIN_DECAY_S..=60.0;
    number diffusion = 0.5, "diffusion", 0.0..=Reverb::MAX_DIFFUSION;
    number mod_depth = 4.0 / 48.0, "modDepthMs", 0.0..=Reverb::MAX_MOD_DEPTH_MS;
    lead mod_rate_hz = 0.7, "modRateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    number low_damp_hz = Filter::MIN_HZ, "lowDampHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    number damping_hz = Filter::MAX_HZ, "dampingHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    number shimmer = 0.0, "shimmer", 0.0..=Reverb::MAX_SHIMMER;
    number shift = 12.0, "shiftSemitones", -24.0..=24.0;
    number shimmer_low_hz = 200.0, "shimmerLowHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    number shimmer_high_hz = 9000.0, "shimmerHighHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    number width = 1.0, "width", 0.0..=1.0;
    number forward = 1.0, "forwardLevel", 0.0..=1.0;
    number reverse = 0.0, "reverseLevel", 0.0..=1.0;
    flag freeze = false, "freeze";
    number tap1_ms = 10.0, "tap1Ms", 0.0..=Reverb::MAX_TAP_MS;
    flag tap1_sync = false, "tap1Sync";
    choice tap1_division: Division = Division::Quarter, "tap1Division";
    number tap1_level = 0.0, "tap1Level", 0.0..=1.0;
    number tap1_side = 0.0, "tap1Side", -1.0..=1.0;
    number tap1_cross = 0.0, "tap1Cross", 0.0..=1.0;
    number tap2_ms = 20.0, "tap2Ms", 0.0..=Reverb::MAX_TAP_MS;
    flag tap2_sync = false, "tap2Sync";
    choice tap2_division: Division = Division::Quarter, "tap2Division";
    number tap2_level = 0.0, "tap2Level", 0.0..=1.0;
    number tap2_side = 0.0, "tap2Side", -1.0..=1.0;
    number tap2_cross = 0.0, "tap2Cross", 0.0..=1.0;
    number tap3_ms = 40.0, "tap3Ms", 0.0..=Reverb::MAX_TAP_MS;
    flag tap3_sync = false, "tap3Sync";
    choice tap3_division: Division = Division::Quarter, "tap3Division";
    number tap3_level = 0.0, "tap3Level", 0.0..=1.0;
    number tap3_side = 0.0, "tap3Side", -1.0..=1.0;
    number tap3_cross = 0.0, "tap3Cross", 0.0..=1.0;
    number tap4_ms = 80.0, "tap4Ms", 0.0..=Reverb::MAX_TAP_MS;
    flag tap4_sync = false, "tap4Sync";
    choice tap4_division: Division = Division::Quarter, "tap4Division";
    number tap4_level = 0.0, "tap4Level", 0.0..=1.0;
    number tap4_side = 0.0, "tap4Side", -1.0..=1.0;
    number tap4_cross = 0.0, "tap4Cross", 0.0..=1.0;
    number tap5_ms = 160.0, "tap5Ms", 0.0..=Reverb::MAX_TAP_MS;
    flag tap5_sync = false, "tap5Sync";
    choice tap5_division: Division = Division::Quarter, "tap5Division";
    number tap5_level = 0.0, "tap5Level", 0.0..=1.0;
    number tap5_side = 0.0, "tap5Side", -1.0..=1.0;
    number tap5_cross = 0.0, "tap5Cross", 0.0..=1.0;
    number tap_gain_db = 0.0, "tapGainDb", -Reverb::MAX_GAIN_DB..=Reverb::MAX_GAIN_DB;
    number tap_stereo = 1.0, "tapStereo", 0.0..=1.0;
    number tap_low_cut_hz = Filter::MIN_HZ, "tapLowCutHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    number tap_high_cut_hz = Filter::MAX_HZ, "tapHighCutHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    number tap_cross = 0.0, "earlyCross", 0.0..=1.0;
    number tap_cross_ms = 10.0, "crossMs", 0.0..=Reverb::MAX_CROSS_MS;
});

impl Reverb {
    pub const MAX_PRE_DELAY_MS: f64 = 500.0;
    pub const MAX_GAIN_DB: f64 = 24.0;
    pub const MAX_MOD_DEPTH_MS: f64 = 20.0;
    pub const MAX_SIZE: f64 = 10.0;
    pub const MIN_DECAY_S: f64 = 0.03;
    pub const MAX_DIFFUSION: f64 = 0.7;
    pub const MAX_SHIMMER: f64 = 0.95;
    pub const MAX_TAP_MS: f64 = 2000.0;
    pub const MAX_CROSS_MS: f64 = 80.0;
    pub const TAPS: usize = 5;
    pub const STARTING_WET: f64 = 0.2;

    pub fn taps(&self) -> [(f64, Option<Division>, f64, f64, f64); Reverb::TAPS] {
        [
            (self.tap1_ms, self.tap1_sync.then_some(self.tap1_division), self.tap1_level, self.tap1_side, self.tap1_cross),
            (self.tap2_ms, self.tap2_sync.then_some(self.tap2_division), self.tap2_level, self.tap2_side, self.tap2_cross),
            (self.tap3_ms, self.tap3_sync.then_some(self.tap3_division), self.tap3_level, self.tap3_side, self.tap3_cross),
            (self.tap4_ms, self.tap4_sync.then_some(self.tap4_division), self.tap4_level, self.tap4_side, self.tap4_cross),
            (self.tap5_ms, self.tap5_sync.then_some(self.tap5_division), self.tap5_level, self.tap5_side, self.tap5_cross),
        ]
    }

    pub fn tapping(&self) -> bool {
        self.taps().iter().any(|(_, _, level, _, _)| *level > 0.0)
    }
}

const HZ: Scale = log(Filter::MIN_HZ, Filter::MAX_HZ);
const DB: Scale = linear(-Reverb::MAX_GAIN_DB, Reverb::MAX_GAIN_DB);

table! {
    LISTED: Reverb {
        PRE_DELAY = "SPACE", "PRE-DELAY", field!(pre_delay_ms), linear(0.0, Reverb::MAX_PRE_DELAY_MS);
        GAIN = "IN", "GAIN", field!(gain_db), DB;
        STEREO = "IN", "STEREO", field!(stereo), UNIT;
        LOW_CUT = "IN", "LOW CUT", field!(low_cut.hz), HZ;
        HIGH_CUT = "IN", "HIGH CUT", field!(high_cut.hz), HZ;
        IN_DIFFUSE = "IN", "DIFFUSE", field!(input_diffusion), UNIT;
        SIZE = "SPACE", "SIZE", field!(size), log(0.1, Reverb::MAX_SIZE);
        DECAY = "SPACE", "DECAY", field!(decay_s), log(Reverb::MIN_DECAY_S, 60.0);
        DIFFUSE = "SPACE", "DIFFUSE", field!(diffusion), linear(0.0, Reverb::MAX_DIFFUSION);
        DEPTH = "MODULATION", "DEPTH", field!(mod_depth), skewed(0.0, Reverb::MAX_MOD_DEPTH_MS, 4.0);
        RATE = "MODULATION", "RATE", field!(mod_rate_hz), RATE_HZ;
        LOW_DAMP = "DAMPING", "LOW DAMP", field!(low_damp_hz), HZ;
        HIGH_DAMP = "DAMPING", "HIGH DAMP", field!(damping_hz), HZ;
        SHIMMER = "SHIMMER", "SHIMMER", field!(shimmer), linear(0.0, Reverb::MAX_SHIMMER);
        PITCH = "SHIMMER", "PITCH", field!(shift), linear(-24.0, 24.0);
        SHIMMER_LOW = "SHIMMER", "SHIMMER LOW", field!(shimmer_low_hz), HZ;
        SHIMMER_HIGH = "SHIMMER", "SHIMMER HIGH", field!(shimmer_high_hz), HZ;
        WIDTH = "SPACE", "WIDTH", field!(width), UNIT;
        FORWARD = "SPACE", "FORWARD", field!(forward), UNIT;
        REVERSE = "SPACE", "REVERSE", field!(reverse), UNIT;
        TAP1_TIME = "TAPS", "TAP 1 TIME", field!(tap1_ms), skewed(0.0, Reverb::MAX_TAP_MS, 3.0);
        TAP1_LEVEL = "TAPS", "TAP 1 LEVEL", field!(tap1_level), UNIT;
        TAP1_PAN = "TAPS", "TAP 1 PAN", field!(tap1_side), BIPOLAR;
        TAP1_CROSS = "TAPS", "TAP 1 CROSS FEED", field!(tap1_cross), UNIT;
        TAP2_TIME = "TAPS", "TAP 2 TIME", field!(tap2_ms), skewed(0.0, Reverb::MAX_TAP_MS, 3.0);
        TAP2_LEVEL = "TAPS", "TAP 2 LEVEL", field!(tap2_level), UNIT;
        TAP2_PAN = "TAPS", "TAP 2 PAN", field!(tap2_side), BIPOLAR;
        TAP2_CROSS = "TAPS", "TAP 2 CROSS FEED", field!(tap2_cross), UNIT;
        TAP3_TIME = "TAPS", "TAP 3 TIME", field!(tap3_ms), skewed(0.0, Reverb::MAX_TAP_MS, 3.0);
        TAP3_LEVEL = "TAPS", "TAP 3 LEVEL", field!(tap3_level), UNIT;
        TAP3_PAN = "TAPS", "TAP 3 PAN", field!(tap3_side), BIPOLAR;
        TAP3_CROSS = "TAPS", "TAP 3 CROSS FEED", field!(tap3_cross), UNIT;
        TAP4_TIME = "TAPS", "TAP 4 TIME", field!(tap4_ms), skewed(0.0, Reverb::MAX_TAP_MS, 3.0);
        TAP4_LEVEL = "TAPS", "TAP 4 LEVEL", field!(tap4_level), UNIT;
        TAP4_PAN = "TAPS", "TAP 4 PAN", field!(tap4_side), BIPOLAR;
        TAP4_CROSS = "TAPS", "TAP 4 CROSS FEED", field!(tap4_cross), UNIT;
        TAP5_TIME = "TAPS", "TAP 5 TIME", field!(tap5_ms), skewed(0.0, Reverb::MAX_TAP_MS, 3.0);
        TAP5_LEVEL = "TAPS", "TAP 5 LEVEL", field!(tap5_level), UNIT;
        TAP5_PAN = "TAPS", "TAP 5 PAN", field!(tap5_side), BIPOLAR;
        TAP5_CROSS = "TAPS", "TAP 5 CROSS FEED", field!(tap5_cross), UNIT;
        TAP_GAIN = "TAPS", "GAIN", field!(tap_gain_db), DB;
        TAP_STEREO = "TAPS", "STEREO", field!(tap_stereo), UNIT;
        TAP_LOW_CUT = "TAPS", "LOW CUT", field!(tap_low_cut_hz), HZ;
        TAP_HIGH_CUT = "TAPS", "HIGH CUT", field!(tap_high_cut_hz), HZ;
        TAP_CROSS = "TAPS", "CROSS", field!(tap_cross), UNIT;
        TAP_CROSS_TIME = "TAPS", "CROSS TIME", field!(tap_cross_ms), skewed(0.0, Reverb::MAX_CROSS_MS, 2.0);
    }
}

pub static PARAMS: &[Param<Reverb>] = LISTED;
