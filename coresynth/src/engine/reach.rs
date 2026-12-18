use crate::params::Modulation;

#[derive(Clone, Copy, Debug)]
pub(super) struct Reach {
    pub(super) pan: f64,
    pub(super) width: f64,
}

impl Reach {
    pub(super) fn of(modulation: &Modulation) -> Reach {
        Reach { pan: modulation.pan, width: modulation.pulse_width }
    }

    pub(super) fn at(&self, modulation: f64) -> Reach {
        Reach { pan: self.pan * modulation, width: self.width * modulation }
    }
}
