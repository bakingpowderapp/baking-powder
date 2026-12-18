use super::*;
use sdk::dsp::filter::Filter;
use super::bands::{BandLevels, Bands, stage};

choice!(pub ChorusMode { Standard = "Standard" / "standard", Ensemble = "Ensemble" / "ensemble", Classic = "Classic" / "classic", Vintage = "Vintage" / "vintage", Spatial = "Spatial" / "spatial" });

choice!(pub ChorusShape { Triangle = "Triangle" / "triangle", Sine = "Sine" / "sine" });

impl ChorusMode {
    pub fn reaches_far(self) -> bool {
        !matches!(self, ChorusMode::Ensemble | ChorusMode::Spatial)
    }
}

params!(WetFilter {
    flag on = false, "on";
    choice pass: Pass = Pass::High, "type";
    choice slope: Slope = Slope::Twelve, "slopeDb";
    number hz = 80.0, "cutoffHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    flag resonant = true, "resonant";
    number q = Filter::FLAT_Q, "q", Filter::MIN_Q..=Filter::MAX_Q;
});

params!(LineFilter {
    flag on = true, "on";
    choice pass: Pass = Pass::Low, "type";
    choice slope: Slope = Slope::Six, "slopeDb";
    number hz = 16_000.0, "cutoffHz", Filter::MIN_HZ..=Filter::MAX_HZ;
});

impl WetFilter {
    pub fn resonates(&self) -> bool {
        self.pass != Pass::Band && self.slope == Slope::Twelve
    }

    pub fn filter(&self) -> Filter {
        Filter { on: self.on, pass: self.pass, slope: self.slope, hz: self.hz, resonant: self.resonant && self.resonates(), q: self.q }
    }
}

impl LineFilter {
    pub fn filter(&self) -> Filter {
        Filter { on: self.on, pass: self.pass, slope: self.slope, hz: self.hz, ..Filter::DEFAULT }
    }
}

params!(ChorusStage {
    pick mode: ChorusMode = ChorusMode::Standard, "mode";
    choice shape: ChorusShape = ChorusShape::Triangle, "shape";
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.5, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=ChorusStage::MAX_DEPTH;
    number center_ms = 11.0, "centerMs", 1.0..=40.0;
    number far_center_ms = 0.0, "farCenterMs", 0.0..=ChorusStage::MAX_FAR_CENTER_MS;
    number far_phase = 0.5, "farPhase", 0.0..=1.0;
    number pair_level = 0.74, "pairLevel", 0.0..=ChorusStage::MAX_PAIR_LEVEL;
    number dual_ratio = 1.5, "dualRatio", ChorusStage::MIN_DUAL_RATIO..=ChorusStage::MAX_DUAL_RATIO;
    number dual_lag = 0.13, "dualLag", 0.0..=1.0;
    number spread = 1.0, "spread", 0.0..=1.0;
    number start_phase = 0.0, "startPhase", 0.0..=1.0;
    number fast_mix = 0.3, "fastMix", 0.0..=1.0;
    number fast_ratio = 10.0, "fastRatio", ChorusStage::MIN_FAST_RATIO..=ChorusStage::MAX_FAST_RATIO;
    number fast_floor_hz = 6.0, "fastFloorHz", 0.0..=ChorusStage::MAX_FAST_FLOOR_HZ;
    number spacing_ms = 3.0, "spacingMs", 0.0..=ChorusStage::MAX_SPACING_MS;
    number feedback = 0.0, "feedback", 0.0..=1.0;
    nested filter1: WetFilter = WetFilter::DEFAULT, "filter1";
    nested filter2: LineFilter = LineFilter::DEFAULT, "filter2";
    number width = 1.0, "width", 0.0..=1.5;
    number level = 0.85, "level", 0.0..=ChorusStage::MAX_LEVEL;
    number trim_db = 0.0, "trimDb", -24.0..=24.0;
    flag crossfade = false, "crossfade";
    flag dual = false, "dual";
});

impl ChorusStage {
    pub const MAX_DEPTH: f64 = 5.0;
    pub const MAX_FAR_CENTER_MS: f64 = 75.0;
    pub const MAX_LEVEL: f64 = 1.2;
    pub const MAX_PAIR_LEVEL: f64 = 0.74;
    pub const MIN_DUAL_RATIO: f64 = 1.0;
    pub const MAX_DUAL_RATIO: f64 = 3.0;
    pub const MIN_FAST_RATIO: f64 = 1.0;
    pub const MAX_FAST_RATIO: f64 = 20.0;
    pub const MAX_FAST_FLOOR_HZ: f64 = 20.0;
    pub const MAX_SPACING_MS: f64 = 5.0;
    pub const FILTERS: usize = 2;

