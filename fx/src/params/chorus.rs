use super::*;
use super::bands::{BandLevels, Bands, stage};

choice!(pub ChorusMode { Standard = "Standard" / "standard", Vintage = "Vintage" / "vintage", Ensemble = "Ensemble" / "ensemble", Spatial = "Spatial" / "spatial", Classic = "Classic" / "classic" });

params!(ChorusStage {
    pick mode: ChorusMode = ChorusMode::Standard, "mode";
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.5, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=ChorusStage::MAX_DEPTH;
    number center_ms = 11.0, "centerMs", 1.0..=40.0;
    number far_center_ms = 0.0, "farCenterMs", 0.0..=ChorusStage::MAX_FAR_CENTER_MS;
    number far_phase = 0.5, "farPhase", 0.0..=1.0;
    number spread = 1.0, "spread", 0.0..=1.0;
    number start_phase = 0.0, "startPhase", 0.0..=1.0;
    number feedback = 0.0, "feedback", 0.0..=1.0;
    nested filter1: Filter = ChorusStage::LOW_CUT, "filter1";
    nested filter2: Filter = ChorusStage::HIGH_CUT, "filter2";
    number width = 1.0, "width", 0.0..=1.5;
    number trim_db = 0.0, "trimDb", -24.0..=24.0;
    flag crossfade = false, "crossfade";
    flag dual = false, "dual";
});

impl ChorusStage {
    pub const MAX_DEPTH: f64 = 5.0;
    pub const MAX_FAR_CENTER_MS: f64 = 75.0;
    pub const LOW_CUT: Filter = Filter { pass: Pass::High, hz: 80.0, resonant: true, ..Filter::DEFAULT };
    pub const HIGH_CUT: Filter = Filter { on: true, slope: Slope::Six, hz: 16_000.0, ..Filter::DEFAULT };
    pub const FILTERS: usize = 2;

    pub fn filters(&self) -> [Filter; ChorusStage::FILTERS] {
        [self.filter1, self.filter2]
    }
}

fn filter_description(key: &str) -> Option<&'static str> {
    Some(match key.split_once('.')? {
        (_, "on") => "filter on",
        (_, "type") => "low-pass, high-pass or band-pass",
        (_, "slopeDb") => "slope in dB per octave",
        ("filter1", "cutoffHz") => "cutoff; filters the wet",
        (_, "cutoffHz") => "cutoff; filters the wet and feedback",
        (_, "resonant") => "resonant cut shaped by Q; needs 12 or 24",
        (_, "q") => "resonance, or band width; 0.71 is flat",
        _ => return None,
    })
}

fn describe(key: &str) -> Option<&'static str> {
    filter_description(key).or(Some(match key {
        "mode" => "chorus mode",
        "depth" => "delay modulation depth",
        "centerMs" => "modulation centre delay",
        "farCenterMs" => "second tap delay on the same LFO; 0 is off",
        "farPhase" => "far tap phase relative to the first",
        "feedback" => "wet feedback",
        "trimDb" => "gain after the chorus mix",
        "crossfade" => "equal-power dry/wet crossfade",
        "dual" => "second tap at 1.5 times centerMs",
        _ => return None,
    }))
}

stage!(ChorusStage, "chorus", |stage| stage.mode == ChorusMode::Vintage, describe);

pub type Chorus = Bands<ChorusStage>;

impl Chorus {
    pub const FILTER_TRAYS: [&'static [usize]; SPLIT_BANDS] = [&[0, 1], &[2, 3], &[4, 5], &[6, 7]];
}

impl Filtered for Chorus {
    fn sites(&self) -> &'static [&'static [usize]] {
        &Chorus::FILTER_TRAYS
    }

    fn filter(&self, unit: usize) -> &Filter {
        let stage = &self.bands[unit / ChorusStage::FILTERS % SPLIT_BANDS].stage;
        if unit.is_multiple_of(ChorusStage::FILTERS) { &stage.filter1 } else { &stage.filter2 }
    }

