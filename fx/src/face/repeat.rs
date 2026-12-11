use super::*;

pub(crate) const CELLS: [Cell<Repeat>; 12] = [
    title(2, 2, "EVERY"),
    desc(pick(3, 2, 3, "ROLL", "EVERY", choose!(&Division::ALL, every), DIVISIONS), "How often a roll lands; periods are counted from the song start"),
    title(2, 5, "LENGTH"),
    desc(pick(3, 5, 3, "ROLL", "LENGTH", choose!(&Division::ALL, length), DIVISIONS), "How long each roll lasts, at the end of its period; held to EVERY"),
    title(2, 8, "POSITION"),
    desc(wide(value(Rise, 3, 8, "POSITION", params::repeat::POSITION, Percent), 3), "Where the roll sits in its period, start to end, snapped to steps of LENGTH; the end leads into the next period"),
    title(2, 11, "RATE"),
    desc(pick(3, 11, 3, "ROLL", "RATE", choose!(params::repeat::RATES, rate), params::repeat::RATE_LABELS), "Length of the slice a roll repeats; held to half of LENGTH, a quarter for Build"),
    title(4, 2, "STYLE"),
    desc(pick(5, 2, 3, "ROLL", "STYLE", choose!(RepeatStyle::ALL, style), RepeatStyle::LABELS), "How the repeats play: flat, doubling in speed, fading darker, slowing down, backwards, or every other one muted"),
    title(4, 5, "DICE"),
    desc(wide(value(Rise, 5, 5, "DICE", params::repeat::DICE, Percent), 3), "Odds that a roll is skipped or plays at half or double RATE; the same on every playback"),
];
