use super::*;
use crate::params::{DelayN, DelayNRouting};
use sdk::face::{Shows, four_by_two, high_cut, low_cut, pair};

pub(crate) const CELLS: [Cell<DelayN>; 16] = four_by_two(flat(&[
    &time(desc(value(Rise, 0, 0, "L TIME", params::delay_n::LEFT_TIME, Millis), "How long the left line waits before each echo while sync is off; a change crossfades to the new time, so the pitch never swoops"), flag!(left_sync), choose!(params::TIME_DIVISIONS, left_division), ["L DIVISION", "L SYNC"]),
    &time(desc(value(Rise, 0, 0, "R TIME", params::delay_n::RIGHT_TIME, Millis), "How long the right line waits before each echo while sync is off; a change crossfades to the new time, so the pitch never swoops"), flag!(right_sync), choose!(params::TIME_DIVISIONS, right_division), ["R DIVISION", "R SYNC"]),
    &pair(
        desc(value(Rise, 0, 0, "FEEDBACK", params::delay_n::FEEDBACK, Percent), "How much of each echo comes back as the next; even full dies away, never running away"),
        Shows::Name,
        desc(switch(0, 0, DelayNRouting::LABELS, "DELAY N", "ROUTING", choose!(DelayNRouting::ALL, routing)), "STEREO echoes each side on its own line; PINGPONG folds the input into the left line and bounces every echo right, then back left"),
        Shows::Value,
    ),
    &[desc(value(Rise, 0, 0, "WIDTH", params::delay_n::WIDTH, Percent), "How wide the echoes sit, from mono to as they are; the dry stays as it is")],
    &low_cut(desc(value(Rise, 0, 0, "LOW CUT", params::delay_n::LOW_CUT, HertzOffAt20), "Cuts lows from every echo at the steepness beneath it, again on each repeat, so the echoes thin as they go; off at the bottom"), choose!(Slope::ALL, low_cut_slope)),
    &high_cut(desc(value(Rise, 0, 0, "HIGH CUT", params::delay_n::HIGH_CUT, HertzOffAt20k), "Darkens every echo at the steepness beneath it, again on each repeat, so the echoes dull as they go; off at the top"), choose!(Slope::ALL, high_cut_slope)),
    &[desc(value(Rise, 0, 0, "WOW", params::delay_n::WOW, Percent), "A slow pitch wobble on the echoes, the right side a quarter turn ahead, the same on every play from the same spot")],
    &pair(
        desc(value(Rise, 0, 0, "REVERSE", params::delay_n::REVERSE, Percent), "How loud the echoes play backwards, rising into each note ahead of it; 0 is off"),
        Shows::Name,
        desc(value(Rise, 0, 0, "FORWARD", params::delay_n::FORWARD, Percent), "How loud the echoes play after each note; 0 silences them"),
        Shows::Name,
    ),
]));
