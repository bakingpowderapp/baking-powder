use super::*;
use super::bands::{beyond, slope, wet};

fn beyond_band<const N: usize>(p: &Flanger) -> bool {
    beyond::<FlangerStage, N>(p)
}

fn synced<const N: usize>(p: &Flanger) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.sync
}

fn unsynced<const N: usize>(p: &Flanger) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.sync
}

macro_rules! band_view {
    ($n:literal, $band:literal, $flanger:expr) => {
        viewed(
            [
                title(0, 4, "CROSSOVER"),
                slope::<FlangerStage>(),
                title(0, 7, "LFO"),
                desc(unless(pick(1, 7, 3, $band, "DIVISION", choose!(&Division::ALL, bands[$n].stage.division), DIVISIONS), unsynced::<$n>), "Synced LFO division"),
                desc(unless(wide(value(Rise, 1, 7, "RATE", $flanger.rate, LfoHertz), 3), synced::<$n>), "LFO rate"),
                desc(unless(toggle(1, 10, "SYNC", $band, "SYNC", flag!(bands[$n].stage.sync)), beyond_band::<$n>), "Use tempo division instead of RATE"),
                desc(unless(wide(value(Rise, 1, 11, "PHASE", $flanger.phase, Degrees), 2), beyond_band::<$n>), "LFO phase at playback start"),
                desc(unless(pick(1, 13, 3, $band, "SHAPE", choose!(FlangerShape::ALL, bands[$n].stage.shape), FlangerShape::LABELS), beyond_band::<$n>), "LFO shape"),
                title(2, 0, "STEREO"),
                desc(unless(wide(value(Rise, 3, 0, "SPREAD", $flanger.spread, Spread), 3), beyond_band::<$n>), "Left/right LFO phase offset"),
                desc(unless(wide(value(Rise, 3, 3, "WIDTH", $flanger.width, Percent), 3), beyond_band::<$n>), "Wet width"),
                title(2, 7, "SWEEP"),
                desc(unless(wide(value(Rise, 3, 7, "CENTER", $flanger.center, MillisHundredths), 3), beyond_band::<$n>), "Modulation center delay"),
                desc(unless(wide(value(Rise, 3, 10, "DEPTH", $flanger.depth, Percent), 3), beyond_band::<$n>), "Delay modulation depth"),
                title(4, 0, "FEEDBACK"),
                desc(unless(wide(value(Centre, 5, 0, "AMOUNT", $flanger.feedback, SignedPercent), 2), beyond_band::<$n>), "Feedback; negative inverts polarity"),
                desc(unless(wide(value(Rise, 5, 2, "LOW CUT", $flanger.low_cut, Hertz), 2), beyond_band::<$n>), "Low cut in the feedback"),
                desc(unless(wide(value(Rise, 5, 4, "HIGH CUT", $flanger.high_cut, Hertz), 2), beyond_band::<$n>), "High cut in the feedback"),
                title(6, 2, "MIX"),
                wet::<FlangerStage, $n>(),
            ],
            $n,
        )
    };
}

static FLANGER1: [Cell<Flanger>; 20] = band_view!(0, "FLANGER 1", params::flanger::FLANGER1);

static FLANGER2: [Cell<Flanger>; 20] = band_view!(1, "FLANGER 2", params::flanger::FLANGER2);

static FLANGER3: [Cell<Flanger>; 20] = band_view!(2, "FLANGER 3", params::flanger::FLANGER3);

static FLANGER4: [Cell<Flanger>; 20] = band_view!(3, "FLANGER 4", params::flanger::FLANGER4);

pub(crate) static CELLS: [Cell<Flanger>; 80] = flat(&[&FLANGER1, &FLANGER2, &FLANGER3, &FLANGER4]);
