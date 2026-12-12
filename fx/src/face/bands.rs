use super::*;
use crate::params::bands::{Bands, Stage};

pub(super) fn beyond<S: Stage, const N: usize>(p: &Bands<S>) -> bool {
    p.count() <= N
}

pub(super) const fn slope<S: Stage>() -> Cell<Bands<S>> {
    desc(held(unless(wide(switch(1, 4, FreakSlope::LABELS, "BANDS", "SLOPE", choose!(FreakSlope::ALL, slope)), 2), beyond::<S, 1>)), "Crossover slope in dB/octave, or linear phase with about 9 ms latency")
}

pub(super) const fn wet<S: Stage, const N: usize>() -> Cell<Bands<S>> {
    desc(unless(wide(value(Rise, 7, 2, "WET", Bands::<S>::LEVELS[N].wet, Percent), 2), beyond::<S, N>), "The band's share of the row's wet")
}
