use super::*;

const A: usize = 0;
const B: usize = 1;

fn unshimmered(p: &Reverb) -> bool {
    p.shimmer <= 0.0
}

fn untapped(p: &Reverb) -> bool {
    !p.tapping()
}

fn uncrossed(p: &Reverb) -> bool {
    untapped(p) || p.tap_cross <= 0.0
}

fn tap_tempo(synced: bool, ms: &mut f64, division: &mut Division, bpm: f64) {
    if synced {
        *division = Division::nearest(ms.max(1.0), bpm, &Division::ALL);
    } else {
        *ms = division.ms(bpm).min(Reverb::MAX_TAP_MS);
    }
}

macro_rules! tap_cells {
    ($row:expr, $n:literal, $tm:expr, $lv:expr, $pn:expr, $cr:expr, $ms:ident, $sync:ident, $division:ident, $level:ident) => {
        [
            desc(tempo(unless(wide(toggle($row, 3, concat!("SYNC ", $n), "TAPS", concat!("TAP ", $n, " SYNC"), flag!($sync)), 2), |p| p.$level <= 0.0), |p, bpm| tap_tempo(p.$sync, &mut p.$ms, &mut p.$division, bpm)), concat!("Sync free tap ", $n, " to tempo")),
            desc(unless(wide(value(Rise, $row, 5, concat!("TIME ", $n), $tm, MillisTenth), 3), |p| p.$level <= 0.0 || p.$sync), concat!("Free tap ", $n, " time from the input; ignores PRE")),
            desc(unless(pick($row, 8, 2, "TAPS", concat!("TAP ", $n, " DIVISION"), choose!(&Division::ALL, $division), DIVISIONS), |p| p.$level <= 0.0 || !p.$sync), concat!("Synced free tap ", $n, " division; caps at 2 s")),
            desc(wide(value(Rise, $row, 0, concat!("TAP ", $n, " LEVEL"), $lv, Percent), 3), concat!("Free tap ", $n, " level; 0 is off")),
            desc(unless(wide(value(Pan, $row, 10, concat!("PAN ", $n), $pn, Balance), 3), |p| p.$level <= 0.0), concat!("Free tap ", $n, " pan")),
            desc(unless(wide(value(Rise, $row, 13, concat!("CROSS FEED ", $n), $cr, Percent), 3), |p| p.$level <= 0.0), concat!("Free tap ", $n, " input at full taps STEREO: 0 own channel, 100% opposite")),
        ]
    };
}

const TABS: [Cell<Reverb>; 2] = [
    desc(page(0, 0, "A", "SPACE", "VIEW A", A), "Input, tank, modulation, damping, shimmer and output"),
    desc(page(0, 1, "B", "SPACE", "VIEW B", B), "Five free taps and their strip"),
];

const HEAD: [Cell<Reverb>; 2] = [
    desc(wide(toggle(0, 2, "FREEZE", "SPACE", "FREEZE", flag!(freeze)), 2), "Hold the tail forever and close its input; the taps go silent"),
    desc(wide(value(Rise, 0, 4, "REV", params::reverb::REVERSE, Percent), 2), "Reverse tail and taps level; swells over DECAY into each note"),
];

const MAIN: [Cell<Reverb>; 20] = viewed(
    [
        desc(wide(value(Rise, 1, 0, "PRE", params::reverb::PRE_DELAY, MillisWhole), 4), "Pre-delay before the tank; the taps ignore it"),
        desc(wide(value(Centre, 1, 4, "GAIN", params::reverb::GAIN, Decibels), 3), "Tank input gain"),
        desc(wide(value(Rise, 1, 7, "STEREO", params::reverb::STEREO, Percent), 3), "Share of the input's left-right difference entering the tank; 0 mono"),
        desc(wide(value(Rise, 1, 10, "LOW CUT", params::reverb::LOW_CUT, HertzOffAt20), 3), "Low cut on the tank's input, 12 dB per octave; off at the bottom"),
        desc(wide(value(Rise, 1, 13, "HIGH CUT", params::reverb::HIGH_CUT, HertzOffAt20k), 3), "High cut on the tank's input, 12 dB per octave; off at the top"),
        desc(pick(2, 0, 4, "SPACE", "TANK", choose!(Tank::ALL, tank), Tank::LABELS), "Plate: Dattorro's two cross-fed arms; Hall: a 16-line feedback delay network"),
        desc(wide(value(Rise, 2, 4, "SIZE", params::reverb::SIZE, Times), 4), "Tank size, scaling its delays"),
        desc(wide(value(Rise, 2, 8, "DECAY", params::reverb::DECAY, Seconds), 4), "Time for the tail to fall 60 dB in the mid band"),
        desc(wide(value(Rise, 2, 12, "DIFFUSE", params::reverb::DIFFUSE, Percent), 4), "Echo density in the tank"),
        desc(wide(value(Rise, 3, 0, "MOD DEPTH", params::reverb::DEPTH, Millis), 4), "Tank delay modulation depth"),
        desc(wide(value(Rise, 3, 4, "MOD RATE", params::reverb::RATE, LfoHertz), 4), "Tank delay modulation rate"),
        desc(wide(value(Rise, 3, 8, "LOW DAMP", params::reverb::LOW_DAMP, HertzOffAt20), 4), "Lows below this die sooner than DECAY; off at the bottom"),
        desc(wide(value(Rise, 3, 12, "HIGH DAMP", params::reverb::HIGH_DAMP, HertzOffAt20k), 4), "Highs above this die sooner than DECAY; off at the top"),
        desc(wide(value(Rise, 4, 0, "SHIMMER", params::reverb::SHIMMER, Percent), 4), "Pitched copy of the tail fed back into the tank; 0 is off"),
        desc(unless(wide(value(Centre, 4, 4, "PITCH", params::reverb::PITCH, Semitones), 4), unshimmered), "Shimmer pitch shift"),
        desc(unless(wide(value(Rise, 4, 8, "SHIMMER LOW", params::reverb::SHIMMER_LOW, Hertz), 4), unshimmered), "Shimmer band's low edge; lower lets more bass climb"),
        desc(unless(wide(value(Rise, 4, 12, "SHIMMER HIGH", params::reverb::SHIMMER_HIGH, Hertz), 4), unshimmered), "Shimmer band's high edge; higher lets more treble climb"),
        desc(wide(value(Rise, 5, 0, "WIDTH", params::reverb::WIDTH, Percent), 4), "Tail width; 0 mono"),
        desc(wide(value(Rise, 5, 4, "FWD", params::reverb::FORWARD, Percent), 4), "Forward tail level"),
        desc(wide(value(Rise, 5, 8, "IN DIFFUSE", params::reverb::IN_DIFFUSE, Percent), 4), "Smear of the input before the tank; 0 leaves the onset sharp"),
    ],
    A,
);

