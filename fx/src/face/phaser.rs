use super::*;
use super::bands::{beyond, slope, wet};

fn stage_index(p: &Phaser, band: usize) -> f64 {
    STAGES.iter().position(|stages| *stages == p.bands[band].stage.stages).unwrap_or(1) as f64
}

fn set_stages(p: &mut Phaser, band: usize, v: f64) {
    p.bands[band].stage.stages = choice(&STAGES, v);
}

fn beyond_band<const N: usize>(p: &Phaser) -> bool {
    beyond::<PhaserStage, N>(p)
}

fn synced<const N: usize>(p: &Phaser) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.sync
}

fn unsynced<const N: usize>(p: &Phaser) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.sync
}

fn aligned<const N: usize>(p: &Phaser) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.stage_spread <= 0.0
}

fn not_vintage<const N: usize>(p: &Phaser) -> bool {
    beyond_band::<N>(p) || !p.bands[N].stage.vintage
}

fn single<const N: usize>(p: &Phaser) -> bool {
    beyond_band::<N>(p) || p.bands[N].stage.routing == Routing::Single
}

macro_rules! band_view {
    ($n:literal, $band:literal, $phaser:expr) => {
        viewed(
            [
                title(0, 0, "MODE"),
                desc(unless(pick(1, 0, 2, $band, "ROUTING", choose!(Routing::ALL, bands[$n].stage.routing), Routing::LABELS), beyond_band::<$n>), "Dual-phaser routing"),
                title(0, 4, "CROSSOVER"),
                slope::<PhaserStage>(),
                title(0, 7, "LFO"),
                desc(unless(pick(1, 7, 3, $band, "DIVISION", choose!(&Division::ALL, bands[$n].stage.division), DIVISIONS), unsynced::<$n>), "Synced LFO division"),
                desc(unless(wide(value(Rise, 1, 7, "RATE", $phaser.rate, LfoHertz), 3), synced::<$n>), "LFO rate, up to 400 Hz"),
                desc(unless(toggle(1, 10, "SYNC", $band, "SYNC", flag!(bands[$n].stage.sync)), beyond_band::<$n>), "Use tempo division instead of RATE"),
                desc(unless(wide(value(Rise, 1, 11, "PHASE", $phaser.phase, Degrees), 2), beyond_band::<$n>), "LFO phase at playback start"),
                desc(unless(pick(1, 13, 3, $band, "SHAPE", choose!(PhaserShape::ALL, bands[$n].stage.shape), PhaserShape::LABELS), beyond_band::<$n>), "LFO shape"),
                title(2, 0, "STEREO"),
                desc(unless(wide(value(Rise, 3, 0, "SPREAD", $phaser.spread, Spread), 3), beyond_band::<$n>), "Left/right LFO phase offset"),
                desc(unless(wide(value(Rise, 3, 3, "WIDTH", $phaser.width, Percent), 3), beyond_band::<$n>), "Wet width"),
                title(2, 7, "SWEEP"),
                desc(unless(wide(value(Rise, 3, 7, "CENTER", $phaser.center, Hertz), 3), beyond_band::<$n>), "Sweep center frequency"),
                desc(unless(wide(value(Rise, 3, 10, "DEPTH", $phaser.depth, Octaves), 3), beyond_band::<$n>), "Sweep depth, up to 24 octaves"),
                desc(unless(wide(value(Centre, 3, 13, "RIGHT OFFSET", $phaser.right_offset, Octaves), 3), beyond_band::<$n>), "Right-channel frequency offset in octaves"),
                title(4, 0, "FEEDBACK"),
                desc(unless(wide(value(Centre, 5, 0, "AMOUNT", $phaser.feedback, SignedPercent), 2), beyond_band::<$n>), "Feedback, either polarity"),
                desc(unless(wide(toggle(5, 2, "VINTAGE", $band, "VINTAGE", flag!(bands[$n].stage.vintage)), 2), beyond_band::<$n>), "Vintage feedback coloration"),
                desc(unless(wide(value(Rise, 5, 4, "DRIVE", $phaser.drive, Times), 2), not_vintage::<$n>), "Vintage feedback saturation"),
                desc(unless(wide(value(Rise, 5, 6, "LOW CUT", $phaser.low_cut, Hertz), 2), beyond_band::<$n>), "Low cut in the feedback"),
                desc(unless(wide(value(Rise, 5, 8, "HIGH CUT", $phaser.high_cut, HertzOffAt20k), 2), beyond_band::<$n>), "High cut in the feedback; off at the top"),
                title(4, 10, "SECOND PHASER"),
                desc(unless(wide(value(Rise, 5, 10, "RATE RATIO", $phaser.rate_ratio, Times), 3), single::<$n>), "Second-phaser rate multiplier"),
                desc(unless(wide(value(Centre, 5, 13, "STAGE OFFSET", $phaser.stage_offset, SignedInteger), 3), single::<$n>), "Second-phaser stage offset"),
                title(6, 0, "MIX"),
                desc(unless(wide(value(Rise, 7, 0, "DRY", $phaser.dry, Percent), 2), beyond_band::<$n>), "Dry kept as WET rises; 0 crossfades, 100% keeps full dry"),
                wet::<PhaserStage, $n>(),
                desc(unless(wide(value(Rise, 7, 4, "BLEND", $phaser.blend, Percent), 2), beyond_band::<$n>), "Swept signal against the input; 50% is equal parts"),
                title(6, 6, "STAGES"),
                desc(unless(pick(7, 6, 2, $band, "STAGES", field!(|p| stage_index(p, $n), |p, v| set_stages(p, $n, v)), &STAGE_LABELS), beyond_band::<$n>), "Phaser stage count"),
                desc(unless(wide(value(Rise, 7, 8, "SPACING", $phaser.stage_spread, Octaves), 2), beyond_band::<$n>), "Stage spacing in octaves around CENTER; 0 aligns stages"),
                desc(unless(wide(toggle(7, 10, "CLAMP", $band, "STAGE CLAMP", flag!(bands[$n].stage.stage_clamp)), 2), aligned::<$n>), "Let the center sweep past FLOOR and CEILING; each stage still stops there"),
                desc(unless(wide(value(Rise, 7, 12, "FLOOR", $phaser.sweep_floor, Hertz), 2), beyond_band::<$n>), "Lowest stage frequency, 1-20 Hz"),
                desc(unless(wide(value(Rise, 7, 14, "CEILING", $phaser.sweep_ceiling, Hertz), 2), beyond_band::<$n>), "Highest stage frequency, 1-20 kHz"),
            ],
            $n,
        )
    };
}

static PHASER1: [Cell<Phaser>; 36] = band_view!(0, "PHASER 1", params::phaser::PHASER1);

static PHASER2: [Cell<Phaser>; 36] = band_view!(1, "PHASER 2", params::phaser::PHASER2);

static PHASER3: [Cell<Phaser>; 36] = band_view!(2, "PHASER 3", params::phaser::PHASER3);

static PHASER4: [Cell<Phaser>; 36] = band_view!(3, "PHASER 4", params::phaser::PHASER4);

pub(crate) static CELLS: [Cell<Phaser>; 144] = flat(&[&PHASER1, &PHASER2, &PHASER3, &PHASER4]);
