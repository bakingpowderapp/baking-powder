use super::*;
use sdk::face::named;
use crate::params::motion::MotionBand;

const POLARITY_LABELS: [&str; 2] = ["NOTCH", "PEAK"];

fn stage_index(band: &MotionBand) -> f64 {
    STAGES.iter().position(|stages| *stages == band.phaser.stages).unwrap_or(1) as f64
}

fn set_stages(band: &mut MotionBand, v: f64) {
    band.phaser.stages = choice(&STAGES, v);
}

fn beyond<const N: usize>(p: &Motion) -> bool {
    p.count() <= N
}

fn not_in<const N: usize>(p: &Motion, mode: MotionMode) -> bool {
    beyond::<N>(p) || p.bands[N].mode != mode
}

fn not_chorus<const N: usize>(p: &Motion) -> bool {
    not_in::<N>(p, MotionMode::Chorus)
}

fn not_flanger<const N: usize>(p: &Motion) -> bool {
    not_in::<N>(p, MotionMode::Flanger)
}

fn not_phaser<const N: usize>(p: &Motion) -> bool {
    not_in::<N>(p, MotionMode::Phaser)
}

fn unmodulated<const N: usize>(p: &Motion) -> bool {
    beyond::<N>(p) || !p.bands[N].modulating()
}

fn chorus_synced<const N: usize>(p: &Motion) -> bool {
    not_chorus::<N>(p) || p.bands[N].chorus.sync
}

fn chorus_unsynced<const N: usize>(p: &Motion) -> bool {
    not_chorus::<N>(p) || !p.bands[N].chorus.sync
}

fn spatial<const N: usize>(p: &Motion) -> bool {
    not_chorus::<N>(p) || p.bands[N].chorus.mode == ChorusMode::Spatial
}

fn unfar<const N: usize>(p: &Motion) -> bool {
    spatial::<N>(p) || p.bands[N].chorus.far_center_ms <= 0.0
}

fn flanger_synced<const N: usize>(p: &Motion) -> bool {
    not_flanger::<N>(p) || p.bands[N].flanger.sync
}

fn flanger_unsynced<const N: usize>(p: &Motion) -> bool {
    not_flanger::<N>(p) || !p.bands[N].flanger.sync
}

fn standard<const N: usize>(p: &Motion) -> bool {
    not_flanger::<N>(p) || p.bands[N].flanger.mode == FlangerMode::Standard
}

fn phaser_synced<const N: usize>(p: &Motion) -> bool {
    not_phaser::<N>(p) || p.bands[N].phaser.sync
}

fn phaser_unsynced<const N: usize>(p: &Motion) -> bool {
    not_phaser::<N>(p) || !p.bands[N].phaser.sync
}

fn single<const N: usize>(p: &Motion) -> bool {
    not_phaser::<N>(p) || p.bands[N].phaser.routing == Routing::Single
}

fn unclamped<const N: usize>(p: &Motion) -> bool {
    not_phaser::<N>(p) || !p.bands[N].phaser.stage_clamp
}

fn not_vintage<const N: usize>(p: &Motion) -> bool {
    not_phaser::<N>(p) || !p.bands[N].phaser.vintage
}

fn own_title<const N: usize>(p: &Motion) -> &'static str {
    match p.bands[N].mode {
        MotionMode::Chorus => "SECOND TAP",
        MotionMode::Phaser => "STAGES",
        MotionMode::None | MotionMode::Flanger => "",
    }
}

fn second_title<const N: usize>(p: &Motion) -> &'static str {
    match p.bands[N].mode {
        MotionMode::Phaser => "SECOND PHASER",
        MotionMode::None | MotionMode::Chorus | MotionMode::Flanger => "",
    }
}