    pub fn filters(&self) -> [Filter; ChorusStage::FILTERS] {
        [self.filter1.filter(), self.filter2.filter()]
    }

    pub fn far_tap(&self) -> bool {
        self.mode.reaches_far() && self.far_center_ms > 0.0
    }

    pub fn paired(&self) -> bool {
        self.dual || self.far_tap()
    }

    pub fn dual_heard(&self) -> bool {
        self.dual && !self.far_tap()
    }
}

fn describe(key: &str) -> Option<&'static str> {
    Some(match key {
        "filter1.on" | "filter2.on" => "filter on",
        "filter1.type" => "low-pass, high-pass or band-pass",
        "filter2.type" => "low-pass, high-pass or band-pass, never resonant; band-pass at q 0.71",
        "filter1.slopeDb" | "filter2.slopeDb" => "slope in dB per octave",
        "filter1.cutoffHz" => "cutoff; filters the wet",
        "filter1.resonant" => "resonant cut shaped by q; needs slopeDb 12",
        "filter1.q" => "resonance, or band width; 0.71 is flat",
        "filter2.cutoffHz" => "cutoff; filters the wet and feedback",
        "mode" => "chorus mode: standard sweeps one tap, classic sweeps it on a log curve, ensemble sweeps three taps spacingMs apart, vintage sweeps one through a bucket-brigade compander and a 6.6 kHz low-pass, spatial sweeps a 10 ms tap in opposite phase on each side into the sides only, high-passed at 80 Hz, without feedback",
        "shape" => "LFO shape",
        "depth" => "delay modulation depth",
        "centerMs" => "modulation centre delay; spatial holds 10 ms",
        "farCenterMs" => "second tap delay on the same LFO; 0 is off, unused in ensemble and spatial",
        "farPhase" => "far tap phase relative to the first",
        "pairLevel" => "level of each tap when two play, with dual or a far tap",
        "dualRatio" => "dual's second tap delay as a multiple of centerMs",
        "dualLag" => "dual's second tap phase behind the other side's LFO, in turns",
        "fastMix" => "ensemble only: share of the fast sine in its LFO",
        "fastRatio" => "ensemble only: fast sine rate as a multiple of rateHz",
        "fastFloorHz" => "ensemble only: lowest fast sine rate",
        "spacingMs" => "ensemble only: delay between its three taps",
        "feedback" => "wet feedback; none in spatial",
        "level" => "level of the swept copies in the wet",
        "trimDb" => "gain after the chorus mix",
        "crossfade" => "equal-power dry/wet crossfade",
        "dual" => "second tap at dualRatio times the centre delay; a far tap takes its place in standard, classic and vintage",
        _ => return None,
    })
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

    fn filter(&self, unit: usize) -> Filter {
        self.bands[unit / ChorusStage::FILTERS % SPLIT_BANDS].stage.filters()[unit % ChorusStage::FILTERS]
    }

    fn set_filter(&mut self, unit: usize, filter: Filter) {
        let stage = &mut self.bands[unit / ChorusStage::FILTERS % SPLIT_BANDS].stage;
        if unit.is_multiple_of(ChorusStage::FILTERS) {
            stage.filter1 = WetFilter { on: filter.on, pass: filter.pass, slope: filter.slope, hz: filter.hz, q: filter.q, ..stage.filter1 };
        } else {
            stage.filter2 = LineFilter { on: filter.on, pass: filter.pass, slope: filter.slope, hz: filter.hz };
        }
    }
}

bank!(pub ChorusKnobs: Chorus { rate, depth, center, far_center, far_phase, pair_level, dual_ratio, dual_lag, spread, phase, fast_mix, fast_ratio, fast_floor, spacing, feedback, width, level, trim });

