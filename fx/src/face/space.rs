use super::*;
use sdk::face::{Shows, four_by_two, pair, printed};

pub(crate) const CELLS: [Cell<Space>; 9] = four_by_two(flat(&[
    &pair::<Space>(source!(0, "Sidechain source track, muted or not"), Shows::Headed, printed(tap!(0, 4), &TAPPED), Shows::Value),
    &[
        desc(value(Rise, 0, 0, "LOW", params::space::LOW, Hertz), "Lowest signal/cut frequency"),
        desc(value(Rise, 0, 0, "HIGH", params::space::HIGH, Hertz), "Highest signal/cut frequency"),
        desc(value(Rise, 0, 0, "DEPTH", params::space::DEPTH, DecibelsUnsigned), "Maximum cut at signal level -24 dBFS"),
        desc(value(Rise, 0, 0, "Q", params::space::Q, TwoPlaces), "Cut Q; never narrower than one critical band"),
        desc(value(Rise, 0, 0, "ATTACK", params::space::ATTACK, Millis), "Cut attack with matching lookahead"),
        desc(value(Rise, 0, 0, "RECOVERY", params::space::RECOVERY, Millis), "Release time per 6 dB of reduction"),
        desc(toggle(0, 0, "HEAR", "CUT", "LISTEN", flag!(listen)), "Hear only what is cut"),
    ],
]));
