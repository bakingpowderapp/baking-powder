use super::*;
use crate::params::PhaserN;
use crate::params::phaser_n::{CENTER, DEPTH, FEEDBACK, RATE, SPREAD};

fn stage_index(p: &PhaserN) -> f64 {
    PhaserN::STAGES.iter().position(|stages| *stages == p.stage_count()).unwrap_or_default() as f64
}

fn set_stages(p: &mut PhaserN, v: f64) {
    p.stages = choice(&PhaserN::STAGES, v);
}

pub(crate) const CELLS: [Cell<PhaserN>; 6] = sdk::face::three_by_two([
    desc(value(Rise, 0, 0, "RATE", RATE, LfoHertz), "How fast the notches sweep, up to 400 Hz"),
    desc(value(Rise, 0, 0, "DEPTH", DEPTH, Octaves), "How wide the notches sweep, centred on CENTER, up to 24 octaves"),
    desc(value(Rise, 0, 0, "CENTER", CENTER, Hertz), "The middle of the sweep"),
    desc(value(Rise, 0, 0, "SPREAD", SPREAD, Spread), "How far the right side's sweep runs ahead of the left; none sweeps both together"),
    desc(value(Centre, 0, 0, "FEEDBACK", FEEDBACK, SignedPercent), "Feeds the swept sound back in, so it rings sharper; negative rings at other pitches"),
    desc(pick(0, 0, 1, "PHASER N", "STAGES", field!(stage_index, set_stages), &PhaserN::STAGE_LABELS), "How many all-pass stages; each two make one notch"),
]);
