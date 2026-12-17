use super::*;
use super::bands::{beyond, slope, wet};
use crate::params::{Florus, FlorusStage};
use sdk::face::four_by_two;

fn beyond_band<const N: usize>(p: &Florus) -> bool {
    beyond::<FlorusStage, N>(p)
}

macro_rules! band_view {
    ($n:literal, $florus:expr) => {
        viewed(
            four_by_two([
                desc(unless(value(Rise, 0, 0, "RATE", $florus.rate, LfoHertz), beyond_band::<$n>), "How fast the delay sweeps"),
                desc(unless(value(Rise, 0, 0, "DEPTH", $florus.depth, Percent), beyond_band::<$n>), "How far the delay sweeps around CENTER; full swings it from the shortest delay to twice CENTER"),
                desc(unless(value(Rise, 0, 0, "CENTER", $florus.center, Millis), beyond_band::<$n>), "The delay the sweep moves around, 0.1 to 50 ms; short flanges, long choruses"),
                desc(unless(value(Rise, 0, 0, "SPREAD", $florus.spread, Spread), beyond_band::<$n>), "How far the right side's sweep runs ahead of the left, up to half a cycle"),
                desc(unless(value(Centre, 0, 0, "FEEDBACK", $florus.feedback, SignedPercent), beyond_band::<$n>), "Feeds the delay back into itself; zero is chorus, up rings like a flanger, negative sounds hollow"),
                desc(unless(value(Rise, 0, 0, "HIGH CUT", $florus.high_cut, Hertz), beyond_band::<$n>), "Darkens the delay line, so the swept copy and every pass of its feedback"),
                wet::<FlorusStage, $n>(),
                slope::<FlorusStage>(),
            ]),
            $n,
        )
    };
}

static FLORUS1: [Cell<Florus>; 8] = band_view!(0, params::florus::FLORUS1);

static FLORUS2: [Cell<Florus>; 8] = band_view!(1, params::florus::FLORUS2);

static FLORUS3: [Cell<Florus>; 8] = band_view!(2, params::florus::FLORUS3);

static FLORUS4: [Cell<Florus>; 8] = band_view!(3, params::florus::FLORUS4);

pub(crate) static CELLS: [Cell<Florus>; 32] = flat(&[&FLORUS1, &FLORUS2, &FLORUS3, &FLORUS4]);
