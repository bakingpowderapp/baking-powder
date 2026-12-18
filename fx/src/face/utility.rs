use super::*;
use sdk::face::{Shows, four_by_three, pair, printed};

pub(crate) const READOUT_ROWS: i32 = face::READOUT_ROWS / 2;

const CLIPPED: Off<Utility> = Off { by: |p| if p.hard { 1.0 } else { 0.0 }, at: |hard| hard >= 0.5 };
const PLAINNESS: [&str; 2] = ["LO MONO", "PLAIN"];
const CLIPPING: [&str; 2] = ["NO CLIP", "CLIP ON"];

pub(crate) const CELLS: [Cell<Utility>; 15] = four_by_three(flat(&[
    &[
        desc(value(Centre, 0, 0, "GAIN", params::utility::GAIN, Decibels), "Gain"),
        desc(value(Pan, 0, 0, "PAN", params::utility::PAN, Balance), "Stereo balance"),
        desc(toggle(0, 0, "SWAP L/R", "STRIP", "SWAP L/R", flag!(swap)), "Swap left/right"),
    ],
    &pair(
        desc(value(Rise, 0, 0, "WIDTH", params::utility::WIDTH, Percent), "Stereo width; 0 mono"),
        Shows::Name,
        desc(printed(toggle(0, 0, "PLAIN WIDTH", "STRIP", "PLAIN WIDTH", flag!(plain)), &PLAINNESS), "Scale sides only; no 80 Hz bass mono or loudness compensation"),
        Shows::Value,
    ),
    &[desc(held(toggle(0, 0, "LIMIT", "LIMIT", "LIMIT", flag!(limit))), "Enable limiter")],
    &pair(
        desc(inert(value(Rise, 0, 0, "CEILING", params::utility::CEILING, Decibels), |p| !p.limit), "Output ceiling"),
        Shows::Name,
        desc(held(inert(printed(toggle(0, 0, "HARD CLIP", "LIMIT", "HARD CLIP", flag!(hard)), &CLIPPING), |p| !p.limit)), "Hard-clip at the ceiling; no lookahead, release or latency"),
        Shows::Value,
    ),
    &pair(
        desc(held(off(inert(value(Rise, 0, 0, "LOOK", params::utility::LOOKAHEAD, MillisTenth), |p| !p.limit), CLIPPED)), "Limiter lookahead and latency; reads OFF while HARD CLIP is on"),
        Shows::Headed,
        desc(off(inert(Cell { label: "CURVE", ..switch(0, 0, LookaheadCurve::LABELS, "LIMIT", "LOOKAHEAD CURVE", choose!(LookaheadCurve::ALL, lookahead_curve)) }, |p| !p.limit), CLIPPED), "Lookahead ramp: LINE linear in dB, CURVE smooth; reads OFF while HARD CLIP is on"),
        Shows::Value,
    ),
    &[
        desc(off(inert(toggle(0, 0, "TRUE PK", "LIMIT", "TRUE PEAK", flag!(true_peak)), |p| !p.limit), CLIPPED), "4x true-peak detection; needs about two samples of LOOKAHEAD; reads OFF while HARD CLIP is on"),
        desc(off(inert(value(Rise, 0, 0, "RELEASE", params::utility::RELEASE, Release), |p| !p.limit), CLIPPED), "Limiter release; first stage with TAIL; reads OFF while HARD CLIP is on"),
        desc(off(inert(value(Rise, 0, 0, "HOLD", params::utility::HOLD, MillisTenth), |p| !p.limit), CLIPPED), "Hold the deepest reduction this long; 0 is off; reads OFF while HARD CLIP is on"),
        desc(off(inert(value(Rise, 0, 0, "TAIL", params::utility::TAIL, MillisOffBelowHalf), |p| !p.limit), CLIPPED), "Slow release for the SHARE of reduction; 0 is off; reads OFF while HARD CLIP is on"),
        desc(off(inert(value(Rise, 0, 0, "SHARE", params::utility::SHARE, Percent), |p| !p.limit), CLIPPED), "Reduction share assigned to TAIL; reads OFF while HARD CLIP is on"),
    ],
]));
