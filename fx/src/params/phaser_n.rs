use super::*;

params!(PhaserN {
    lead rate_hz = 0.5, "rateHz", PhaserN::MIN_RATE_HZ..=PhaserN::MAX_RATE_HZ;
    lead depth_octaves = 2.0, "depthOctaves", 0.0..=PhaserN::MAX_DEPTH_OCTAVES;
    lead center_hz = 800.0, "centerHz", PhaserN::MIN_CENTER_HZ..=PhaserN::MAX_CENTER_HZ;
    lead spread = 0.5, "spread", 0.0..=1.0;
    lead feedback = 0.3, "feedback", -1.0..=1.0;
    custom stages: usize = 4, "stages", "one of 2, 4, 6, 8, 12, 16; default 4", |p, d, f| f.lead("stages", Json::Number(p.stages as f64), p.stages == d.stages), |json, d| PhaserN::nearest_stages(number(json, "stages", d.stages as f64));
});

impl PhaserN {
    pub const MIN_RATE_HZ: f64 = 0.01;
    pub const MAX_RATE_HZ: f64 = 400.0;
    pub const MAX_DEPTH_OCTAVES: f64 = 24.0;
    pub const MIN_CENTER_HZ: f64 = 30.0;
    pub const MAX_CENTER_HZ: f64 = 8000.0;
    pub const STAGES: [usize; 6] = [2, 4, 6, 8, 12, 16];
    pub const STAGE_LABELS: [&'static str; 6] = ["2", "4", "6", "8", "12", "16"];

    pub fn nearest_stages(count: f64) -> usize {
        PhaserN::STAGES.into_iter().min_by(|one, other| (*one as f64 - count).abs().total_cmp(&(*other as f64 - count).abs())).unwrap_or(PhaserN::DEFAULT.stages)
    }

    pub fn stage_count(&self) -> usize {
        PhaserN::nearest_stages(self.stages as f64)
    }

    pub fn reacts(&self) -> bool {
        self.feedback != 0.0
    }
}

table! {
    pub PARAMS: PhaserN {
        RATE = "PHASER N", "RATE", field!(rate_hz), log(PhaserN::MIN_RATE_HZ, PhaserN::MAX_RATE_HZ);
        DEPTH = "PHASER N", "DEPTH", field!(depth_octaves), skewed(0.0, PhaserN::MAX_DEPTH_OCTAVES, 2.0);
        CENTER = "PHASER N", "CENTER", field!(center_hz), log(PhaserN::MIN_CENTER_HZ, PhaserN::MAX_CENTER_HZ);
        SPREAD = "PHASER N", "SPREAD", field!(spread), UNIT;
        FEEDBACK = "PHASER N", "FEEDBACK", field!(feedback), BIPOLAR;
    }
}
