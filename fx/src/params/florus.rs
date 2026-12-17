use super::*;
use super::bands::{BandLevels, Bands, stage};

params!(FlorusStage {
    lead rate_hz = 0.5, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=1.0;
    number center_ms = 3.5, "centerMs", FlorusStage::MIN_CENTER_MS..=FlorusStage::MAX_CENTER_MS;
    number spread = 1.0, "spread", 0.0..=1.0;
    lead feedback = 0.0, "feedback", -1.0..=1.0;
    number high_cut_hz = 10_000.0, "highCutHz", FlorusStage::MIN_HIGH_CUT_HZ..=FlorusStage::MAX_HIGH_CUT_HZ;
});

impl FlorusStage {
    pub const MIN_CENTER_MS: f64 = 0.1;
    pub const MAX_CENTER_MS: f64 = 50.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;
}

fn describe(key: &str) -> Option<&'static str> {
    Some(match key {
        "depth" => "sweep as a share of centerMs; 1 swings the delay from about 0 to twice centerMs",
        "centerMs" => "the delay the sweep moves around, 0.1 to 50 ms; short flanges, long choruses",
        "feedback" => "feeds the delay back into itself; 0 is a chorus, up rings like a flanger, negative sounds hollow",
        "highCutHz" => "low-pass on the delay line's input, darkening the delayed sound and every pass of the feedback",
        _ => return None,
    })
}

stage!(FlorusStage, "florus", |stage| stage.feedback != 0.0, describe);

pub type Florus = Bands<FlorusStage>;

bank!(pub FlorusKnobs: Florus { rate, depth, center, spread, feedback, high_cut });

macro_rules! florus_band {
    ($n:expr, $band:literal) => {
        FlorusKnobs {
            rate: Param::new($band, "RATE", field!(bands[$n].stage.rate_hz), RATE_HZ),
            depth: Param::new($band, "DEPTH", field!(bands[$n].stage.depth), UNIT),
            center: Param::new($band, "CENTER", field!(bands[$n].stage.center_ms), log(FlorusStage::MIN_CENTER_MS, FlorusStage::MAX_CENTER_MS)),
            spread: Param::new($band, "SPREAD", field!(bands[$n].stage.spread), UNIT),
            feedback: Param::new($band, "FEEDBACK", field!(bands[$n].stage.feedback), BIPOLAR),
            high_cut: Param::new($band, "HIGH CUT", field!(bands[$n].stage.high_cut_hz), log(FlorusStage::MIN_HIGH_CUT_HZ, FlorusStage::MAX_HIGH_CUT_HZ)),
        }
    };
}

pub const FLORUS1: FlorusKnobs = florus_band!(0, "FLORUS 1");
pub const FLORUS2: FlorusKnobs = florus_band!(1, "FLORUS 2");
pub const FLORUS3: FlorusKnobs = florus_band!(2, "FLORUS 3");
pub const FLORUS4: FlorusKnobs = florus_band!(3, "FLORUS 4");

const LEVELS: [BandLevels<Florus>; SPLIT_BANDS] = Florus::LEVELS;

static FLAT: [Param<Florus>; 39] = flat(&[&FLORUS1.all(), &FLORUS2.all(), &FLORUS3.all(), &FLORUS4.all(), &LEVELS[0].all(), &LEVELS[1].all(), &LEVELS[2].all(), &LEVELS[3].all(), &Florus::CROSSOVERS]);
pub static PARAMS: &[Param<Florus>] = &FLAT;
