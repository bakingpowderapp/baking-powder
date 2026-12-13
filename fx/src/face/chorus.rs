use super::*;
use super::bands::{beyond, slope, wet};
use crate::params::ChorusShape;

fn beyond_band<const N: usize>(p: &Chorus) -> bool {
    beyond::<ChorusStage, N>(p)
}

fn synced<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.sync
}

fn unsynced<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.sync
}

fn not_ensemble<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.mode != ChorusMode::Ensemble
}

fn spatial<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.mode == ChorusMode::Spatial
}

fn farless<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.mode.reaches_far()
}

fn unblended<const N: usize>(p: &Chorus) -> bool {
    not_ensemble::<N>(p) || p.bands[N].stage.dual
}

fn unhurried<const N: usize>(p: &Chorus) -> bool {
    unblended::<N>(p) || p.bands[N].stage.fast_mix <= 0.0
}

fn unfar<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.far_tap()
}

fn far<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.far_tap()
}

fn unpaired<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.paired()
}

fn undual<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.dual_heard()
}

fn unresonant<const N: usize>(p: &Chorus) -> bool {
    !p.bands[N].stage.filter1.resonates()
}

fn unpeaked<const N: usize>(p: &Chorus) -> bool {
    !p.bands[N].stage.filter1.filter().peaked()
}

macro_rules! band_view {
    ($n:literal, $band:literal, $filter_band:literal, $chorus:expr) => {
        viewed(
            [
                title(0, 0, "MODE"),
                desc(unless(pick(1, 0, 4, $band, "MODE", choose!(ChorusMode::ALL, bands[$n].stage.mode), ChorusMode::LABELS), beyond_band::<$n>), "Standard sweeps one tap, Classic on a log curve, Ensemble three, Vintage through a bucket brigade, Spatial the sides in opposite phase"),
                title(0, 4, "CROSSOVER"),
                slope::<ChorusStage>(),
                title(0, 7, "LFO"),
                desc(unless(pick(1, 7, 3, $band, "DIVISION", choose!(&Division::ALL, bands[$n].stage.division), DIVISIONS), unsynced::<$n>), "Synced LFO division"),
                desc(unless(wide(value(Rise, 1, 7, "RATE", $chorus.rate, LfoHertz), 3), synced::<$n>), "LFO rate"),
                desc(unless(toggle(1, 10, "SYNC", $band, "SYNC", flag!(bands[$n].stage.sync)), beyond_band::<$n>), "Use tempo division instead of RATE"),
                desc(unless(wide(value(Rise, 1, 11, "PHASE", $chorus.phase, Degrees), 2), beyond_band::<$n>), "LFO phase at playback start"),
                desc(unless(pick(1, 13, 3, $band, "SHAPE", choose!(ChorusShape::ALL, bands[$n].stage.shape), ChorusShape::LABELS), beyond_band::<$n>), "LFO shape"),
                title(2, 0, "STEREO"),
                desc(unless(wide(value(Rise, 3, 0, "SPREAD", $chorus.spread, Spread), 3), spatial::<$n>), "Left/right LFO phase offset"),
                desc(unless(wide(value(Rise, 3, 3, "WIDTH", $chorus.width, Percent), 3), beyond_band::<$n>), "Wet width"),
                title(2, 7, "SWEEP"),
                desc(unless(wide(value(Rise, 3, 7, "CENTER", $chorus.center, MillisHundredths), 3), spatial::<$n>), "Modulation center delay"),
                desc(unless(wide(value(Rise, 3, 10, "DEPTH", $chorus.depth, Percent), 3), beyond_band::<$n>), "Delay modulation depth"),
                title(2, 13, "COPIES"),
                desc(unless(wide(value(Rise, 3, 13, "LEVEL", $chorus.level, Percent), 3), beyond_band::<$n>), "Level of the swept copies in the wet"),
                title(4, 0, "FEEDBACK"),
                desc(unless(wide(value(Rise, 5, 0, "AMOUNT", $chorus.feedback, Percent), 2), spatial::<$n>), "Wet feedback"),
                desc(unless(wide(open(5, 2, "FILTER", $filter_band, "OPEN", Chorus::FILTER_TRAYS[$n][0], Chorus::FILTER_TRAYS[$n].len()), 2), beyond_band::<$n>), "Filter 1 on the wet, filter 2 on the wet and feedback; opens them on the screen"),
                title(4, 4, "ENSEMBLE"),
                desc(unless(wide(value(Rise, 5, 4, "FAST", $chorus.fast_mix, Percent), 2), unblended::<$n>), "Share of the fast sine in the Ensemble LFO"),
                desc(unless(wide(value(Rise, 5, 6, "RATIO", $chorus.fast_ratio, Times), 2), unhurried::<$n>), "Fast sine rate as a multiple of RATE"),
                desc(unless(wide(value(Rise, 5, 8, "FLOOR", $chorus.fast_floor, LfoHertz), 2), unhurried::<$n>), "Lowest fast sine rate"),
                desc(unless(wide(value(Rise, 5, 10, "SPACING", $chorus.spacing, MillisHundredths), 2), not_ensemble::<$n>), "Delay between the three Ensemble taps"),
                title(4, 12, "DUAL"),
                desc(unless(wide(value(Rise, 5, 12, "RATIO", $chorus.dual_ratio, Times), 2), undual::<$n>), "Second tap delay as a multiple of CENTER"),
                desc(unless(wide(value(Rise, 5, 14, "LAG", $chorus.dual_lag, Degrees), 2), undual::<$n>), "Second tap phase behind the other side's LFO"),
                title(6, 0, "MIX"),
                desc(unless(wide(value(Centre, 7, 0, "TRIM", $chorus.trim, Decibels), 2), beyond_band::<$n>), "Output gain after dry/wet mix"),
                wet::<ChorusStage, $n>(),
                desc(unless(wide(toggle(7, 4, "CROSSFADE", $band, "CROSSFADE", flag!(bands[$n].stage.crossfade)), 3), beyond_band::<$n>), "Equal-power dry/wet crossfade"),
                title(6, 7, "SECOND TAP"),
                desc(unless(wide(toggle(7, 7, "DUAL", $band, "DUAL", flag!(bands[$n].stage.dual)), 2), far::<$n>), "Second tap at RATIO times CENTER"),
                desc(unless(wide(value(Rise, 7, 9, "DELAY", $chorus.far_center, MillisHundredths), 2), farless::<$n>), "Second-tap delay on the same LFO; 0 is off"),
                desc(unless(wide(value(Rise, 7, 11, "PHASE", $chorus.far_phase, Degrees), 2), unfar::<$n>), "Second-tap phase relative to the first"),
                desc(unless(wide(value(Rise, 7, 13, "LEVEL", $chorus.pair_level, Percent), 3), unpaired::<$n>), "Level of each tap when two play"),
            ],
            $n,
        )
    };
}

