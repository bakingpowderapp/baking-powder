use super::*;
use crate::params::FlangerN;

pub(crate) const CELLS: [Cell<FlangerN>; 8] = sdk::face::three_by_two(flat(&[
    &rate(desc(value(Rise, 0, 0, "RATE", params::flanger_n::RATE, LfoHertz), "How fast the delay sweeps while sync is off"), flag!(sync), choose!(&Division::ALL, division)),
    &[
        desc(value(Rise, 0, 0, "DEPTH", params::flanger_n::DEPTH, Percent), "How far the delay sweeps around CENTER; full swings it from the shortest delay to twice CENTER"),
        desc(value(Rise, 0, 0, "CENTER", params::flanger_n::CENTER, Millis), "The delay the sweep moves around"),
        desc(value(Rise, 0, 0, "SPREAD", params::flanger_n::SPREAD, Spread), "How far the right side's sweep runs ahead of the left, up to half a cycle"),
        desc(value(Centre, 0, 0, "FEEDBACK", params::flanger_n::FEEDBACK, SignedPercent), "Feeds the delay back into itself; negative sounds hollow"),
        desc(value(Rise, 0, 0, "HIGH CUT", params::flanger_n::HIGH_CUT, Hertz), "Darkens the delay line, so the swept copy and every pass of its feedback"),
    ],
]));
