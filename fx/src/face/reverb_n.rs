use super::*;
use crate::params::{ReverbN, ReverbNTank};
use sdk::face::{Shows, four_by_two, high_cut, low_cut, pair};

pub(crate) const CELLS: [Cell<ReverbN>; 13] = four_by_two(flat(&[
    &[desc(value(Rise, 0, 0, "PRE", params::reverb_n::PRE, MillisWhole), "How long the input waits before it enters the tank")],
    &pair(
        desc(value(Rise, 0, 0, "SIZE", params::reverb_n::SIZE, Times), "Scales every delay in the tank; DECAY keeps its time at any size"),
        Shows::Name,
        desc(switch(0, 0, ReverbNTank::LABELS, "REVERB N", "TANK", choose!(ReverbNTank::ALL, tank)), "PLATE is Dattorro's two cross-fed arms, HALL a 16-line feedback delay network; a change crossfades the two"),
        Shows::Value,
    ),
    &[
        desc(value(Rise, 0, 0, "DECAY", params::reverb_n::DECAY, Seconds), "How long the tail takes to fall 60 dB in the mid band"),
        desc(value(Rise, 0, 0, "DAMP", params::reverb_n::DAMP, HertzOffAt20k), "Highs above this die sooner than DECAY, at this frequency in half of it; off at the top"),
    ],
    &low_cut(desc(value(Rise, 0, 0, "LOW CUT", params::reverb_n::LOW_CUT, HertzOffAt20), "Cuts lows from the tank's input after PRE, at the steepness beneath it; off at the bottom"), choose!(Slope::ALL, low_cut_slope)),
    &high_cut(desc(value(Rise, 0, 0, "HIGH CUT", params::reverb_n::HIGH_CUT, HertzOffAt20k), "Cuts highs from the tank's input after PRE, at the steepness beneath it; off at the top"), choose!(Slope::ALL, high_cut_slope)),
    &pair(
        desc(value(Rise, 0, 0, "DIFFUSE", params::reverb_n::DIFFUSE, Percent), "How densely the echoes smear inside the tank"),
        Shows::Name,
        desc(value(Rise, 0, 0, "MOD", params::reverb_n::MOD, Millis), "How far the tank's delays sway on a slow sine, softening its ringing"),
        Shows::Name,
    ),
    &pair(
        desc(value(Rise, 0, 0, "REVERSE", params::reverb_n::REVERSE, Percent), "How loud the tail plays backwards, swelling into each note over its decay; 0 is off"),
        Shows::Name,
        desc(value(Rise, 0, 0, "FORWARD", params::reverb_n::FORWARD, Percent), "How loud the tail plays after each note; 0 silences it"),
        Shows::Name,
    ),
]));
