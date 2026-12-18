use super::*;
use crate::params::ChorusN;

pub(crate) const CELLS: [Cell<ChorusN>; 8] = sdk::face::three_by_two(flat(&[
    &rate(desc(value(Rise, 0, 0, "RATE", params::chorus_n::RATE, LfoHertz), "How fast the delay sweeps while sync is off"), flag!(sync), choose!(&Division::ALL, division)),
    &[
        desc(value(Rise, 0, 0, "DEPTH", params::chorus_n::DEPTH, Percent), "How far the delay sweeps around CENTER; full swings it from the shortest delay to twice CENTER"),
        desc(value(Rise, 0, 0, "CENTER", params::chorus_n::CENTER, Millis), "The delay the sweep moves around"),
        desc(value(Rise, 0, 0, "SPREAD", params::chorus_n::SPREAD, Spread), "How far the right side's sweep runs ahead of the left, up to half a cycle; none sweeps both together"),
        desc(value(Rise, 0, 0, "LOW CUT", params::chorus_n::LOW_CUT, Hertz), "Cuts lows from the swept copy, 12 dB per octave"),
        desc(value(Rise, 0, 0, "HIGH CUT", params::chorus_n::HIGH_CUT, Hertz), "Cuts highs from the swept copy, 12 dB per octave, as an analogue delay line darkens it"),
    ],
]));
