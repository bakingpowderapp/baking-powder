use crate::Clock;
use crate::bands::{Engine, Multiband};
use crate::params::Chain;

pub struct Thru;

impl Engine for Thru {
    type Stage = Chain;

    fn new(_: f64, _: usize) -> Thru {
        Thru
    }

    fn clear(&mut self) {}

    fn restart(&mut self) {}

    fn process(&mut self, _: &mut [f32], _: &mut [f32], _: &Chain, _: f32, _: &Clock) {}
}

pub type Parallel = Multiband<Thru>;
