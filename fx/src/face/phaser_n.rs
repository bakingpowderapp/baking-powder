use super::*;
use super::bands::{beyond, slope, wet};
use crate::params::PhaserNStage;
use crate::params::phaser_n::{KNOBS, PhaserN};
use sdk::face::{Shows, blank, counted, four_by_two, pair, printed};
use sdk::param::Scale;

const STAGE_COUNTS: [&str; PhaserNStage::STAGES.len()] = ["2 STAGES", "4 STAGES", "6 STAGES", "8 STAGES", "12 STAGES", "16 STAGES"];
const PRINTED_COUNTS: [&str; PhaserNStage::STAGES.len()] = ["2 STG", "4 STG", "6 STG", "8 STG", "12 STG", "16 STG"];

fn stage_index<const N: usize>(p: &PhaserN) -> f64 {
    PhaserNStage::STAGES.iter().position(|stages| *stages == p.bands[N].stage.stage_count()).unwrap_or_default() as f64
}

fn set_stages<const N: usize>(p: &mut PhaserN, v: f64) {
    p.bands[N].stage.stages = choice(&PhaserNStage::STAGES, v);
}

fn beyond_band<const N: usize>(p: &PhaserN) -> bool {
    beyond::<PhaserNStage, N>(p)
}

const fn stages<const N: usize>(band: &'static str) -> Param<PhaserN> {
    Param::new(band, "STAGES", field!(stage_index::<N>, set_stages::<N>), Scale::Steps(&PhaserNStage::STAGE_LABELS))
}

const fn band_view<const N: usize>() -> [Cell<PhaserN>; 11] {
    let knobs = KNOBS[N];
    viewed(
        four_by_two(flat(&[
            &rate(desc(unless(value(Rise, 0, 0, "RATE", knobs.rate, LfoHertz), beyond_band::<N>), "How fast the notches sweep while sync is off, up to 400 Hz"), flag!(bands[N].stage.sync), choose!(&Division::ALL, bands[N].stage.division)),
            &[
                desc(unless(value(Rise, 0, 0, "DEPTH", knobs.depth, Octaves), beyond_band::<N>), "How wide the notches sweep, centred on CENTER, up to 24 octaves"),
                desc(unless(value(Rise, 0, 0, "CENTER", knobs.center, Hertz), beyond_band::<N>), "The middle of the sweep"),
                desc(unless(value(Rise, 0, 0, "SPREAD", knobs.spread, Spread), beyond_band::<N>), "How far the right side's sweep runs ahead of the left; none sweeps both together"),
            ],
            &pair(
                desc(unless(value(Centre, 0, 0, "FEEDBACK", knobs.feedback, SignedPercent), beyond_band::<N>), "Feeds the swept sound back in, so it rings sharper; negative rings at other pitches"),
                Shows::Name,
                desc(unless(printed(counted(0, 0, 1, stages::<N>(knobs.rate.band), &STAGE_COUNTS), &PRINTED_COUNTS), beyond_band::<N>), "How many all-pass stages; each two make one notch"),
                Shows::Value,
            ),
            &[wet::<PhaserNStage, N>(), slope::<PhaserNStage>(), blank()],
        ])),
        N,
    )
}

pub(crate) static CELLS: [Cell<PhaserN>; 44] = flat(&[&band_view::<0>(), &band_view::<1>(), &band_view::<2>(), &band_view::<3>()]);
