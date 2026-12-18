use super::sample_hold;
use std::f64::consts::PI;
use std::sync::OnceLock;

pub const STAIR_STEP: f64 = 2.0 / 3.0;
pub const TRI_SAW_PEAK: f64 = 0.25;
pub const TRI_SAW_RISE: f64 = 8.0;
pub const TRI_SAW_FALL: f64 = 8.0 / 3.0;
const SOFT_DRIVE: f64 = 4.0;
const SOFT_NORM: f64 = 1.000_671_150_401_682_5;
const ORGAN_HARMONICS: usize = 4;
const ORGAN_PEAK: f64 = 1.527_278_662_278_219_5;
const CHAOS_CYCLES: usize = 512;
const CHAOS_PER_CYCLE: usize = 256;
const CHAOS_PERIOD: f64 = 6.07;
const CHAOS_SETTLE: f64 = 200.0;
const CHAOS_STEPS_PER_SAMPLE: usize = 4;
const CHAOS_A: f64 = 0.2;
const CHAOS_B: f64 = 0.2;
const CHAOS_C: f64 = 5.7;

#[inline]
fn sine(phase: f64) -> f64 {
    (2.0 * PI * phase).sin()
}

#[inline]
pub fn saw(phase: f64) -> f64 {
    1.0 - 2.0 * phase
}

#[inline]
pub fn ramp(phase: f64) -> f64 {
    2.0 * phase - 1.0
}

#[inline]
pub fn half_sine(phase: f64) -> f64 {
    if phase < 0.5 { sine(phase) } else { 0.0 }
}

#[inline]
pub fn full_sine(phase: f64) -> f64 {
    sine(phase).abs()
}

#[inline]
pub fn sine_pulse(phase: f64) -> f64 {
    if phase < 0.5 { (4.0 * PI * phase).sin() } else { 0.0 }
}

#[inline]
pub fn parabola(phase: f64) -> f64 {
    let x = 2.0 * phase - 1.0;
    x * x
}

#[inline]
pub fn trapezoid(phase: f64) -> f64 {
    if phase < 0.25 {
        8.0 * phase - 1.0
    } else if phase < 0.5 {
        1.0
    } else if phase < 0.75 {
        5.0 - 8.0 * phase
    } else {
        -1.0
    }
}

#[inline]
pub fn double_saw(phase: f64) -> f64 {
    4.0 * (phase - 0.5 * (2.0 * phase).floor()) - 1.0
}

#[inline]
pub fn stair(phase: f64) -> f64 {
    STAIR_STEP * (4.0 * phase).floor() - 1.0
}

#[inline]
pub fn tri_saw(phase: f64) -> f64 {
    if phase < TRI_SAW_PEAK { TRI_SAW_RISE * phase - 1.0 } else { 1.0 - TRI_SAW_FALL * (phase - TRI_SAW_PEAK) }
}

#[inline]
pub fn soft_square(phase: f64) -> f64 {
    (SOFT_DRIVE * sine(phase)).tanh() * SOFT_NORM
}

#[inline]
pub fn organ(phase: f64) -> f64 {
    (1..=ORGAN_HARMONICS).map(|harmonic| (2.0 * PI * harmonic as f64 * phase).sin() / harmonic as f64).sum::<f64>() / ORGAN_PEAK
}

#[inline]
pub fn sine_cubed(phase: f64) -> f64 {
    let s = sine(phase);
    s * s * s
}

#[inline]
pub fn random(turns: f64, seed: u64) -> f64 {
    sample_hold(turns.floor() as i64, seed)
}

#[inline]
pub fn walk(turns: f64, seed: u64) -> f64 {
    let cycle = turns.floor();
    let (from, to) = (sample_hold(cycle as i64, seed), sample_hold(cycle as i64 + 1, seed));
    from + (to - from) * (0.5 - 0.5 * (PI * (turns - cycle)).cos())
}

#[inline]
pub fn chaos(turns: f64) -> f64 {
    let table = CHAOS.get_or_init(chaos_table);
    let position = turns.rem_euclid(CHAOS_CYCLES as f64) * CHAOS_PER_CYCLE as f64;
    let index = position as usize % table.len();
    let next = (index + 1) % table.len();
    let (a, b) = (f64::from(table[index]), f64::from(table[next]));
    a + (position - position.floor()) * (b - a)
}

pub fn ready() {
    CHAOS.get_or_init(chaos_table);
}

static CHAOS: OnceLock<Vec<f32>> = OnceLock::new();

fn chaos_table() -> Vec<f32> {
    let dt = CHAOS_PERIOD / (CHAOS_PER_CYCLE * CHAOS_STEPS_PER_SAMPLE) as f64;
    let mut state = [1.0, 1.0, 0.0];
    let step = |state: &mut [f64; 3]| {
        let f = |[x, y, z]: [f64; 3]| [-y - z, x + CHAOS_A * y, CHAOS_B + z * (x - CHAOS_C)];
        let k1 = f(*state);
        let k2 = f(std::array::from_fn(|i| state[i] + 0.5 * dt * k1[i]));
        let k3 = f(std::array::from_fn(|i| state[i] + 0.5 * dt * k2[i]));
        let k4 = f(std::array::from_fn(|i| state[i] + dt * k3[i]));
        for i in 0..3 {
            state[i] += dt / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
        }
    };
    for _ in 0..(CHAOS_SETTLE / dt) as usize {
        step(&mut state);
    }
    let mut table = Vec::with_capacity(CHAOS_CYCLES * CHAOS_PER_CYCLE);
    for _ in 0..CHAOS_CYCLES * CHAOS_PER_CYCLE {
        for _ in 0..CHAOS_STEPS_PER_SAMPLE {
            step(&mut state);
        }
        table.push(state[0]);
    }
    let mean = table.iter().sum::<f64>() / table.len() as f64;
    let peak = table.iter().fold(0.0f64, |peak, x| peak.max((x - mean).abs())).max(f64::EPSILON);
    table.iter().map(|x| ((x - mean) / peak) as f32).collect()
}
