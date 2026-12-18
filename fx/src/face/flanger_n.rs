use super::*;
use crate::params::{FlangerN, ThruZero};
use sdk::face::{four_by_two, high_cut, low_cut};

pub(crate) const CELLS: [Cell<FlangerN>; 12] = four_by_two(flat(&[
    &rate(desc(value(Rise, 0, 0, "RATE", params::flanger_n::RATE, LfoHertz), "How fast the delay sweeps while sync is off"), flag!(sync), choose!(&Division::ALL, division)),
    &[
        desc(value(Rise, 0, 0, "DEPTH", params::flanger_n::DEPTH, Percent), "How far the delay sweeps around CENTER; full swings it from the shortest delay to twice CENTER"),
        desc(value(Rise, 0, 0, "CENTER", params::flanger_n::CENTER, Millis), "The delay the sweep moves around"),
        desc(value(Rise, 0, 0, "SPREAD", params::flanger_n::SPREAD, Spread), "How far the right side's sweep runs ahead of the left, up to half a cycle"),
        desc(value(Centre, 0, 0, "FEEDBACK", params::flanger_n::FEEDBACK, SignedPercent), "Feeds the delay back into itself; negative sounds hollow"),
    ],
    &low_cut(desc(value(Rise, 0, 0, "LOW CUT", params::flanger_n::LOW_CUT, HertzOffAt20), "Keeps lows out of the delay line, so out of the swept copy and its feedback, at the steepness beneath it, and plays them dry at full level; off at the bottom"), choose!(Slope::ALL, low_cut_slope)),
    &high_cut(desc(value(Rise, 0, 0, "HIGH CUT", params::flanger_n::HIGH_CUT, HertzOffAt20k), "Darkens the delay line, so the swept copy and every pass of its feedback, and in THRU ZERO the held dry half too, at the steepness beneath it; off at the top"), choose!(Slope::ALL, high_cut_slope)),
    &[desc(held(pick(0, 0, 1, "FLANGER N", "THRU ZERO", choose!(ThruZero::ALL, thru_zero), ThruZero::LABELS)), "Holds the dry back 15 ms so the sweep passes through it; NOTCH subtracts the swept copy, cancelling where they meet, PEAK adds it")],
]));
