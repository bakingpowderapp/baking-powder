use super::*;
use crate::params::Filter;
use sdk::face::{four_by_two, high_cut, low_cut};

pub(crate) const CELLS: [Cell<Filter>; 4] = four_by_two(flat(&[
    &low_cut(desc(value(Rise, 0, 0, "LOW CUT", params::filter::LOW_CUT, HertzOffAt20), "Cuts lows below this frequency from the whole sound, at the steepness beneath it; off at the bottom"), choose!(Slope::ALL, low_cut_slope)),
    &high_cut(desc(value(Rise, 0, 0, "HIGH CUT", params::filter::HIGH_CUT, HertzOffAt20k), "Cuts highs above this frequency from the whole sound, at the steepness beneath it; off at the top"), choose!(Slope::ALL, high_cut_slope)),
]));