macro_rules! band_view {
    ($n:literal, $band:literal, $chorus_band:literal, $flanger_band:literal, $phaser_band:literal, $filter_band:literal, $chorus:expr, $flanger:expr, $phaser:expr, $levels:expr) => {
        viewed(
            [
                title(0, 0, "MODE"),
                desc(unless(pick(1, 0, 2, $band, "MODE", choose!(MotionMode::ALL, bands[$n].mode), MotionMode::LABELS), beyond::<$n>), "Modulation in this band: chorus, flanger, phaser or none"),
                desc(unless(pick(1, 2, 2, $chorus_band, "MODE", choose!(ChorusMode::ALL, bands[$n].chorus.mode), ChorusMode::LABELS), not_chorus::<$n>), "Chorus mode"),
                desc(unless(pick(1, 2, 2, $flanger_band, "MODE", choose!(FlangerMode::ALL, bands[$n].flanger.mode), FlangerMode::LABELS), not_flanger::<$n>), "Flanger mode"),
                desc(unless(pick(1, 2, 2, $phaser_band, "ROUTING", choose!(Routing::ALL, bands[$n].phaser.routing), Routing::LABELS), not_phaser::<$n>), "Dual-phaser routing"),
                title(0, 4, "CROSSOVER"),
                desc(held(unless(wide(switch(1, 4, FreakSlope::LABELS, "BANDS", "SLOPE", choose!(FreakSlope::ALL, slope)), 2), beyond::<1>)), "Crossover slope in dB/octave, or linear phase with about 9 ms latency"),
                title(0, 7, "LFO"),
                desc(unless(pick(1, 7, 3, $chorus_band, "DIVISION", choose!(&Division::ALL, bands[$n].chorus.division), DIVISIONS), chorus_unsynced::<$n>), "Synced LFO division"),
                desc(unless(pick(1, 7, 3, $flanger_band, "DIVISION", choose!(&Division::ALL, bands[$n].flanger.division), DIVISIONS), flanger_unsynced::<$n>), "Synced LFO division"),
                desc(unless(pick(1, 7, 3, $phaser_band, "DIVISION", choose!(&Division::ALL, bands[$n].phaser.division), DIVISIONS), phaser_unsynced::<$n>), "Synced LFO division"),
                desc(unless(wide(value(Rise, 1, 7, "RATE", $chorus.rate, LfoHertz), 3), chorus_synced::<$n>), "LFO rate"),
                desc(unless(wide(value(Rise, 1, 7, "RATE", $flanger.rate, LfoHertz), 3), flanger_synced::<$n>), "LFO rate"),
                desc(unless(wide(value(Rise, 1, 7, "RATE", $phaser.rate, LfoHertz), 3), phaser_synced::<$n>), "LFO rate, up to 400 Hz"),
                desc(unless(toggle(1, 10, "SYNC", $chorus_band, "SYNC", flag!(bands[$n].chorus.sync)), not_chorus::<$n>), "Use tempo division instead of RATE"),
                desc(unless(toggle(1, 10, "SYNC", $flanger_band, "SYNC", flag!(bands[$n].flanger.sync)), not_flanger::<$n>), "Use tempo division instead of RATE"),
                desc(unless(toggle(1, 10, "SYNC", $phaser_band, "SYNC", flag!(bands[$n].phaser.sync)), not_phaser::<$n>), "Use tempo division instead of RATE"),
                desc(unless(wide(value(Rise, 1, 11, "PHASE", $chorus.phase, Degrees), 2), not_chorus::<$n>), "LFO phase at playback start"),
                desc(unless(wide(value(Rise, 1, 11, "PHASE", $flanger.phase, Degrees), 2), not_flanger::<$n>), "LFO phase at playback start"),
                desc(unless(wide(value(Rise, 1, 11, "PHASE", $phaser.phase, Degrees), 2), not_phaser::<$n>), "LFO phase at playback start"),
                desc(unless(pick(1, 13, 3, $flanger_band, "SHAPE", choose!(FlangerShape::ALL, bands[$n].flanger.shape), FlangerShape::LABELS), not_flanger::<$n>), "LFO shape"),
                desc(unless(pick(1, 13, 3, $phaser_band, "SHAPE", choose!(PhaserShape::ALL, bands[$n].phaser.shape), PhaserShape::LABELS), not_phaser::<$n>), "LFO shape"),
                title(2, 0, "STEREO"),
                desc(unless(wide(value(Rise, 3, 0, "SPREAD", $chorus.spread, Spread), 3), spatial::<$n>), "Left/right LFO phase offset"),
                desc(unless(wide(value(Rise, 3, 0, "SPREAD", $flanger.spread, Spread), 3), not_flanger::<$n>), "Left/right LFO phase offset"),
                desc(unless(wide(value(Rise, 3, 0, "SPREAD", $phaser.spread, Spread), 3), not_phaser::<$n>), "Left/right LFO phase offset"),
                desc(unless(wide(value(Rise, 3, 3, "WIDTH", $chorus.width, Percent), 3), not_chorus::<$n>), "Wet width"),
                desc(unless(wide(value(Rise, 3, 3, "WIDTH", $flanger.width, Percent), 3), not_flanger::<$n>), "Wet width"),
                desc(unless(wide(value(Rise, 3, 3, "WIDTH", $phaser.width, Percent), 3), not_phaser::<$n>), "Wet width"),
                title(2, 7, "SWEEP"),
                desc(unless(wide(value(Rise, 3, 7, "CENTER", $chorus.center, MillisHundredths), 3), spatial::<$n>), "Modulation center delay"),
                desc(unless(wide(value(Rise, 3, 7, "CENTER", $flanger.center, MillisHundredths), 3), not_flanger::<$n>), "Modulation center delay"),
                desc(unless(wide(value(Rise, 3, 7, "CENTER", $phaser.center, Hertz), 3), not_phaser::<$n>), "Sweep center frequency"),
                desc(unless(wide(value(Rise, 3, 10, "DEPTH", $chorus.depth, Percent), 3), not_chorus::<$n>), "Delay modulation depth"),
                desc(unless(wide(value(Rise, 3, 10, "DEPTH", $flanger.depth, Percent), 3), not_flanger::<$n>), "Delay modulation depth"),
                desc(unless(wide(value(Rise, 3, 10, "DEPTH", $phaser.depth, Octaves), 3), not_phaser::<$n>), "Sweep depth, up to 24 octaves"),
                desc(unless(wide(value(Centre, 3, 13, "RIGHT OFFSET", $phaser.right_offset, Octaves), 3), not_phaser::<$n>), "Right-channel frequency offset in octaves"),
                title(4, 0, "FEEDBACK"),
                desc(unless(wide(value(Rise, 5, 0, "AMOUNT", $chorus.feedback, Percent), 2), spatial::<$n>), "Wet feedback"),
                desc(unless(wide(value(Centre, 5, 0, "AMOUNT", $flanger.feedback, SignedPercent), 2), not_flanger::<$n>), "Feedback; negative inverts polarity"),
                desc(unless(wide(value(Centre, 5, 0, "AMOUNT", $phaser.feedback, SignedPercent), 2), not_phaser::<$n>), "Feedback, either polarity"),
                desc(unless(wide(open(5, 2, "FILTER", $filter_band, "OPEN", Motion::FILTER_TRAYS[$n][0], Motion::FILTER_TRAYS[$n].len()), 2), not_chorus::<$n>), "Two filters on the wet; opens them on the screen"),
                desc(unless(wide(toggle(5, 2, "VINTAGE", $phaser_band, "VINTAGE", flag!(bands[$n].phaser.vintage)), 2), not_phaser::<$n>), "Vintage feedback coloration"),
                desc(unless(wide(value(Rise, 5, 4, "DRIVE", $phaser.drive, Times), 2), not_vintage::<$n>), "Vintage feedback saturation"),
                desc(unless(wide(value(Rise, 5, 6, "LOW CUT", $phaser.low_cut, Hertz), 2), not_phaser::<$n>), "Low cut in the feedback"),
                desc(unless(wide(value(Rise, 5, 8, "HIGH CUT", $phaser.high_cut, HertzOffAt20k), 2), not_phaser::<$n>), "High cut in the feedback; off at the top"),
                named(title(4, 10, ""), second_title::<$n>),
                desc(unless(wide(value(Rise, 5, 10, "RATE RATIO", $phaser.rate_ratio, Times), 3), single::<$n>), "Second-phaser rate multiplier"),
                desc(unless(wide(value(Centre, 5, 13, "STAGE OFFSET", $phaser.stage_offset, SignedInteger), 3), single::<$n>), "Second-phaser stage offset"),
                title(6, 0, "MIX"),
                desc(unless(wide(value(Centre, 7, 0, "TRIM", $chorus.trim, Decibels), 2), not_chorus::<$n>), "Output gain after dry/wet mix"),
                desc(unless(wide(value(Rise, 7, 0, "DRY", $flanger.dry, Percent), 2), not_flanger::<$n>), "Dry kept as WET rises; 0 crossfades, 100% keeps full dry"),
                desc(unless(wide(value(Rise, 7, 0, "DRY", $phaser.dry, Percent), 2), not_phaser::<$n>), "Dry kept as WET rises; 0 crossfades, 100% keeps full dry"),
                desc(inert(unless(wide(value(Rise, 7, 2, "WET", $levels.wet, Percent), 2), beyond::<$n>), unmodulated::<$n>), "The band's share of the row's wet"),
                desc(unless(wide(toggle(7, 4, "CROSSFADE", $chorus_band, "CROSSFADE", flag!(bands[$n].chorus.crossfade)), 3), not_chorus::<$n>), "Equal-power dry/wet crossfade"),
                desc(unless(wide(switch(7, 4, &POLARITY_LABELS, $flanger_band, "POLARITY", flag!(bands[$n].flanger.peak)), 3), standard::<$n>), "PEAK adds wet; NOTCH subtracts it"),
                desc(unless(wide(value(Rise, 7, 4, "BLEND", $phaser.blend, Percent), 3), not_phaser::<$n>), "Swept signal against the input; 50% is equal parts"),
                named(title(6, 7, ""), own_title::<$n>),
                desc(unless(pick(7, 7, 2, $phaser_band, "STAGES", field!(|p| stage_index(&p.bands[$n]), |p, v| set_stages(&mut p.bands[$n], v)), &STAGE_LABELS), not_phaser::<$n>), "Phaser stage count"),
                desc(unless(wide(toggle(7, 7, "DUAL", $chorus_band, "DUAL", flag!(bands[$n].chorus.dual)), 2), not_chorus::<$n>), "Second tap at 1.5x CENTER"),
                desc(unless(wide(value(Rise, 7, 9, "SPACING", $phaser.stage_spread, Octaves), 2), not_phaser::<$n>), "Stage spacing in octaves around CENTER; 0 aligns stages"),
                desc(unless(wide(value(Rise, 7, 9, "DELAY", $chorus.far_center, MillisHundredths), 2), spatial::<$n>), "Second-tap delay on the same LFO; 0 is off, unused in Ensemble"),
                desc(unless(wide(toggle(7, 11, "CLAMP", $phaser_band, "STAGE CLAMP", flag!(bands[$n].phaser.stage_clamp)), 2), not_phaser::<$n>), "Clamp each stage between FLOOR and 18 kHz, not just the center"),
                desc(unless(wide(value(Rise, 7, 11, "PHASE", $chorus.far_phase, Degrees), 2), unfar::<$n>), "Second-tap phase relative to the first"),
                desc(unless(wide(value(Rise, 7, 13, "FLOOR", $phaser.sweep_floor, Hertz), 2), unclamped::<$n>), "Stage frequency floor under CLAMP, 1-20 Hz"),
            ],
            $n,
        )
    };
}

