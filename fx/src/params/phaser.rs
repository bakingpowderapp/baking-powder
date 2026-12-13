use super::*;
use super::bands::{BandLevels, Bands, stage};

choice!(pub Routing { Single = "Single" / "single", Series = "Series" / "series" });

choice!(pub PhaserShape { Sine = "Sine" / "sine", Triangle = "Tri" / "triangle", Arc = "Arc" / "arc", Round = "Round" / "round", Square = "Square" / "square", Step4 = "Step 4" / "step-4", Step8 = "Step 8" / "step-8", SampleHold = "S&H" / "sample-hold" });

pub const STAGES: [usize; 6] = [2, 4, 6, 8, 12, 16];

pub const STAGE_LABELS: [&str; 6] = ["2", "4", "6", "8", "12", "16"];

fn stages(value: f64) -> usize {
    STAGES.iter().copied().min_by_key(|stage| (*stage as f64 - value).abs() as i64).unwrap_or(4)
}

params!(PhaserStage {
    choice routing: Routing = Routing::Single, "routing";
    custom stages: usize = 4, "stages", "one of 2, 4, 6, 8, 12, 16; default 4", |p, d, f| f.lead("stages", Json::Number(p.stages as f64), p.stages == d.stages), |json, d| stages(number(json, "stages", d.stages as f64));
    number rate_ratio = 1.618_033_988_7, "rateRatio", 0.25..=4.0;
    custom stage_offset: i32 = 0, "stageOffset", "whole number -4 to 4, default 0", |p, d, f| f.number("stageOffset", f64::from(p.stage_offset), f64::from(d.stage_offset)), |json, d| number(json, "stageOffset", f64::from(d.stage_offset)).clamp(-4.0, 4.0).round() as i32;
    choice shape: PhaserShape = PhaserShape::Sine, "shape";
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.5, "rateHz", PhaserStage::MIN_RATE_HZ..=PhaserStage::MAX_RATE_HZ;
    lead depth_octaves = 2.0, "depthOctaves", 0.0..=PhaserStage::MAX_DEPTH_OCTAVES;
    lead center_hz = 800.0, "centerHz", 30.0..=8000.0;
    flag stage_clamp = false, "stageClamp";
    number sweep_floor_hz = PhaserStage::MAX_FLOOR_HZ, "sweepFloorHz", PhaserStage::MIN_FLOOR_HZ..=PhaserStage::MAX_FLOOR_HZ;
    number sweep_ceiling_hz = PhaserStage::CEILING_HZ, "sweepCeilingHz", PhaserStage::MIN_CEILING_HZ..=PhaserStage::MAX_CEILING_HZ;
    number spread = 0.5, "spread", 0.0..=1.0;
    number stage_spread = 0.0, "stageSpreadOctaves", 0.0..=PhaserStage::MAX_STAGE_SPREAD;
    number right_offset = 0.0, "rightOffsetOctaves", -PhaserStage::MAX_RIGHT_OFFSET..=PhaserStage::MAX_RIGHT_OFFSET;
    number start_phase = 0.0, "startPhase", 0.0..=1.0;
    flag vintage = false, "vintage";
    lead feedback = 0.3, "feedback", -1.0..=1.0;
    number feedback_low_cut_hz = 120.0, "feedbackLowCutHz", PhaserStage::MIN_LOW_CUT_HZ..=PhaserStage::MAX_LOW_CUT_HZ;
    number feedback_high_cut_hz = 8000.0, "feedbackHighCutHz", PhaserStage::MIN_HIGH_CUT_HZ..=PhaserStage::HIGH_CUT_OFF_HZ;
    number drive = 1.5, "driveTimes", 1.0..=4.0;
    number width = 1.0, "width", 0.0..=1.5;
    number dry = 0.0, "dry", 0.0..=1.0;
    number blend = 0.5, "blend", 0.0..=1.0;
});

impl PhaserStage {
    pub const MIN_RATE_HZ: f64 = 0.01;
    pub const MAX_RATE_HZ: f64 = 400.0;
    pub const MAX_DEPTH_OCTAVES: f64 = 24.0;
    pub const MIN_FLOOR_HZ: f64 = 1.0;
    pub const MAX_FLOOR_HZ: f64 = 20.0;
    pub const MIN_CEILING_HZ: f64 = 1000.0;
    pub const CEILING_HZ: f64 = 18_000.0;
    pub const MAX_CEILING_HZ: f64 = 20_000.0;
    pub const MAX_STAGE_SPREAD: f64 = 4.0;
    pub const MAX_RIGHT_OFFSET: f64 = 3.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const HIGH_CUT_OFF_HZ: f64 = 20_000.0;
}

