use crate::face::Cells;
use crate::params::bands::{Band, Bands, Stage};
use crate::params::{FREAK_BANDS, SPLIT_BANDS};
use sdk::param::Param;
use super::freak::{BandState, Banded, Collapsed, Crossovers};

impl<S: Stage> Banded for Bands<S>
where
    Bands<S>: Cells,
{
    const INS: [Param<Bands<S>>; FREAK_BANDS] = [Self::LEVELS[0].input, Self::LEVELS[1].input, Self::LEVELS[2].input, Self::LEVELS[3].input];
    const OUTS: [Param<Bands<S>>; FREAK_BANDS] = [Self::LEVELS[0].output, Self::LEVELS[1].output, Self::LEVELS[2].output, Self::LEVELS[3].output];
    const MIN_HZ: f64 = Self::MIN_CROSSOVER_HZ;
    const MAX_HZ: f64 = Self::MAX_CROSSOVER_HZ;
    const RATIO: f64 = Self::CROSSOVER_RATIO;

    fn count(&self) -> usize {
        Bands::count(self)
    }

    fn crossovers(&self) -> Crossovers {
        self.crossovers_hz
    }

    fn set_crossovers(&mut self, hz: Crossovers) {
        self.crossovers_hz = hz;
    }

    fn state(&self, band: usize) -> BandState {
        BandState::of(self.bands[band].on, self.bands[band].solo, self.bands[band].mute)
    }

    fn set_state(&mut self, band: usize, state: BandState) {
        let band = &mut self.bands[band];
        state.apply(&mut band.on, &mut band.solo, &mut band.mute);
    }

    fn reducing(&self, _: usize) -> bool {
        false
    }

    fn output_db(&self, band: usize) -> f64 {
        self.bands[band].output_db
    }

    fn split(&mut self, band: usize, hz: f64) -> bool {
        let count = Bands::count(self);
        if count >= SPLIT_BANDS {
            return false;
        }
        let ratio = Self::CROSSOVER_RATIO;
        let low = if band == 0 { Self::MIN_CROSSOVER_HZ } else { self.crossovers_hz[band - 1] * ratio };
        let high = if band + 1 == count { Self::MAX_CROSSOVER_HZ } else { self.crossovers_hz[band] / ratio };
        if low > high {
            return false;
        }
        self.bands.copy_within(band..count, band + 1);
        self.bands[band + 1].stage = self.bands[band].stage.parted();
        self.crossovers_hz.copy_within(band..count - 1, band + 1);
        self.crossovers_hz[band] = hz.clamp(low, high);
        self.band_count = count + 1;
        true
    }

    fn destroy(&mut self, gone: Collapsed) {
        let count = Bands::count(self);
        let survivors = self.bands.iter().zip(gone).take(count).filter(|(_, gone)| !gone).map(|(settings, _)| *settings);
        let mut bands = [Band::DEFAULT; SPLIT_BANDS];
        for (slot, settings) in bands.iter_mut().zip(survivors) {
            *slot = settings;
        }
        self.bands = bands;
        self.band_count = count - gone.iter().filter(|gone| **gone).count();
    }
}
