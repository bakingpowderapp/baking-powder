use super::*;
use super::bands::{BandLevels, Bands, Stage};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chain {
    pub rows: usize,
}

impl Chain {
    pub const DEFAULT: Chain = Chain { rows: 0 };
    pub const MOST_ROWS: usize = 39;
}

impl Stage for Chain {
    const DEFAULT: Chain = Chain::DEFAULT;
    const KEY: &'static str = "";

    fn fields(&self, default: &Chain, fields: &mut Fields) {
        fields.number("rows", self.rows as f64, default.rows as f64);
    }

    fn from_json(json: Option<&Json>, default: Chain) -> Chain {
        Chain { rows: number(json, "rows", default.rows as f64).round().clamp(0.0, Chain::MOST_ROWS as f64) as usize }
    }

    fn manual(default: &Chain, prefix: &str, describe: &dyn Fn(&str) -> String, fields: &mut Fields) {
        fields.manual("rows", bounded(default.rows as f64, 0.0..=Chain::MOST_ROWS as f64, true), &describe(&format!("{prefix}rows")));
    }

    fn reacts(&self) -> bool {
        false
    }

    fn describe(key: &str) -> Option<&'static str> {
        (key == "rows").then_some("how many of the rack rows right after the parallel row this band runs, the first band's first; an off band's rows sit idle")
    }

    fn parted(self) -> Chain {
        Chain::DEFAULT
    }
}

pub type Parallel = Bands<Chain>;

const LONGEST_SECONDS: f64 = 0.5;

impl Parallel {
    pub(crate) fn longest(sample_rate: f64) -> usize {
        (LONGEST_SECONDS * sample_rate).round() as usize
    }

    pub fn slowest(&self, latencies: [usize; SPLIT_BANDS], sample_rate: f64) -> usize {
        let on = self.bands[..self.count()].iter().zip(latencies).filter(|(band, _)| band.on);
        on.map(|(_, latency)| latency).max().unwrap_or(0).min(Parallel::longest(sample_rate))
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

static FLAT: [Param<Parallel>; 15] = flat(&[&LEVELS[0].all(), &LEVELS[1].all(), &LEVELS[2].all(), &LEVELS[3].all(), &Parallel::CROSSOVERS]);
pub static PARAMS: &[Param<Parallel>] = &FLAT;
