use crate::params::Shape;
use sdk::dsp::wave::{chaos, ramp, random, saw, walk};
use sdk::dsp::{square, triangle};
use sdk::face::Drawn;
use std::f64::consts::TAU;

pub fn sway(shape: Shape, turns: f64, seed: u64, drawn: &Drawn) -> f64 {
    let turn = turns - turns.floor();
    match shape {
        Shape::Sine => (TAU * turns).sin(),
        Shape::Triangle => triangle(turns + 0.75),
        Shape::Saw => saw(turn),
        Shape::Ramp => ramp(turn),
        Shape::Square => square(turns),
        Shape::Random => random(turns, seed),
        Shape::Walk => walk(turns, seed),
        Shape::Chaos => chaos(turns),
        Shape::Drawn => 2.0 * drawn.value_at(turns) - 1.0,
    }
}