macro_rules! filters {
    ($n:literal, $first:literal, $second:literal, $params:expr) => {{
        let first: [Cell<Chorus>; 6] = trayed(
            [
                desc(toggle(-1, 0, "ON", $first, "ON", flag!(bands[$n].stage.filter1.on)), "Filter on"),
                desc(switch(-1, 1, Pass::LABELS, $first, "TYPE", choose!(Pass::ALL, bands[$n].stage.filter1.pass)), "Low-pass, high-pass or band-pass"),
                desc(switch(-1, 2, Slope::LABELS, $first, "SLOPE", choose!(Slope::ALL, bands[$n].stage.filter1.slope)), "Slope in dB per octave"),
                desc(wide(value(Rise, -1, 3, "FREQ", $params.first_freq, Hertz), 2), "Cutoff; filters the wet"),
                desc(unless(toggle(-1, 5, "RES", $first, "RESONANT", flag!(bands[$n].stage.filter1.resonant)), unresonant::<$n>), "Resonant cut shaped by Q; needs 12"),
                desc(unless(value(Rise, -1, 6, "Q", $params.first_q, TwoPlaces), unpeaked::<$n>), "Resonance, or band width; 0.71 is flat"),
            ],
            Chorus::FILTER_TRAYS[$n][0],
        );
        let second: [Cell<Chorus>; 4] = trayed(
            [
                desc(toggle(-1, 0, "ON", $second, "ON", flag!(bands[$n].stage.filter2.on)), "Filter on"),
                desc(switch(-1, 1, Pass::LABELS, $second, "TYPE", choose!(Pass::ALL, bands[$n].stage.filter2.pass)), "Low-pass, high-pass or band-pass"),
                desc(switch(-1, 2, Slope::LABELS, $second, "SLOPE", choose!(Slope::ALL, bands[$n].stage.filter2.slope)), "Slope in dB per octave"),
                desc(wide(value(Rise, -1, 3, "FREQ", $params.second_freq, Hertz), 2), "Cutoff; filters the wet and feedback"),
            ],
            Chorus::FILTER_TRAYS[$n][1],
        );
        flat(&[&first, &second])
    }};
}

static CHORUS1: [Cell<Chorus>; 38] = band_view!(0, "CHORUS 1", "CHORUS 1 FILTER", params::chorus::CHORUS1);

static CHORUS2: [Cell<Chorus>; 38] = band_view!(1, "CHORUS 2", "CHORUS 2 FILTER", params::chorus::CHORUS2);

static CHORUS3: [Cell<Chorus>; 38] = band_view!(2, "CHORUS 3", "CHORUS 3 FILTER", params::chorus::CHORUS3);

static CHORUS4: [Cell<Chorus>; 38] = band_view!(3, "CHORUS 4", "CHORUS 4 FILTER", params::chorus::CHORUS4);

const FILTERS1: [Cell<Chorus>; 10] = viewed(filters!(0, "CHORUS 1 FILTER 1", "CHORUS 1 FILTER 2", params::chorus::FILTERS1), 0);

const FILTERS2: [Cell<Chorus>; 10] = viewed(filters!(1, "CHORUS 2 FILTER 1", "CHORUS 2 FILTER 2", params::chorus::FILTERS2), 1);

const FILTERS3: [Cell<Chorus>; 10] = viewed(filters!(2, "CHORUS 3 FILTER 1", "CHORUS 3 FILTER 2", params::chorus::FILTERS3), 2);

const FILTERS4: [Cell<Chorus>; 10] = viewed(filters!(3, "CHORUS 4 FILTER 1", "CHORUS 4 FILTER 2", params::chorus::FILTERS4), 3);

pub(crate) static CELLS: [Cell<Chorus>; 192] = flat(&[&CHORUS1, &CHORUS2, &CHORUS3, &CHORUS4, &FILTERS1, &FILTERS2, &FILTERS3, &FILTERS4]);