macro_rules! filters {
    ($n:literal, $first:literal, $second:literal, $params:expr) => {{
        let first: [Cell<Motion>; 6] = filter_cells!(Motion::FILTER_TRAYS[$n][0], $first, "the wet", $params[0], bands[$n].chorus.filter1);
        let second: [Cell<Motion>; 6] = filter_cells!(Motion::FILTER_TRAYS[$n][1], $second, "the wet and feedback", $params[1], bands[$n].chorus.filter2);
        flat(&[&first, &second])
    }};
}

static MOTION1: [Cell<Motion>; 65] = band_view!(0, "BAND 1", "CHORUS 1", "FLANGER 1", "PHASER 1", "CHORUS 1 FILTER", params::motion::CHORUS1, params::motion::FLANGER1, params::motion::PHASER1, params::motion::BAND1);

static MOTION2: [Cell<Motion>; 65] = band_view!(1, "BAND 2", "CHORUS 2", "FLANGER 2", "PHASER 2", "CHORUS 2 FILTER", params::motion::CHORUS2, params::motion::FLANGER2, params::motion::PHASER2, params::motion::BAND2);

static MOTION3: [Cell<Motion>; 65] = band_view!(2, "BAND 3", "CHORUS 3", "FLANGER 3", "PHASER 3", "CHORUS 3 FILTER", params::motion::CHORUS3, params::motion::FLANGER3, params::motion::PHASER3, params::motion::BAND3);

