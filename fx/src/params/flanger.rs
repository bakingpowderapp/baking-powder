use super::*;
use super::bands::{BandLevels, Bands, stage};

choice!(pub FlangerMode { Standard = "Standard" / "standard", ThruZero = "ThruZero" / "thru-zero", Vintage = "Vintage" / "vintage", Tape = "Tape" / "tape" });

choice!(pub FlangerShape { Sine = "Sine" / "sine", Triangle = "Triangle" / "triangle", Smoothed = "Smoothed" / "smoothed", Log = "Log" / "log" });

params!(FlangerStage {
    pick mode: FlangerMode = FlangerMode::Standard, "mode";
    flag peak = false, "peakPolarity";
    choice shape: FlangerShape = FlangerShape::Smoothed, "shape";
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.4, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=1.0;
    number center_ms = 3.0, "centerMs", 0.1..=15.0;
    number spread = 0.7, "spread", 0.0..=1.0;
    number start_phase = 0.0, "startPhase", 0.0..=1.0;
    lead feedback = 0.45, "feedback", -1.0..=1.0;
    number width = 1.0, "width", 0.0..=1.5;
    number dry = 0.0, "dry", 0.0..=1.0;
});

fn describe(key: &str) -> Option<&'static str> {
    Some(match key {
        "mode" => "flanger mode",
        "peakPolarity" => "add the wet as a peak; off subtracts it as a notch",
        "shape" => "LFO shape",
        "depth" => "delay modulation depth",
        "centerMs" => "modulation centre delay",
        "feedback" => "feedback; negative inverts polarity",
        _ => return None,
    })
}

stage!(FlangerStage, "flanger", |stage| matches!(stage.mode, FlangerMode::Vintage | FlangerMode::Tape), describe);

pub type Flanger = Bands<FlangerStage>;

bank!(pub FlangerKnobs: Flanger { rate, depth, center, spread, phase, feedback, dry, width });

macro_rules! flanger_band {
    ($n:expr, $band:literal) => {
        FlangerKnobs {
            rate: Param::new($band, "RATE", field!(bands[$n].stage.rate_hz), RATE_HZ),
            depth: Param::new($band, "DEPTH", field!(bands[$n].stage.depth), UNIT),
            center: Param::new($band, "CENTER", field!(bands[$n].stage.center_ms), log(0.1, 15.0)),
            spread: Param::new($band, "SPREAD", field!(bands[$n].stage.spread), UNIT),
            phase: Param::new($band, "PHASE", field!(bands[$n].stage.start_phase), UNIT),
            feedback: Param::new($band, "FEEDBACK", field!(bands[$n].stage.feedback), BIPOLAR),
            dry: Param::new($band, "DRY", field!(bands[$n].stage.dry), UNIT),
            width: Param::new($band, "WIDTH", field!(bands[$n].stage.width), linear(0.0, 1.5)),
        }
    };
}

pub const FLANGER1: FlangerKnobs = flanger_band!(0, "FLANGER 1");
pub const FLANGER2: FlangerKnobs = flanger_band!(1, "FLANGER 2");
pub const FLANGER3: FlangerKnobs = flanger_band!(2, "FLANGER 3");
pub const FLANGER4: FlangerKnobs = flanger_band!(3, "FLANGER 4");

const LEVELS: [BandLevels<Flanger>; SPLIT_BANDS] = Flanger::LEVELS;

static FLAT: [Param<Flanger>; 47] = flat(&[&FLANGER1.all(), &FLANGER2.all(), &FLANGER3.all(), &FLANGER4.all(), &LEVELS[0].all(), &LEVELS[1].all(), &LEVELS[2].all(), &LEVELS[3].all(), &Flanger::CROSSOVERS]);
pub static PARAMS: &[Param<Flanger>] = &FLAT;
