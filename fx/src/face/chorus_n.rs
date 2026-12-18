use super::*;
use crate::params::{ChorusN, ChorusNShape};
use sdk::face::{Shows, blank, counted, four_by_two, high_cut, low_cut, pair, printed};

const SHAPES: [&str; ChorusNShape::ALL.len()] = ["TRI", "SINE", "SAW", "RAMP", "SQUARE", "HALF SN", "FULL SN", "SN PULS", "PARAB", "TRAPEZ", "DBL SAW", "STAIR", "TRI SAW", "SOFT SQ", "ORGAN", "SN CUBE", "RANDOM", "WALK", "CHAOS"];
const VOICE_COUNTS: [&str; ChorusN::MOST_VOICES] = ["1 VOICE", "2 VOICES", "3 VOICES", "4 VOICES", "5 VOICES", "6 VOICES", "7 VOICES", "8 VOICES"];
const PRINTED_COUNTS: [&str; ChorusN::MOST_VOICES] = ["1 VOICE", "2 VOICE", "3 VOICE", "4 VOICE", "5 VOICE", "6 VOICE", "7 VOICE", "8 VOICE"];

pub(crate) const CELLS: [Cell<ChorusN>; 14] = four_by_two(flat(&[
    &rate(desc(value(Rise, 0, 0, "RATE", params::chorus_n::RATE, LfoHertz), "How fast the delay sweeps while sync is off"), flag!(sync), choose!(&Division::ALL, division)),
    &pair(
        desc(value(Rise, 0, 0, "DEPTH", params::chorus_n::DEPTH, Percent), "How far each voice's delay sweeps around its own centre; full swings it from the shortest delay to twice that centre"),
        Shows::Name,
        desc(printed(switch(0, 0, ChorusNShape::LABELS, "CHORUS", "SHAPE", choose!(ChorusNShape::ALL, shape)), &SHAPES), "The sweep's shape, each one of Core's waves; RANDOM, WALK and CHAOS wander, the same way on every play from the same spot"),
        Shows::Value,
    ),
    &[
        desc(value(Rise, 0, 0, "CENTER", params::chorus_n::CENTER, Millis), "The delay the sweep moves around; SPACING fans the voices out either side of it"),
        desc(value(Rise, 0, 0, "SPREAD", params::chorus_n::SPREAD, Spread), "How far the right side's sweep runs ahead of the left, up to half a cycle; none sweeps both together"),
    ],
    &pair(
        desc(inert(value(Rise, 0, 0, "SPACING", params::chorus_n::SPACING, Percent), ChorusN::alone), "How far apart the voices' centre delays sit, fanned evenly either side of CENTER; full reaches from half CENTER to twice it"),
        Shows::Name,
        desc(printed(counted(0, 0, 1, params::chorus_n::VOICES, &VOICE_COUNTS), &PRINTED_COUNTS), "How many swept copies play, each a fair share of a cycle ahead of the last; their sum is scaled by one over the root of their count"),
        Shows::Value,
    ),
    &low_cut(desc(value(Rise, 0, 0, "LOW CUT", params::chorus_n::LOW_CUT, HertzOffAt20), "Cuts lows from the voices' swept sum, at the steepness beneath it; off at the bottom"), choose!(Slope::ALL, low_cut_slope)),
    &high_cut(desc(value(Rise, 0, 0, "HIGH CUT", params::chorus_n::HIGH_CUT, HertzOffAt20k), "Cuts highs from the voices' swept sum, as an analogue delay line darkens it, at the steepness beneath it; off at the top"), choose!(Slope::ALL, high_cut_slope)),
    &[blank()],
]));