    fn filter_mut(&mut self, unit: usize) -> &mut Filter {
        let stage = &mut self.bands[unit / ChorusStage::FILTERS % SPLIT_BANDS].stage;
        if unit.is_multiple_of(ChorusStage::FILTERS) { &mut stage.filter1 } else { &mut stage.filter2 }
    }

    fn holds(&self) -> bool {
        true
    }
}

bank!(pub ChorusKnobs: Chorus { rate, depth, center, far_center, far_phase, spread, phase, feedback, width, trim });

macro_rules! chorus_band {
    ($n:expr, $band:literal) => {
        ChorusKnobs {
            rate: Param::new($band, "RATE", field!(bands[$n].stage.rate_hz), RATE_HZ),
            depth: Param::new($band, "DEPTH", field!(|p: &Chorus| p.bands[$n].stage.depth, |p: &mut Chorus, v| p.bands[$n].stage.depth = v), linear(0.0, ChorusStage::MAX_DEPTH)),
            center: Param::new($band, "CENTER", field!(bands[$n].stage.center_ms), log(1.0, 40.0)),
            far_center: Param::new($band, "FAR CENTER", field!(bands[$n].stage.far_center_ms), skewed(0.0, ChorusStage::MAX_FAR_CENTER_MS, 2.0)),
            far_phase: Param::new($band, "FAR PHASE", field!(bands[$n].stage.far_phase), UNIT),
            spread: Param::new($band, "SPREAD", field!(bands[$n].stage.spread), UNIT),
            phase: Param::new($band, "PHASE", field!(bands[$n].stage.start_phase), UNIT),
            feedback: Param::new($band, "FEEDBACK", field!(bands[$n].stage.feedback), UNIT),
            width: Param::new($band, "WIDTH", field!(bands[$n].stage.width), linear(0.0, 1.5)),
            trim: Param::new($band, "TRIM", field!(bands[$n].stage.trim_db), linear(-24.0, 24.0)),
        }
    };
}

macro_rules! chorus_filters {
    ($n:expr, $first:literal, $second:literal) => {
        [filter_params!($first, bands[$n].stage.filter1), filter_params!($second, bands[$n].stage.filter2)]
    };
}

pub const CHORUS1: ChorusKnobs = chorus_band!(0, "CHORUS 1");
pub const CHORUS2: ChorusKnobs = chorus_band!(1, "CHORUS 2");
pub const CHORUS3: ChorusKnobs = chorus_band!(2, "CHORUS 3");
pub const CHORUS4: ChorusKnobs = chorus_band!(3, "CHORUS 4");
pub const FILTERS1: [FilterKnobs<Chorus>; ChorusStage::FILTERS] = chorus_filters!(0, "CHORUS 1 FILTER 1", "CHORUS 1 FILTER 2");
pub const FILTERS2: [FilterKnobs<Chorus>; ChorusStage::FILTERS] = chorus_filters!(1, "CHORUS 2 FILTER 1", "CHORUS 2 FILTER 2");
pub const FILTERS3: [FilterKnobs<Chorus>; ChorusStage::FILTERS] = chorus_filters!(2, "CHORUS 3 FILTER 1", "CHORUS 3 FILTER 2");
pub const FILTERS4: [FilterKnobs<Chorus>; ChorusStage::FILTERS] = chorus_filters!(3, "CHORUS 4 FILTER 1", "CHORUS 4 FILTER 2");

const LEVELS: [BandLevels<Chorus>; SPLIT_BANDS] = Chorus::LEVELS;

static FLAT: [Param<Chorus>; 71] = flat(&[&CHORUS1.all(), &CHORUS2.all(), &CHORUS3.all(), &CHORUS4.all(), &LEVELS[0].all(), &LEVELS[1].all(), &LEVELS[2].all(), &LEVELS[3].all(), &Chorus::CROSSOVERS, &FILTERS1[0].all(), &FILTERS1[1].all(), &FILTERS2[0].all(), &FILTERS2[1].all(), &FILTERS3[0].all(), &FILTERS3[1].all(), &FILTERS4[0].all(), &FILTERS4[1].all()]);
pub static PARAMS: &[Param<Chorus>] = &FLAT;
