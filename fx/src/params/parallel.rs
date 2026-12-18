use super::*;
use super::bands::{BandLevels, Bands, Stage};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chain {
    pub rows: usize,
    pub level: f64,
}

impl Chain {
    pub const DEFAULT: Chain = Chain { rows: 0, level: 1.0 };
    pub const MOST_ROWS: usize = 39;
}

impl Stage for Chain {
    const DEFAULT: Chain = Chain::DEFAULT;
    const KEY: &'static str = "";

    fn fields(&self, default: &Chain, fields: &mut Fields) {
        fields.number("rows", self.rows as f64, default.rows as f64);
        fields.number("level", self.level, default.level);
    }

    fn from_json(json: Option<&Json>, default: Chain) -> Chain {
        Chain { rows: number(json, "rows", default.rows as f64).round().clamp(0.0, Chain::MOST_ROWS as f64) as usize, level: number(json, "level", default.level).clamp(0.0, 1.0) }
    }

    fn manual(default: &Chain, prefix: &str, describe: &dyn Fn(&str) -> String, fields: &mut Fields) {
        fields.manual("rows", bounded(default.rows as f64, 0.0..=Chain::MOST_ROWS as f64, true), &describe(&format!("{prefix}rows")));
        fields.manual("level", bounded(default.level, 0.0..=1.0, false), &describe(&format!("{prefix}level")));
    }

    fn reacts(&self) -> bool {
        false
    }

    fn describe(key: &str) -> Option<&'static str> {
        match key {
            "rows" => Some("how many of the rack rows right after the parallel row this band runs, the first band's first; an off band's rows fade out with it and pass its sound through, still as late as their latency, so switching a band moves nothing in time"),
            "level" => Some("the band's level after outputDb, a gain moving as the track's fader does under unity: 1 unity, 0.5 about -6 dB, 0 silence; an off band passes at unity; FLATTEN on a sidechain row in the band prints its duck into this lane, BAND B+1 LEVEL at bands[B].level, whose nodes take valueDb as a gain lane's do"),
            _ => None,
        }
    }

    fn parted(self) -> Chain {
        Chain { rows: Chain::DEFAULT.rows, ..self }
    }
}

pub type Parallel = Bands<Chain>;

const LONGEST_SECONDS: f64 = 0.5;

const fn band_level<const N: usize>(band: &'static str) -> Param<Parallel> {
    Param::new(band, "LEVEL", field!(bands[N].stage.level), UNIT)
}

impl Parallel {
    pub const BAND_LEVEL: [Param<Parallel>; SPLIT_BANDS] = [band_level::<0>("BAND 1"), band_level::<1>("BAND 2"), band_level::<2>("BAND 3"), band_level::<3>("BAND 4")];

    pub(crate) fn longest(sample_rate: f64) -> usize {
        (LONGEST_SECONDS * sample_rate).round() as usize
    }

    pub fn slowest(&self, latencies: [usize; SPLIT_BANDS], sample_rate: f64) -> usize {
        latencies[..self.count()].iter().copied().max().unwrap_or(0).min(Parallel::longest(sample_rate))
    }

    pub fn chains(&self) -> [usize; SPLIT_BANDS] {
        let count = self.count();
        std::array::from_fn(|band| if band < count { self.bands[band].stage.rows } else { 0 })
    }

    pub fn set_chains(&mut self, rows: [usize; SPLIT_BANDS]) {
        for (band, rows) in self.bands.iter_mut().zip(rows) {
            band.stage.rows = rows;
        }
    }
}

const LEVELS: [BandLevels<Parallel>; SPLIT_BANDS] = Parallel::LEVELS;
const BAND_LEVEL: [Param<Parallel>; SPLIT_BANDS] = Parallel::BAND_LEVEL;

static FLAT: [Param<Parallel>; 19] = flat(&[&LEVELS[0].all(), &[BAND_LEVEL[0]], &LEVELS[1].all(), &[BAND_LEVEL[1]], &LEVELS[2].all(), &[BAND_LEVEL[2]], &LEVELS[3].all(), &[BAND_LEVEL[3]], &Parallel::CROSSOVERS]);
pub static PARAMS: &[Param<Parallel>] = &FLAT;