const TAP1: [Cell<Reverb>; 6] = viewed(tap_cells!(1, "1", params::reverb::TAP1_TIME, params::reverb::TAP1_LEVEL, params::reverb::TAP1_PAN, params::reverb::TAP1_CROSS, tap1_ms, tap1_sync, tap1_division, tap1_level), B);
const TAP2: [Cell<Reverb>; 6] = viewed(tap_cells!(2, "2", params::reverb::TAP2_TIME, params::reverb::TAP2_LEVEL, params::reverb::TAP2_PAN, params::reverb::TAP2_CROSS, tap2_ms, tap2_sync, tap2_division, tap2_level), B);
const TAP3: [Cell<Reverb>; 6] = viewed(tap_cells!(3, "3", params::reverb::TAP3_TIME, params::reverb::TAP3_LEVEL, params::reverb::TAP3_PAN, params::reverb::TAP3_CROSS, tap3_ms, tap3_sync, tap3_division, tap3_level), B);
const TAP4: [Cell<Reverb>; 6] = viewed(tap_cells!(4, "4", params::reverb::TAP4_TIME, params::reverb::TAP4_LEVEL, params::reverb::TAP4_PAN, params::reverb::TAP4_CROSS, tap4_ms, tap4_sync, tap4_division, tap4_level), B);
const TAP5: [Cell<Reverb>; 6] = viewed(tap_cells!(5, "5", params::reverb::TAP5_TIME, params::reverb::TAP5_LEVEL, params::reverb::TAP5_PAN, params::reverb::TAP5_CROSS, tap5_ms, tap5_sync, tap5_division, tap5_level), B);

const STRIP: [Cell<Reverb>; 6] = viewed(
    [
        desc(unless(wide(value(Centre, 6, 0, "GAIN", params::reverb::TAP_GAIN, Decibels), 4), untapped), "Gain of all free taps"),
        desc(unless(wide(value(Rise, 6, 4, "STEREO", params::reverb::TAP_STEREO, Percent), 4), untapped), "Share of the input's left-right difference in the free taps; 0 mono"),
        desc(unless(wide(value(Rise, 6, 8, "LOW CUT", params::reverb::TAP_LOW_CUT, HertzOffAt20), 4), untapped), "Low cut on the free taps, 12 dB per octave; off at the bottom"),
        desc(unless(wide(value(Rise, 6, 12, "HIGH CUT", params::reverb::TAP_HIGH_CUT, HertzOffAt20k), 4), untapped), "High cut on the free taps, 12 dB per octave; off at the top"),
        desc(unless(wide(value(Rise, 7, 0, "CROSS", params::reverb::TAP_CROSS, Percent), 4), untapped), "Free taps' left also plays on the right, CROSS TIME later, and right on left; 0 is off"),
        desc(unless(wide(value(Rise, 7, 4, "CROSS TIME", params::reverb::TAP_CROSS_TIME, MillisTenth), 4), uncrossed), "Delay of the free taps' opposite-side copy"),
    ],
    B,
);

pub(crate) static CELLS: [Cell<Reverb>; 60] = flat(&[&TABS, &HEAD, &MAIN, &TAP1, &TAP2, &TAP3, &TAP4, &TAP5, &STRIP]);
