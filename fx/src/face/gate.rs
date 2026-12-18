use super::*;
use sdk::face::{Shows, four_by_two, pair, printed};

const FLIPPED: [&str; 2] = ["NO FLIP", "FLIP ON"];

pub(crate) const CELLS: [Cell<Gate>; 10] = four_by_two(flat(&[
    &pair::<Gate>(source!(0, "Sidechain source track, muted or not; off, the gate follows its own input"), Shows::Headed, printed(tap!(0, 4), &TAPPED), Shows::Value),
    &pair(
        desc(value(Rise, 0, 0, "THRESH", params::gate::THRESHOLD, Decibels), "Gate opening threshold"),
        Shows::Name,
        desc(printed(toggle(0, 0, "FLIP", "GATE", "FLIP", flag!(flip)), &FLIPPED), "Invert gate: open below THRESHOLD"),
        Shows::Value,
    ),
    &[
        desc(value(Rise, 0, 0, "RETURN", params::gate::RETURN, DecibelsUnsigned), "Closing threshold offset below THRESHOLD"),
        desc(value(Rise, 0, 0, "FLOOR", params::gate::FLOOR, Floor), "Closed-gate level; -inf mutes"),
        desc(value(Rise, 0, 0, "ATTACK", params::gate::ATTACK, Millis), "Opening time"),
        desc(value(Rise, 0, 0, "HOLD", params::gate::HOLD, Millis), "Hold time below threshold"),
        desc(value(Rise, 0, 0, "RELEASE", params::gate::RELEASE, Millis), "Closing time after HOLD"),
        desc(held(Cell { label: "LOOK", ..pick(0, 0, 1, "GATE", "LOOKAHEAD", choose!(Lookahead::ALL, lookahead), Lookahead::LABELS) }), "Lookahead"),
    ],
]));
