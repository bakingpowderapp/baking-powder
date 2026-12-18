use super::*;
use super::bands::{beyond, slope, wet};
use crate::params::PhaserNStage;
use crate::params::phaser_n::{KNOBS, PhaserN};
use sdk::face::{Shows, counted, four_by_two, high_cut, low_cut, pair, printed};
use sdk::param::Scale;

const STAGE_COUNTS: [&str; PhaserNStage::STAGES.len()] = ["2 STAGE", "4 STAGE", "6 STAGE", "8 STAGE", "12 STAGE", "16 STAGE"];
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

const fn band_view<const N: usize>() -> [Cell<PhaserN>; 14] {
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
            &low_cut(desc(unless(value(Rise, 0, 0, "LOW CUT", knobs.low_cut, HertzOffAt20), beyond_band::<N>), "Keeps lows out of the swept copy and its feedback, at the steepness beneath it, and plays them dry at full level; off at the bottom"), choose!(Slope::ALL, bands[N].stage.low_cut_slope)),
            &high_cut(desc(unless(value(Rise, 0, 0, "HIGH CUT", knobs.high_cut, HertzOffAt20k), beyond_band::<N>), "Darkens the swept copy and every pass of its feedback, at the steepness beneath it; off at the top"), choose!(Slope::ALL, bands[N].stage.high_cut_slope)),
            &pair(wet::<PhaserNStage, N>(), Shows::Name, slope::<PhaserNStage>(), Shows::Value),
        ])),
        N,
    )
}

pub(crate) static CELLS: [Cell<PhaserN>; 56] = flat(&[&band_view::<0>(), &band_view::<1>(), &band_view::<2>(), &band_view::<3>()]);
