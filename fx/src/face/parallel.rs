use super::*;
use super::bands::{beyond, slope, wet};
use crate::params::{Chain, Parallel};

macro_rules! band_view {
    ($n:literal) => {
        viewed(
            [
                title(0, 0, "LEVEL"),
                desc(unless(wide(value(Centre, 1, 0, "INPUT", Parallel::LEVELS[$n].input, Decibels), 2), beyond::<Chain, $n>), "Gain into the band's chain"),
                desc(unless(wide(value(Rise, 1, 2, "OUTPUT", Parallel::LEVELS[$n].output, Decibels), 2), beyond::<Chain, $n>), "Gain out of the band's chain"),
                title(0, 4, "CROSSOVER"),
                slope::<Chain>(),
                title(6, 2, "MIX"),
                wet::<Chain, $n>(),
            ],
            $n,
        )
    };
}

static BAND1: [Cell<Parallel>; 7] = band_view!(0);

static BAND2: [Cell<Parallel>; 7] = band_view!(1);

static BAND3: [Cell<Parallel>; 7] = band_view!(2);

static BAND4: [Cell<Parallel>; 7] = band_view!(3);

pub(crate) static CELLS: [Cell<Parallel>; 28] = flat(&[&BAND1, &BAND2, &BAND3, &BAND4]);