fn describe(key: &str) -> Option<&'static str> {
    Some(match key {
        "routing" => "one phaser, or two in series",
        "stages" => "stage count",
        "rateRatio" => "second phaser rate multiplier",
        "stageOffset" => "second phaser stage offset",
        "shape" => "LFO shape",
        "depthOctaves" => "sweep depth in octaves",
        "centerHz" => "sweep centre frequency",
        "stageClamp" => "let the centre sweep past sweepFloorHz and sweepCeilingHz, each stage still held between them; acts only when stageSpreadOctaves is above 0",
        "sweepFloorHz" => "lowest stage frequency",
        "sweepCeilingHz" => "highest stage frequency",
        "stageSpreadOctaves" => "stage spacing in octaves around the centre",
        "rightOffsetOctaves" => "right channel frequency offset in octaves",
        "vintage" => "feedback coloration",
        "feedback" => "feedback, either polarity",
        "feedbackLowCutHz" => "low cut in the feedback",
        "feedbackHighCutHz" => "high cut in the feedback; 20000 is off",
        "blend" => "swept signal against the input; 0.5 is equal parts",
        "driveTimes" => "feedback saturation under vintage",
        _ => return None,
    })
}

stage!(PhaserStage, "phaser", |_| true, describe);

pub type Phaser = Bands<PhaserStage>;

bank!(pub PhaserKnobs: Phaser { rate_ratio, dry, stage_offset, rate, depth, center, sweep_floor, sweep_ceiling, spread, stage_spread, right_offset, phase, feedback, drive, width, blend, low_cut, high_cut });

macro_rules! phaser_band {
    ($n:expr, $band:literal) => {
        PhaserKnobs {
            rate_ratio: Param::new($band, "RATE RATIO", field!(bands[$n].stage.rate_ratio), log(0.25, 4.0)),
            dry: Param::new($band, "DRY", field!(bands[$n].stage.dry), UNIT),
            stage_offset: Param::new($band, "STAGE OFFSET", int!(bands[$n].stage.stage_offset), linear(-4.0, 4.0)),
            rate: Param::new($band, "RATE", field!(|p: &Phaser| p.bands[$n].stage.rate_hz, |p: &mut Phaser, v| p.bands[$n].stage.rate_hz = v), log(PhaserStage::MIN_RATE_HZ, PhaserStage::MAX_RATE_HZ)),
            depth: Param::new($band, "DEPTH", field!(bands[$n].stage.depth_octaves), skewed(0.0, PhaserStage::MAX_DEPTH_OCTAVES, 2.0)),
            center: Param::new($band, "CENTER", field!(bands[$n].stage.center_hz), log(30.0, 8000.0)),
            sweep_floor: Param::new($band, "SWEEP FLOOR", field!(bands[$n].stage.sweep_floor_hz), log(PhaserStage::MIN_FLOOR_HZ, PhaserStage::MAX_FLOOR_HZ)),
            sweep_ceiling: Param::new($band, "SWEEP CEILING", field!(bands[$n].stage.sweep_ceiling_hz), log(PhaserStage::MIN_CEILING_HZ, PhaserStage::MAX_CEILING_HZ)),
            spread: Param::new($band, "SPREAD", field!(bands[$n].stage.spread), UNIT),
            stage_spread: Param::new($band, "STAGE SPREAD", field!(bands[$n].stage.stage_spread), linear(0.0, PhaserStage::MAX_STAGE_SPREAD)),
            right_offset: Param::new($band, "RIGHT OFFSET", field!(bands[$n].stage.right_offset), linear(-PhaserStage::MAX_RIGHT_OFFSET, PhaserStage::MAX_RIGHT_OFFSET)),
            phase: Param::new($band, "PHASE", field!(bands[$n].stage.start_phase), UNIT),
            feedback: Param::new($band, "FEEDBACK", field!(bands[$n].stage.feedback), BIPOLAR),
            drive: Param::new($band, "DRIVE", field!(bands[$n].stage.drive), linear(1.0, 4.0)),
            width: Param::new($band, "WIDTH", field!(bands[$n].stage.width), linear(0.0, 1.5)),
            blend: Param::new($band, "BLEND", field!(bands[$n].stage.blend), UNIT),
            low_cut: Param::new($band, "FEEDBACK LOW CUT", field!(bands[$n].stage.feedback_low_cut_hz), log(PhaserStage::MIN_LOW_CUT_HZ, PhaserStage::MAX_LOW_CUT_HZ)),
            high_cut: Param::new($band, "FEEDBACK HIGH CUT", field!(bands[$n].stage.feedback_high_cut_hz), log(PhaserStage::MIN_HIGH_CUT_HZ, PhaserStage::HIGH_CUT_OFF_HZ)),
        }
    };
}

pub const PHASER1: PhaserKnobs = phaser_band!(0, "PHASER 1");
pub const PHASER2: PhaserKnobs = phaser_band!(1, "PHASER 2");
pub const PHASER3: PhaserKnobs = phaser_band!(2, "PHASER 3");
pub const PHASER4: PhaserKnobs = phaser_band!(3, "PHASER 4");

const LEVELS: [BandLevels<Phaser>; SPLIT_BANDS] = Phaser::LEVELS;

static FLAT: [Param<Phaser>; 87] = flat(&[&PHASER1.all(), &PHASER2.all(), &PHASER3.all(), &PHASER4.all(), &LEVELS[0].all(), &LEVELS[1].all(), &LEVELS[2].all(), &LEVELS[3].all(), &Phaser::CROSSOVERS]);
pub static PARAMS: &[Param<Phaser>] = &FLAT;