static MOTION4: [Cell<Motion>; 65] = band_view!(3, "BAND 4", "CHORUS 4", "FLANGER 4", "PHASER 4", "CHORUS 4 FILTER", params::motion::CHORUS4, params::motion::FLANGER4, params::motion::PHASER4, params::motion::BAND4);

const MOTION_FILTERS1: [Cell<Motion>; 12] = viewed(filters!(0, "CHORUS 1 FILTER 1", "CHORUS 1 FILTER 2", params::motion::FILTERS1), 0);

const MOTION_FILTERS2: [Cell<Motion>; 12] = viewed(filters!(1, "CHORUS 2 FILTER 1", "CHORUS 2 FILTER 2", params::motion::FILTERS2), 1);

const MOTION_FILTERS3: [Cell<Motion>; 12] = viewed(filters!(2, "CHORUS 3 FILTER 1", "CHORUS 3 FILTER 2", params::motion::FILTERS3), 2);

const MOTION_FILTERS4: [Cell<Motion>; 12] = viewed(filters!(3, "CHORUS 4 FILTER 1", "CHORUS 4 FILTER 2", params::motion::FILTERS4), 3);

pub(crate) static CELLS: [Cell<Motion>; 308] = flat(&[&MOTION1, &MOTION2, &MOTION3, &MOTION4, &MOTION_FILTERS1, &MOTION_FILTERS2, &MOTION_FILTERS3, &MOTION_FILTERS4]);
