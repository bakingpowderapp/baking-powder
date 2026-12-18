use super::*;
use super::bands::{BandLevels, Bands, stage};

params!(PhaserNStage {
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.5, "rateHz", PhaserNStage::MIN_RATE_HZ..=PhaserNStage::MAX_RATE_HZ;
    lead depth_octaves = 2.0, "depthOctaves", 0.0..=PhaserNStage::MAX_DEPTH_OCTAVES;
    lead center_hz = 800.0, "centerHz", PhaserNStage::MIN_CENTER_HZ..=PhaserNStage::MAX_CENTER_HZ;
    lead spread = 0.5, "spread", 0.0..=1.0;
    lead feedback = 0.3, "feedback", -1.0..=1.0;
    custom stages: usize = 4, "stages", "one of 2, 4, 6, 8, 12, 16; default 4", |p, d, f| f.lead("stages", Json::Number(p.stages as f64), p.stages == d.stages), |json, d| PhaserNStage::nearest_stages(number(json, "stages", d.stages as f64));
    lead low_cut_hz = 20.0, "lowCutHz", PhaserNStage::MIN_LOW_CUT_HZ..=PhaserNStage::MAX_LOW_CUT_HZ;
    pick low_cut_slope: Slope = Slope::Twelve, "lowCutSlopeDb";
    lead high_cut_hz = 20_000.0, "highCutHz", PhaserNStage::MIN_HIGH_CUT_HZ..=PhaserNStage::MAX_HIGH_CUT_HZ;
    pick high_cut_slope: Slope = Slope::Twelve, "highCutSlopeDb";
});

impl PhaserNStage {
    pub const MIN_RATE_HZ: f64 = 0.01;
    pub const MAX_RATE_HZ: f64 = 400.0;
    pub const MAX_DEPTH_OCTAVES: f64 = 24.0;
    pub const MIN_CENTER_HZ: f64 = 30.0;
    pub const MAX_CENTER_HZ: f64 = 8000.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;
    pub const STAGES: [usize; 6] = [2, 4, 6, 8, 12, 16];
    pub const STAGE_LABELS: [&'static str; 6] = ["2 STAGE", "4 STAGE", "6 STAGE", "8 STAGE", "12 STAGE", "16 STAGE"];

    pub fn nearest_stages(count: f64) -> usize {
        PhaserNStage::STAGES.into_iter().min_by(|one, other| (*one as f64 - count).abs().total_cmp(&(*other as f64 - count).abs())).unwrap_or(PhaserNStage::DEFAULT.stages)
    }

    pub fn stage_count(&self) -> usize {
        PhaserNStage::nearest_stages(self.stages as f64)
    }
}

fn describe(key: &str) -> Option<&'static str> {
    Some(match key {
        "sync" => "use the tempo division instead of rateHz",
        "division" => "synced LFO division",
        "rateHz" => "how fast the notches sweep while sync is off",
        "depthOctaves" => "the whole sweep's span in octaves, half below centerHz and half above",
        "centerHz" => "the middle of the sweep",
        "spread" => "right LFO phase ahead of the left; 1 is half a cycle, 180°, and 0 sweeps both alike",
        "feedback" => "feeds the swept sound back in, so it rings sharper; negative rings at other pitches",
        "stages" => "how many all-pass stages; each two make one notch",
        "lowCutHz" => "high-pass on the swept path's input at lowCutSlopeDb, keeping lows out of the swept sound and every pass of the feedback while the dry plays them at full level; 20 is off, the filter then out of the path",
        "highCutHz" => "low-pass on the swept sound at highCutSlopeDb, darkening it and every pass of the feedback; 20000 is off, the filter then out of the path",
        "lowCutSlopeDb" | "highCutSlopeDb" => return crate::keyed::steepness(key),
        _ => return None,
    })
}

stage!(PhaserNStage, "", |_| false, describe);

pub type PhaserN = Bands<PhaserNStage>;

bank!(pub PhaserNKnobs: PhaserN { rate, depth, center, spread, feedback, low_cut, high_cut });

const fn knobs<const N: usize>(band: &'static str) -> PhaserNKnobs {
    PhaserNKnobs {
        rate: Param::new(band, "RATE", field!(bands[N].stage.rate_hz), log(PhaserNStage::MIN_RATE_HZ, PhaserNStage::MAX_RATE_HZ)),
        depth: Param::new(band, "DEPTH", field!(bands[N].stage.depth_octaves), skewed(0.0, PhaserNStage::MAX_DEPTH_OCTAVES, 2.0)),
        center: Param::new(band, "CENTER", field!(bands[N].stage.center_hz), log(PhaserNStage::MIN_CENTER_HZ, PhaserNStage::MAX_CENTER_HZ)),
        spread: Param::new(band, "SPREAD", field!(bands[N].stage.spread), UNIT),
        feedback: Param::new(band, "FEEDBACK", field!(bands[N].stage.feedback), BIPOLAR),
        low_cut: Param::new(band, "LOW CUT", field!(bands[N].stage.low_cut_hz), log(PhaserNStage::MIN_LOW_CUT_HZ, PhaserNStage::MAX_LOW_CUT_HZ)),
        high_cut: Param::new(band, "HIGH CUT", field!(bands[N].stage.high_cut_hz), log(PhaserNStage::MIN_HIGH_CUT_HZ, PhaserNStage::MAX_HIGH_CUT_HZ)),
    }
}

pub const KNOBS: [PhaserNKnobs; SPLIT_BANDS] = [knobs::<0>("PHASER N 1"), knobs::<1>("PHASER N 2"), knobs::<2>("PHASER N 3"), knobs::<3>("PHASER N 4")];

const LEVELS: [BandLevels<PhaserN>; SPLIT_BANDS] = PhaserN::LEVELS;

static FLAT: [Param<PhaserN>; 43] = flat(&[&KNOBS[0].all(), &KNOBS[1].all(), &KNOBS[2].all(), &KNOBS[3].all(), &LEVELS[0].all(), &LEVELS[1].all(), &LEVELS[2].all(), &LEVELS[3].all(), &PhaserN::CROSSOVERS]);
pub static PARAMS: &[Param<PhaserN>] = &FLAT;
