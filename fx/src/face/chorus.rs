use super::*;
use super::bands::{beyond, slope, wet};

fn beyond_band<const N: usize>(p: &Chorus) -> bool {
    beyond::<ChorusStage, N>(p)
}

fn synced<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.sync
}

fn unsynced<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.sync
}

fn spatial<const N: usize>(p: &Chorus) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.mode == ChorusMode::Spatial
}

fn unfar<const N: usize>(p: &Chorus) -> bool {
    spatial::<N>(p) || p.bands[N].stage.far_center_ms <= 0.0
}

macro_rules! band_view {
    ($n:literal, $band:literal, $filter_band:literal, $chorus:expr) => {
        viewed(
            [
                title(0, 0, "MODE"),
                desc(unless(pick(1, 0, 2, $band, "MODE", choose!(ChorusMode::ALL, bands[$n].stage.mode), ChorusMode::LABELS), beyond_band::<$n>), "Chorus mode"),
                title(0, 4, "CROSSOVER"),
                slope::<ChorusStage>(),
                title(0, 7, "LFO"),
                desc(unless(pick(1, 7, 3, $band, "DIVISION", choose!(&Division::ALL, bands[$n].stage.division), DIVISIONS), unsynced::<$n>), "Synced LFO division"),
                desc(unless(wide(value(Rise, 1, 7, "RATE", $chorus.rate, LfoHertz), 3), synced::<$n>), "LFO rate"),
                desc(unless(toggle(1, 10, "SYNC", $band, "SYNC", flag!(bands[$n].stage.sync)), beyond_band::<$n>), "Use tempo division instead of RATE"),
                desc(unless(wide(value(Rise, 1, 11, "PHASE", $chorus.phase, Degrees), 2), beyond_band::<$n>), "LFO phase at playback start"),
                title(2, 0, "STEREO"),
                desc(unless(wide(value(Rise, 3, 0, "SPREAD", $chorus.spread, Spread), 3), spatial::<$n>), "Left/right LFO phase offset"),
                desc(unless(wide(value(Rise, 3, 3, "WIDTH", $chorus.width, Percent), 3), beyond_band::<$n>), "Wet width"),
                title(2, 7, "SWEEP"),
                desc(unless(wide(value(Rise, 3, 7, "CENTER", $chorus.center, MillisHundredths), 3), spatial::<$n>), "Modulation center delay"),
                desc(unless(wide(value(Rise, 3, 10, "DEPTH", $chorus.depth, Percent), 3), beyond_band::<$n>), "Delay modulation depth"),
                title(4, 0, "FEEDBACK"),
                desc(unless(wide(value(Rise, 5, 0, "AMOUNT", $chorus.feedback, Percent), 2), spatial::<$n>), "Wet feedback"),
                desc(unless(wide(open(5, 2, "FILTER", $filter_band, "OPEN", Chorus::FILTER_TRAYS[$n][0], Chorus::FILTER_TRAYS[$n].len()), 2), beyond_band::<$n>), "Two filters on the wet; opens them on the screen"),
                title(6, 0, "MIX"),
                desc(unless(wide(value(Centre, 7, 0, "TRIM", $chorus.trim, Decibels), 2), beyond_band::<$n>), "Output gain after dry/wet mix"),
                wet::<ChorusStage, $n>(),
                desc(unless(wide(toggle(7, 4, "CROSSFADE", $band, "CROSSFADE", flag!(bands[$n].stage.crossfade)), 3), beyond_band::<$n>), "Equal-power dry/wet crossfade"),
                title(6, 7, "SECOND TAP"),
                desc(unless(wide(toggle(7, 7, "DUAL", $band, "DUAL", flag!(bands[$n].stage.dual)), 2), beyond_band::<$n>), "Second tap at 1.5x CENTER"),
                desc(unless(wide(value(Rise, 7, 9, "DELAY", $chorus.far_center, MillisHundredths), 2), spatial::<$n>), "Second-tap delay on the same LFO; 0 is off, unused in Ensemble"),
                desc(unless(wide(value(Rise, 7, 11, "PHASE", $chorus.far_phase, Degrees), 2), unfar::<$n>), "Second-tap phase relative to the first"),
            ],
            $n,
        )
    };
}

macro_rules! filters {
    ($n:literal, $first:literal, $second:literal, $params:expr) => {{
        let first: [Cell<Chorus>; 6] = filter_cells!(Chorus::FILTER_TRAYS[$n][0], $first, "the wet", $params[0], bands[$n].stage.filter1);
        let second: [Cell<Chorus>; 6] = filter_cells!(Chorus::FILTER_TRAYS[$n][1], $second, "the wet and feedback", $params[1], bands[$n].stage.filter2);
        flat(&[&first, &second])
    }};
}

static CHORUS1: [Cell<Chorus>; 26] = band_view!(0, "CHORUS 1", "CHORUS 1 FILTER", params::chorus::CHORUS1);

static CHORUS2: [Cell<Chorus>; 26] = band_view!(1, "CHORUS 2", "CHORUS 2 FILTER", params::chorus::CHORUS2);

static CHORUS3: [Cell<Chorus>; 26] = band_view!(2, "CHORUS 3", "CHORUS 3 FILTER", params::chorus::CHORUS3);

static CHORUS4: [Cell<Chorus>; 26] = band_view!(3, "CHORUS 4", "CHORUS 4 FILTER", params::chorus::CHORUS4);

const FILTERS1: [Cell<Chorus>; 12] = viewed(filters!(0, "CHORUS 1 FILTER 1", "CHORUS 1 FILTER 2", params::chorus::FILTERS1), 0);

const FILTERS2: [Cell<Chorus>; 12] = viewed(filters!(1, "CHORUS 2 FILTER 1", "CHORUS 2 FILTER 2", params::chorus::FILTERS2), 1);

const FILTERS3: [Cell<Chorus>; 12] = viewed(filters!(2, "CHORUS 3 FILTER 1", "CHORUS 3 FILTER 2", params::chorus::FILTERS3), 2);

const FILTERS4: [Cell<Chorus>; 12] = viewed(filters!(3, "CHORUS 4 FILTER 1", "CHORUS 4 FILTER 2", params::chorus::FILTERS4), 3);

pub(crate) static CELLS: [Cell<Chorus>; 152] = flat(&[&CHORUS1, &CHORUS2, &CHORUS3, &CHORUS4, &FILTERS1, &FILTERS2, &FILTERS3, &FILTERS4]);