macro_rules! chorus_band {
    ($n:expr, $band:literal) => {
        ChorusKnobs {
            rate: Param::new($band, "RATE", field!(bands[$n].stage.rate_hz), RATE_HZ),
            depth: Param::new($band, "DEPTH", field!(|p: &Chorus| p.bands[$n].stage.depth, |p: &mut Chorus, v| p.bands[$n].stage.depth = v), linear(0.0, ChorusStage::MAX_DEPTH)),
            center: Param::new($band, "CENTER", field!(bands[$n].stage.center_ms), log(1.0, 40.0)),
            far_center: Param::new($band, "FAR CENTER", field!(bands[$n].stage.far_center_ms), skewed(0.0, ChorusStage::MAX_FAR_CENTER_MS, 2.0)),
            far_phase: Param::new($band, "FAR PHASE", field!(bands[$n].stage.far_phase), UNIT),
            pair_level: Param::new($band, "PAIR LEVEL", field!(bands[$n].stage.pair_level), linear(0.0, ChorusStage::MAX_PAIR_LEVEL)),
            dual_ratio: Param::new($band, "DUAL RATIO", field!(bands[$n].stage.dual_ratio), linear(ChorusStage::MIN_DUAL_RATIO, ChorusStage::MAX_DUAL_RATIO)),
            dual_lag: Param::new($band, "DUAL LAG", field!(bands[$n].stage.dual_lag), UNIT),
            spread: Param::new($band, "SPREAD", field!(bands[$n].stage.spread), UNIT),
            phase: Param::new($band, "PHASE", field!(bands[$n].stage.start_phase), UNIT),
            fast_mix: Param::new($band, "FAST", field!(bands[$n].stage.fast_mix), UNIT),
            fast_ratio: Param::new($band, "FAST RATIO", field!(bands[$n].stage.fast_ratio), linear(ChorusStage::MIN_FAST_RATIO, ChorusStage::MAX_FAST_RATIO)),
            fast_floor: Param::new($band, "FAST FLOOR", field!(bands[$n].stage.fast_floor_hz), linear(0.0, ChorusStage::MAX_FAST_FLOOR_HZ)),
            spacing: Param::new($band, "SPACING", field!(bands[$n].stage.spacing_ms), linear(0.0, ChorusStage::MAX_SPACING_MS)),
            feedback: Param::new($band, "FEEDBACK", field!(bands[$n].stage.feedback), UNIT),
            width: Param::new($band, "WIDTH", field!(bands[$n].stage.width), linear(0.0, 1.5)),
            level: Param::new($band, "LEVEL", field!(bands[$n].stage.level), linear(0.0, ChorusStage::MAX_LEVEL)),
            trim: Param::new($band, "TRIM", field!(bands[$n].stage.trim_db), linear(-24.0, 24.0)),
        }
    };
}

bank!(pub ChorusFilters: Chorus { first_freq, first_q, second_freq });

macro_rules! chorus_filters {
    ($n:expr, $first:literal, $second:literal) => {
        ChorusFilters {
            first_freq: Param::new($first, "FREQ", field!(bands[$n].stage.filter1.hz), log(Filter::MIN_HZ, Filter::MAX_HZ)),
            first_q: Param::new($first, "Q", field!(bands[$n].stage.filter1.q), log(Filter::MIN_Q, Filter::MAX_Q)),
            second_freq: Param::new($second, "FREQ", field!(bands[$n].stage.filter2.hz), log(Filter::MIN_HZ, Filter::MAX_HZ)),
        }
    };
}

pub const CHORUS1: ChorusKnobs = chorus_band!(0, "CHORUS 1");
pub const CHORUS2: ChorusKnobs = chorus_band!(1, "CHORUS 2");
pub const CHORUS3: ChorusKnobs = chorus_band!(2, "CHORUS 3");
pub const CHORUS4: ChorusKnobs = chorus_band!(3, "CHORUS 4");
pub const FILTERS1: ChorusFilters = chorus_filters!(0, "CHORUS 1 FILTER 1", "CHORUS 1 FILTER 2");
pub const FILTERS2: ChorusFilters = chorus_filters!(1, "CHORUS 2 FILTER 1", "CHORUS 2 FILTER 2");
pub const FILTERS3: ChorusFilters = chorus_filters!(2, "CHORUS 3 FILTER 1", "CHORUS 3 FILTER 2");
pub const FILTERS4: ChorusFilters = chorus_filters!(3, "CHORUS 4 FILTER 1", "CHORUS 4 FILTER 2");

const LEVELS: [BandLevels<Chorus>; SPLIT_BANDS] = Chorus::LEVELS;

static FLAT: [Param<Chorus>; 99] = flat(&[&CHORUS1.all(), &CHORUS2.all(), &CHORUS3.all(), &CHORUS4.all(), &LEVELS[0].all(), &LEVELS[1].all(), &LEVELS[2].all(), &LEVELS[3].all(), &Chorus::CROSSOVERS, &FILTERS1.all(), &FILTERS2.all(), &FILTERS3.all(), &FILTERS4.all()]);
pub static PARAMS: &[Param<Chorus>] = &FLAT;
