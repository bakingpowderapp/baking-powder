use sdk::dsp::filter::Filter;
use sdk::dsp::noise::{white, xorshift32_after};
use sdk::dsp::svf::{Biquad, BiquadCoeffs, high_pass, low_pass};
use sdk::dsp::{self, DcBlock, Halfband, PitchShifter, Ring, db_to_gain, lp_coeff, one_pole_lp, widen, wrap};
use crate::bound::{Pace, Peak, Rider, shouldered};
use crate::lfo_shape::seconds;
use crate::params::Tank;
use crate::silence::Silence;
use crate::{Beat, Clock, Unit, params};
use std::f64::consts::{FRAC_1_SQRT_2, LN_10, PI};

const FS0: f64 = 29_761.0;
const DIFFUSER: [(usize, f32); 4] = [(142, 0.75), (107, 0.75), (379, 0.625), (277, 0.625)];
const G_MOD: f32 = -0.70;
const MOD_REACH: f32 = 0.9;
const WIDTH_SNAP: f32 = 1e-4;
const WANDER_HEADROOM: usize = 16;
const CROSS_HEADROOM: usize = 8;
const ARM_A: Geometry = Geometry { modulated: 672.0, delay1: 4453.0, decay: 1800.0, delay2: 3720.0, same: [353.0, 3627.0, 1228.0, 2673.0], cross: [1990.0, 187.0, 1066.0], wander: [(0.23, 0xA1A1_0001), (0.37, 0xA2A2_0002)], shimmer_seed: 0x1234_5677 };
const ARM_B: Geometry = Geometry { modulated: 908.0, delay1: 4217.0, decay: 2656.0, delay2: 3163.0, same: [266.0, 2974.0, 1913.0, 1996.0], cross: [2111.0, 335.0, 121.0], wander: [(0.29, 0xB1B1_0003), (0.41, 0xB2B2_0004)], shimmer_seed: 0x89AB_CDEF };
const PLATE_OUT: f32 = 0.6;
const WANDER_GLIDE_S: f64 = 1.5;
const FORGOTTEN: f64 = -133.0;
const RECALL_LEAST: f64 = 8.0;
const LINES: usize = 16;
const LINE_MS: [f64; LINES] = [11.3, 14.9, 18.7, 22.1, 25.9, 29.3, 33.7, 38.3, 43.1, 47.9, 53.3, 58.1, 63.7, 69.1, 75.7, 83.3];
const LINE_DIFFUSER_MS: [f64; LINES] = [1.1, 1.7, 2.3, 2.9, 3.7, 4.3, 5.1, 5.9, 1.3, 1.9, 2.7, 3.1, 3.9, 4.7, 5.3, 6.1];
const LINE_SIGNS: [f32; LINES] = [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0];
const LINE_SIDES: [f32; LINES] = [1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0];
const LINE_FLIPS: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0];
const LINE_TURN: usize = 5;
const LINE_WANDER: [(f64, u32); 2] = [(0.31, 0xC1C1_0005), (0.43, 0xC2C2_0006)];
const LATTICE_OUT: f32 = 0.34;
const LATTICE_SCALE: f32 = 0.25;
const SHIMMER_GRAIN_MS: f64 = 80.0;
const SHIMMER_JITTER_MS: f64 = 3.0;
const SHIMMER_WANDER_MS: f64 = 0.0625;
const BAND_Q: f64 = FRAC_1_SQRT_2;
const NYQUIST_GUARD: f64 = 0.45;
const DC_CUTOFF_HZ: f64 = 35.0;
const SMOOTH_S: f64 = 0.030;
const TANK_FADE_S: f64 = 0.1;
const TICKLE: f32 = 1e-20;
const FREEZE_SNAP: f64 = 0.9999;
const FREEZE_EPS: f32 = 1e-6;
const TAPS: usize = params::Reverb::TAPS;
const HOP: usize = 64;
const PLATE: usize = 0;
const HALL: usize = 1;
const IN_LOW: usize = 0;
const IN_HIGH: usize = 1;
const TAP_LOW: usize = 2;
const TAP_HIGH: usize = 3;
const CUTS: usize = 4;
const LOW_DAMP: usize = 0;
const HIGH_DAMP: usize = 1;

#[derive(Clone, Copy)]
struct Geometry {
    modulated: f32,
    delay1: f32,
    decay: f32,
    delay2: f32,
    same: [f32; 4],
    cross: [f32; 3],
    wander: [(f64, u32); 2],
    shimmer_seed: u32,
}

impl Geometry {
    fn scaled(&self, scale: f64) -> Geometry {
        let r = |base: f32| (f64::from(base) * scale).round() as f32;
        Geometry { modulated: r(self.modulated), delay1: r(self.delay1), decay: r(self.decay), delay2: r(self.delay2), same: self.same.map(r), cross: self.cross.map(r), ..*self }
    }

    fn total(&self) -> f32 {
        self.modulated + self.delay1 + self.decay + self.delay2
    }
}

#[derive(Clone, Copy, Default)]
struct Reader {
    y: f32,
}

impl Reader {
    fn passed(&mut self, ring: &Ring, delay: f64) -> f32 {
        let whole = delay.floor();
        let frac = delay - whole;
        let n = whole as usize;
        let y = if frac == 0.0 {
            ring.tap(n)
        } else if frac >= 0.5 {
            let eta = ((1.0 - frac) / (1.0 + frac)) as f32;
            eta * (ring.tap(n) - self.y) + ring.tap(n + 1)
        } else if n >= 2 {
            let reach = 1.0 + frac;
            let eta = ((1.0 - reach) / (1.0 + reach)) as f32;
            eta * (ring.tap(n - 1) - self.y) + ring.tap(n)
        } else {
            ring.linear(delay)
        };
        self.y = y;
        y
    }

    fn allpass(&mut self, ring: &mut Ring, delay: f64, g: f32, x: f32, loss: f32) -> f32 {
        let r = loss * self.passed(ring, delay);
        let v = x - g * r;
        ring.push(v);
        g * v + r
    }
}

fn lossy_allpass(ring: &mut Ring, delay: usize, g: f32, x: f32, loss: f32) -> f32 {
    let r = loss * ring.tap(delay);
    let v = x - g * r;
    ring.push(v);
    g * v + r
}

type Kept<const N: usize, T> = Option<([u64; N], T)>;

fn kept<const N: usize, T: Copy>(slot: &mut Kept<N, T>, inputs: [f64; N], make: impl FnOnce() -> T) -> T {
    let bits = inputs.map(f64::to_bits);
    match *slot {
        Some((kept, value)) if kept == bits => value,
        _ => {
            let value = make();
            *slot = Some((bits, value));
            value
        }
    }
}

fn quantized(x: f32, amount: f32) -> f32 {
    if amount > 0.0 { x + amount * (x.round() - x) } else { x }
}

fn eased(x: f32, target: f32, a: f32) -> f32 {
    let next = x + a * (target - x);
    if next == x && target == 0.0 { 0.0 } else { next }
}

fn stepped(level: f32, goal: f32, step: f32) -> f32 {
    if level < goal { (level + step).min(goal) } else { (level - step).max(goal) }
}

fn guarded(hz: f64, sample_rate: f64) -> f64 {
    hz.min(sample_rate * NYQUIST_GUARD)
}

fn hadamard(v: &mut [f32; LINES]) {
    let mut half = 1;
    while half < LINES {
        for start in (0..LINES).step_by(2 * half) {
            for i in start..start + half {
                let (x, y) = (v[i], v[i + half]);
                v[i] = x + y;
                v[i + half] = x - y;
            }
        }
        half *= 2;
    }
    for x in v.iter_mut() {
        *x *= LATTICE_SCALE;
    }
}

fn recalled(cycles: i64, whole: f64) -> i64 {
    let kept = if whole == 0.0 {
        RECALL_LEAST
    } else if whole > 0.0 && whole < 1.0 {
        (FORGOTTEN / whole.ln()).ceil().max(RECALL_LEAST)
    } else {
        return 0;
    };
    if kept >= cycles as f64 { 0 } else { cycles - kept as i64 }
}

struct Wander {
    seed: u32,
    rng: u32,
    period: usize,
    counter: usize,
    glide: f32,
    level: f32,
    target: f32,
}

impl Wander {
    fn new(seed: u32, period: usize, glide: f32) -> Wander {
        Wander { seed, rng: seed, period: period.max(1), counter: 0, glide, level: 0.0, target: 0.0 }
    }

    fn place(&mut self, frames: i64) {
        *self = Wander::new(self.seed, self.period, self.glide);
        if frames < 0 {
            self.counter = frames.unsigned_abs() as usize;
            return;
        }
        let (cycles, into) = (frames / self.period as i64, (frames % self.period as i64) as usize);
        let keep = f64::from(1.0 - self.glide);
        let whole = keep.powf(self.period as f64);
        let from = recalled(cycles, whole);
        self.rng = xorshift32_after(self.seed, from as u64);
        let mut level = 0.0;
        for _ in from..cycles {
            self.draw();
            level = f64::from(self.target) + (level - f64::from(self.target)) * whole;
        }
        if into > 0 {
            self.draw();
            level = f64::from(self.target) + (level - f64::from(self.target)) * keep.powf(into as f64);
            self.counter = self.period - into;
        }
        self.level = level as f32;
    }

    fn draw(&mut self) {
        self.target = white(&mut self.rng) as f32;
    }

    fn tick(&mut self) -> f32 {
        if self.counter == 0 {
            self.draw();
            self.counter = self.period;
        }
        self.counter -= 1;
        self.level += self.glide * (self.target - self.level);
        self.level
    }
}

fn wanders(spots: [(f64, u32); 2], sample_rate: f64) -> [Wander; 2] {
    let glide = dsp::smoothing(WANDER_GLIDE_S, sample_rate) as f32;
    spots.map(|(hz, seed)| Wander::new(seed, (sample_rate / hz) as usize, glide))
}

struct Allpass {
    ring: Ring,
    delay: usize,
    gain: f32,
}

impl Allpass {
    fn tick(&mut self, x: f32) -> f32 {
        self.ring.allpass(self.delay, self.gain, x)
    }

    fn tick_scaled(&mut self, x: f32, scale: f32) -> f32 {
        self.ring.allpass(((self.delay as f32 * scale).round() as usize).max(1), self.gain * scale, x)
    }
}

struct Delayed {
    rings: [Ring; 2],
    readers: [Reader; 2],
    fed: bool,
}

impl Delayed {
    fn new(sample_rate: f64) -> Delayed {
        let span = (params::Reverb::MAX_CROSS_MS * 0.001 * sample_rate).ceil() as usize + CROSS_HEADROOM;
        Delayed { rings: [Ring::new(span), Ring::new(span)], readers: [Reader::default(); 2], fed: false }
    }

    fn rest(&mut self) {
        if self.fed {
            for ring in &mut self.rings {
                ring.clear();
            }
            self.readers = [Reader::default(); 2];
            self.fed = false;
        }
    }

    fn crossed(&mut self, (l, r): (f32, f32), delay: f64, level: f32) -> (f32, f32) {
        self.fed = true;
        self.rings[0].push(l);
        self.rings[1].push(r);
        let at = delay + 1.0;
        let (far_l, far_r) = (self.readers[0].passed(&self.rings[0], at), self.readers[1].passed(&self.rings[1], at));
        (l + level * far_r, r + level * far_l)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Tap {
    delay: f32,
    level: f32,
    left: f32,
    right: f32,
    own: f32,
    far: f32,
}

impl Tap {
    fn pan(side: f64, cross: f64) -> (f32, f32, f32, f32) {
        let (right, left) = ((side as f32 + 1.0) * std::f32::consts::FRAC_PI_4).sin_cos();
        (left, right, (1.0 - cross as f32).sqrt(), (cross as f32).sqrt())
    }

    fn at(ms: f64, level: f64, (left, right, own, far): (f32, f32, f32, f32), sample_rate: f64) -> Tap {
        Tap { delay: (ms.clamp(0.0, params::Reverb::MAX_TAP_MS) * 0.001 * sample_rate) as f32, level: level as f32, left, right, own, far }
    }

    fn toward(&mut self, t: &Tap, a: f32) {
        self.delay += a * (t.delay - self.delay);
        self.level = eased(self.level, t.level, a);
        self.left += a * (t.left - self.left);
        self.right += a * (t.right - self.right);
        self.own += a * (t.own - self.own);
        self.far += a * (t.far - self.far);
    }

    fn settle(&mut self, t: &Tap) {
        if (t.far - self.far).abs() < WIDTH_SNAP {
            self.far = t.far;
            self.own = t.own;
        }
    }

    fn placed(&self, gain: f32, mid: f32, side: f32) -> (f32, f32) {
        if self.far == 0.0 {
            (gain * self.left * (mid + side), gain * self.right * (mid - side))
        } else {
            let (l, r) = (mid + side, mid - side);
            (gain * self.left * (self.own * l + self.far * r), gain * self.right * (self.own * r + self.far * l))
        }
    }
}

fn cut(stage: &mut Biquad, x: f32, coeffs: BiquadCoeffs, on: f32) -> f32 {
    if on == 0.0 {
        stage.reset();
        return x;
    }
    let y = stage.run(coeffs, f64::from(x)) as f32;
    x + on * (y - x)
}

#[derive(Default)]
struct Cuts {
    low: Biquad,
    high: Biquad,
}

impl Cuts {
    fn tick(&mut self, x: f32, coeffs: [BiquadCoeffs; 2], ons: [f32; 2]) -> f32 {
        let x = cut(&mut self.low, x, coeffs[0], ons[0]);
        cut(&mut self.high, x, coeffs[1], ons[1])
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Band {
    hz: f32,
    on: f32,
}

impl Band {
    fn low(hz: f64) -> Band {
        Band { hz: hz.max(Filter::MIN_HZ).ln() as f32, on: f32::from(u8::from(hz > Filter::MIN_HZ)) }
    }

    fn high(hz: f64) -> Band {
        Band { hz: hz.min(Filter::MAX_HZ).ln() as f32, on: f32::from(u8::from(hz < Filter::MAX_HZ)) }
    }

    fn toward(&mut self, t: &Band, a: f32) {
        self.hz += a * (t.hz - self.hz);
        self.on += a * (t.on - self.on);
    }

    fn settle(&mut self, t: &Band) {
        if (t.on - self.on).abs() < WIDTH_SNAP {
            self.on = t.on;
        }
    }

    fn hertz(&self) -> f64 {
        f64::from(self.hz).exp()
    }
}

#[derive(Clone, Copy, Default)]
struct Shades {
    high: f32,
    low: f32,
}

impl Shades {
    fn at(damps: &[Band; 2], rate: f32, samples: f64, sample_rate: f64) -> Shades {
        let spread = (-2.0 * f64::from(rate) * samples).exp_m1().max(0.0).sqrt();
        Shades { high: lp_coeff(damps[HIGH_DAMP].hertz() / spread, sample_rate), low: lp_coeff(damps[LOW_DAMP].hertz() * spread, sample_rate) }
    }
}

#[derive(Clone, Copy, Default)]
struct Damp {
    high: f32,
    low: f32,
}

impl Damp {
    fn tick(&mut self, x: f32, shades: &Shades, t: &Loop) -> f32 {
        self.high = one_pole_lp(x, shades.high * t.high, self.high);
        if t.low == 0.0 {
            self.low = 0.0;
            return self.high;
        }
        self.low = one_pole_lp(self.high, shades.low, self.low);
        self.high - t.low * self.low
    }
}

struct Shimmer {
    hp: Biquad,
    lp1: Biquad,
    lp2: Biquad,
    up: Halfband,
    down: Halfband,
    shifter: PitchShifter,
}

impl Shimmer {
    fn new(sample_rate: f64, seed: u32) -> Shimmer {
        Shimmer { hp: Biquad::default(), lp1: Biquad::default(), lp2: Biquad::default(), up: Halfband::default(), down: Halfband::default(), shifter: PitchShifter::new(sample_rate * 2.0, SHIMMER_GRAIN_MS, SHIMMER_JITTER_MS, seed) }
    }

    fn reset(&mut self) {
        self.hp.reset();
        self.lp1.reset();
        self.lp2.reset();
        self.up.reset();
        self.down.reset();
        self.shifter.reset();
    }

    fn tick(&mut self, x: f32, ratio: f32, band: &[BiquadCoeffs; 2]) -> f32 {
        let low = self.hp.run(band[0], f64::from(x));
        let banded = self.lp2.run(band[1], self.lp1.run(band[1], low)) as f32;
        let (up0, up1) = self.up.upsample(banded);
        let shifted0 = self.shifter.process(up0, ratio);
        let shifted1 = self.shifter.process(up1, ratio);
        self.down.downsample(shifted0, shifted1)
    }
}

struct Loop {
    rate: f32,
    diffusion: f32,
    depth: f32,
    size: f32,
    gate: f32,
    quant: f32,
    low: f32,
    high: f32,
}

impl Loop {
    fn lost(&self, samples: f64) -> f32 {
        (f64::from(self.rate) * samples).exp() as f32
    }
}

#[derive(Default)]
struct ArmReaders {
    modulated: Reader,
    delay1: Reader,
    decay: Reader,
    delay2: Reader,
    same: [Reader; 4],
    cross: [Reader; 3],
}

struct Arm {
    len: Geometry,
    modulated: Ring,
    delay1: Ring,
    decay: Ring,
    delay2: Ring,
    damp: Damp,
    shades: Shades,
    out: f32,
    wander: [Wander; 2],
    shimmer: Shimmer,
    readers: ArmReaders,
}

impl Arm {
    fn new(geometry: &Geometry, scale: f64, sample_rate: f64) -> Arm {
        let len = geometry.scaled(scale);
        let sway = (params::Reverb::MAX_MOD_DEPTH_MS * sample_rate / 1000.0).ceil() as usize + WANDER_HEADROOM;
        let room = |base: f32, headroom: usize| Ring::new((f64::from(base) * params::Reverb::MAX_SIZE) as usize + headroom);
        Arm {
            len,
            modulated: room(len.modulated, sway),
            delay1: room(len.delay1, 4),
            decay: room(len.decay, 4),
            delay2: room(len.delay2, 4),
            damp: Damp::default(),
            shades: Shades::default(),
            out: 0.0,
            wander: wanders(geometry.wander, sample_rate),
            shimmer: Shimmer::new(sample_rate, geometry.shimmer_seed),
            readers: ArmReaders::default(),
        }
    }

    fn clear(&mut self) {
        for ring in [&mut self.modulated, &mut self.delay1, &mut self.decay, &mut self.delay2] {
            ring.clear();
        }
        self.damp = Damp::default();
        self.out = 0.0;
        self.shimmer.reset();
        self.readers = ArmReaders::default();
    }

    fn place(&mut self, frames: i64) {
        for wander in &mut self.wander {
            wander.place(frames);
        }
    }

    fn feed(&self, t: &Loop) -> f32 {
        t.lost(f64::from(self.len.delay2 * t.size)) * self.out
    }

    fn tick(&mut self, input: f32, lfo: f32, wandering: Option<f32>, t: &Loop) -> (f32, f32) {
        let len = self.len;
        let at = |base: f32| f64::from(base * t.size);
        let r = &mut self.readers;
        let same = r.same[0].passed(&self.delay1, at(len.same[0])) + r.same[1].passed(&self.delay1, at(len.same[1])) - r.same[2].passed(&self.decay, at(len.same[2])) + r.same[3].passed(&self.delay2, at(len.same[3]));
        let cross = r.cross[0].passed(&self.delay1, at(len.cross[0])) + r.cross[1].passed(&self.decay, at(len.cross[1])) + r.cross[2].passed(&self.delay2, at(len.cross[2]));
        let swing = t.depth.min(len.modulated * t.size * MOD_REACH);
        let wander = self.wander[0].tick() + self.wander[1].tick();
        let motion = lfo * swing + wandering.map_or(0.0, |gain| gain * wander);
        let swayed = f64::from(quantized(len.modulated * t.size + motion, t.quant));
        let modulated = r.modulated.allpass(&mut self.modulated, swayed, G_MOD, input, t.lost(swayed));
        let first_at = f64::from(quantized(len.delay1 * t.size, t.quant));
        let first = r.delay1.passed(&self.delay1, first_at);
        self.delay1.push(modulated);
        let damped = t.lost(first_at) * self.damp.tick(first, &self.shades, t);
        let decay_at = f64::from(quantized(len.decay * t.size, t.quant));
        let diffused = r.decay.allpass(&mut self.decay, decay_at, t.diffusion, damped, t.lost(decay_at));
        self.out = r.delay2.passed(&self.delay2, f64::from(quantized(len.delay2 * t.size, t.quant)));
        self.delay2.push(diffused);
        (same, cross)
    }
}

struct Plate {
    a: Arm,
    b: Arm,
    rider: Rider,
    prepared: Option<[u64; 4]>,
}

impl Plate {
    fn new(scale: f64, sample_rate: f64) -> Plate {
        Plate { a: Arm::new(&ARM_A, scale, sample_rate), b: Arm::new(&ARM_B, scale, sample_rate), rider: Rider::OPEN, prepared: None }
    }

    fn clear(&mut self) {
        self.a.clear();
        self.b.clear();
        self.rider = Rider::OPEN;
    }

    fn round(&self) -> f32 {
        self.a.len.total() + self.b.len.total()
    }

    fn place(&mut self, frames: i64) {
        self.a.place(frames);
        self.b.place(frames);
    }

    fn quiet(&mut self) {
        self.a.shimmer.reset();
        self.b.shimmer.reset();
    }

    fn prepare(&mut self, t: &Loop, damps: &[Band; 2], sample_rate: f64) {
        let inputs = Some([t.rate, t.size, damps[LOW_DAMP].hz, damps[HIGH_DAMP].hz].map(|x| f64::from(x).to_bits()));
        if inputs == self.prepared {
            return;
        }
        self.prepared = inputs;
        for arm in [&mut self.a, &mut self.b] {
            arm.shades = Shades::at(damps, t.rate, f64::from(arm.len.total() * t.size), sample_rate);
        }
    }

    fn tick(&mut self, mid: f32, side: f32, shimmer: Option<(f32, f32)>, band: &[BiquadCoeffs; 2], lfo: (f32, f32), wandering: Option<f32>, t: &Loop, cap: f32, pace: &Pace) -> (f32, f32) {
        let hold = self.rider.gain();
        let (inject_a, inject_b) = match shimmer {
            Some((amount, ratio)) => {
                let pitched_a = self.a.shimmer.tick(hold * self.a.out, ratio, band);
                let pitched_b = self.b.shimmer.tick(hold * self.b.out, ratio, band);
                ((amount * pitched_b).tanh(), (amount * pitched_a).tanh())
            }
            None => (0.0, 0.0),
        };
        let in_a = t.gate * (mid - side + inject_a) + hold * self.b.feed(t);
        let in_b = t.gate * (mid + side + inject_b) + hold * self.a.feed(t);
        let (same_a, cross_a) = self.a.tick(in_a, lfo.0, wandering, t);
        let (same_b, cross_b) = self.b.tick(in_b, lfo.1, wandering, t);
        let (l, r) = (PLATE_OUT * (same_b - cross_a), PLATE_OUT * (same_a - cross_b));
        let hold = self.rider.ride(l.abs().max(r.abs()), cap, pace);
        (shouldered(hold * l, cap), shouldered(hold * r, cap))
    }
}

struct Line {
    ring: Ring,
    diffuser: Ring,
    length: f32,
    diffuser_delay: usize,
    gain: f32,
    diffuser_loss: f32,
    damp: Damp,
    shades: Shades,
    reader: Reader,
}

impl Line {
    fn new(index: usize, sample_rate: f64) -> Line {
        let length = LINE_MS[index] * sample_rate / 1000.0;
        let sway = (params::Reverb::MAX_MOD_DEPTH_MS * sample_rate / 1000.0).ceil() as usize + WANDER_HEADROOM;
        let diffuser_delay = (LINE_DIFFUSER_MS[index] * sample_rate / 1000.0).round() as usize;
        Line { ring: Ring::new((length * params::Reverb::MAX_SIZE) as usize + sway), diffuser: Ring::new(diffuser_delay + 4), length: length as f32, diffuser_delay, gain: 0.0, diffuser_loss: 1.0, damp: Damp::default(), shades: Shades::default(), reader: Reader::default() }
    }

    fn clear(&mut self) {
        self.ring.clear();
        self.diffuser.clear();
        self.damp = Damp::default();
        self.reader = Reader::default();
    }
}

struct Hall {
    lines: [Line; LINES],
    wander: [Wander; 2],
    shimmers: [Shimmer; 2],
    out: (f32, f32),
    rider: Rider,
    prepared: Option<[u64; 4]>,
}

impl Hall {
    fn new(sample_rate: f64) -> Hall {
        Hall {
            lines: std::array::from_fn(|index| Line::new(index, sample_rate)),
            wander: wanders(LINE_WANDER, sample_rate),
            shimmers: [ARM_A.shimmer_seed, ARM_B.shimmer_seed].map(|seed| Shimmer::new(sample_rate, seed)),
            out: (0.0, 0.0),
            rider: Rider::OPEN,
            prepared: None,
        }
    }

    fn clear(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        self.quiet();
        self.out = (0.0, 0.0);
        self.rider = Rider::OPEN;
    }

    fn round(&self) -> f32 {
        self.lines.iter().map(|line| line.length).fold(0.0, f32::max)
    }

    fn place(&mut self, frames: i64) {
        for wander in &mut self.wander {
            wander.place(frames);
        }
    }

    fn quiet(&mut self) {
        for shimmer in &mut self.shimmers {
            shimmer.reset();
        }
    }

    fn prepare(&mut self, t: &Loop, damps: &[Band; 2], sample_rate: f64) {
        let inputs = Some([t.rate, t.size, damps[LOW_DAMP].hz, damps[HIGH_DAMP].hz].map(|x| f64::from(x).to_bits()));
        if inputs == self.prepared {
            return;
        }
        self.prepared = inputs;
        for line in &mut self.lines {
            let outer = f64::from(line.length * t.size);
            let inner = line.diffuser_delay as f64;
            line.gain = t.lost(outer);
            line.diffuser_loss = t.lost(inner);
            line.shades = Shades::at(damps, t.rate, outer + inner, sample_rate);
        }
    }

    fn tick(&mut self, mid: f32, side: f32, shimmer: Option<(f32, f32)>, band: &[BiquadCoeffs; 2], lfo: (f32, f32), wandering: Option<f32>, t: &Loop, cap: f32, pace: &Pace) -> (f32, f32) {
        let inject = match shimmer {
            Some((amount, ratio)) => {
                let pitched_l = self.shimmers[0].tick(self.out.0, ratio, band);
                let pitched_r = self.shimmers[1].tick(self.out.1, ratio, band);
                ((amount * pitched_r).tanh(), (amount * pitched_l).tanh())
            }
            None => (0.0, 0.0),
        };
        let wander = self.wander[0].tick() + self.wander[1].tick();
        let slow = wandering.map_or(0.0, |gain| gain * wander);
        let mut read = [0f32; LINES];
        let (mut left, mut right) = (0.0, 0.0);
        for (index, line) in self.lines.iter_mut().enumerate() {
            let base = line.length * t.size;
            let motion = if index % 2 == 1 {
                let shape = [lfo.0, lfo.1, -lfo.0, -lfo.1][(index / 2) % 4];
                shape * t.depth.min(base * MOD_REACH) + slow
            } else {
                0.0
            };
            let tapped = line.reader.passed(&line.ring, f64::from(quantized(base + motion, t.quant)));
            let passed = line.damp.tick(line.gain * tapped, &line.shades, t);
            read[index] = passed;
            if LINE_SIDES[index] > 0.0 {
                left += LINE_SIGNS[index] * passed;
            } else {
                right += LINE_SIGNS[index] * passed;
            }
        }
        let (raw_l, raw_r) = (LATTICE_OUT * left, LATTICE_OUT * right);
        let hold = self.rider.ride(raw_l.abs().max(raw_r.abs()), cap, pace);
        for x in &mut read {
            *x *= hold;
        }
        hadamard(&mut read);
        for (index, line) in self.lines.iter_mut().enumerate() {
            let injected = if LINE_SIDES[index] > 0.0 { inject.0 } else { inject.1 };
            let mixed = LINE_FLIPS[index] * read[(index + LINE_TURN) % LINES];
            let fed = t.gate * LINE_SIGNS[index] * (mid + side * LINE_SIDES[index] + injected) + mixed;
            let diffused = lossy_allpass(&mut line.diffuser, line.diffuser_delay, t.diffusion, fed, line.diffuser_loss);
            line.ring.push(diffused);
        }
        self.out = (shouldered(hold * raw_l, cap), shouldered(hold * raw_r, cap));
        self.out
    }
}

struct Input {
    pre: Ring,
    reader: Reader,
    cuts: Cuts,
    dc: DcBlock,
    diffuser: [Allpass; 4],
}

impl Input {
    fn new(sample_rate: f64, scale: f64) -> Input {
        let reach = (params::Reverb::MAX_PRE_DELAY_MS.max(params::Reverb::MAX_TAP_MS) * 0.001 * sample_rate).ceil() as usize + 8;
        Input {
            pre: Ring::new(reach),
            reader: Reader::default(),
            cuts: Cuts::default(),
            dc: DcBlock::default(),
            diffuser: DIFFUSER.map(|(base, gain)| {
                let delay = (base as f64 * scale).round() as usize;
                Allpass { ring: Ring::new((delay + 4).max(32)), delay, gain }
            }),
        }
    }

    fn clear(&mut self) {
        self.pre.clear();
        self.reader = Reader::default();
        self.cuts = Cuts::default();
        self.dc = DcBlock::default();
        for allpass in &mut self.diffuser {
            allpass.ring.clear();
        }
    }

    fn entered(&mut self, at: f64, gain: f32, coeffs: [BiquadCoeffs; 2], ons: [f32; 2], dc_pole: f32, tickle: f32, spread: f32) -> f32 {
        let delayed = gain * self.reader.passed(&self.pre, at);
        let cut = self.cuts.tick(delayed, coeffs, ons);
        let blocked = self.dc.tick(cut, dc_pole);
        self.diffuser.iter_mut().fold(blocked + tickle, |x, allpass| if spread == 1.0 { allpass.tick(x) } else { allpass.tick_scaled(x, spread) })
    }
}

#[derive(Default)]
struct Derived {
    ratio: Kept<1, f32>,
    pans: [Kept<2, (f32, f32, f32, f32)>; TAPS],
    cuts: [Kept<1, BiquadCoeffs>; CUTS],
    band: [Kept<1, BiquadCoeffs>; 2],
}

impl Derived {
    fn cuts(&mut self, held: &Controls, sample_rate: f64) -> [BiquadCoeffs; CUTS] {
        std::array::from_fn(|index| {
            let hz = held.cuts[index].hertz();
            kept(&mut self.cuts[index], [hz], || if index % 2 == 0 { high_pass(guarded(hz, sample_rate), BAND_Q, sample_rate) } else { low_pass(guarded(hz, sample_rate), BAND_Q, sample_rate) })
        })
    }

    fn band(&mut self, held: &Controls, sample_rate: f64) -> [BiquadCoeffs; 2] {
        let [low, high] = held.band.map(|hz| f64::from(hz).exp());
        [kept(&mut self.band[0], [low], || high_pass(guarded(low, sample_rate), BAND_Q, sample_rate)), kept(&mut self.band[1], [high], || low_pass(guarded(high, sample_rate), BAND_Q, sample_rate))]
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Controls {
    pre_delay: f32,
    gain: f32,
    stereo: f32,
    cuts: [Band; CUTS],
    spread: f32,
    damps: [Band; 2],
    band: [f32; 2],
    rate: f32,
    diffusion: f32,
    size: f32,
    depth: f32,
    width: f32,
    mix: f32,
    forward: f32,
    shimmer: f32,
    ratio: f32,
    freeze: f64,
    taps: [Tap; TAPS],
    tap_gain: f32,
    tap_stereo: f32,
    tap_cross: f32,
    tap_cross_at: f32,
}

impl Controls {
    fn targets(p: &params::Reverb, wet: f32, clock: &Clock, sample_rate: f64, derived: &mut Derived) -> Controls {
        let ratio = kept(&mut derived.ratio, [p.shift], || (p.shift / 12.0).exp2() as f32);
        let taps = p.taps();
        Controls {
            pre_delay: (p.pre_delay_ms * 0.001 * sample_rate) as f32,
            gain: db_to_gain(p.gain_db) as f32,
            stereo: p.stereo as f32,
            cuts: [Band::low(p.low_cut.hz), Band::high(p.high_cut.hz), Band::low(p.tap_low_cut_hz), Band::high(p.tap_high_cut_hz)],
            spread: p.input_diffusion as f32,
            damps: [Band::low(p.low_damp_hz), Band::high(p.damping_hz)],
            band: [p.shimmer_low_hz, p.shimmer_high_hz].map(|hz| hz.ln() as f32),
            rate: (-3.0 * LN_10 / (p.decay_s.max(params::Reverb::MIN_DECAY_S) * sample_rate)) as f32,
            diffusion: p.diffusion as f32,
            size: p.size as f32,
            depth: (p.mod_depth * (sample_rate / 1000.0)) as f32,
            width: p.width as f32,
            mix: wet,
            forward: p.forward as f32,
            shimmer: p.shimmer as f32,
            ratio,
            freeze: if p.freeze { 1.0 } else { 0.0 },
            taps: std::array::from_fn(|index| {
                let (ms, synced, level, side, cross) = taps[index];
                Tap::at(synced.map_or(ms, |division| clock.ms(division)), level, kept(&mut derived.pans[index], [side, cross], || Tap::pan(side, cross)), sample_rate)
            }),
            tap_gain: db_to_gain(p.tap_gain_db) as f32,
            tap_stereo: p.tap_stereo as f32,
            tap_cross: p.tap_cross as f32,
            tap_cross_at: (p.tap_cross_ms * 0.001 * sample_rate) as f32,
        }
    }

    fn toward(&mut self, t: &Controls, a: f32) {
        self.pre_delay += a * (t.pre_delay - self.pre_delay);
        self.gain += a * (t.gain - self.gain);
        self.stereo += a * (t.stereo - self.stereo);
        for (band, target) in self.cuts.iter_mut().chain(&mut self.damps).zip(t.cuts.iter().chain(&t.damps)) {
            band.toward(target, a);
        }
        self.spread += a * (t.spread - self.spread);
        for (hz, target) in self.band.iter_mut().zip(&t.band) {
            *hz += a * (target - *hz);
        }
        self.rate += a * (t.rate - self.rate);
        self.diffusion += a * (t.diffusion - self.diffusion);
        self.size += a * (t.size - self.size);
        self.depth = eased(self.depth, t.depth, a);
        self.width += a * (t.width - self.width);
        self.mix += a * (t.mix - self.mix);
        self.forward += a * (t.forward - self.forward);
        self.shimmer += a * (t.shimmer - self.shimmer);
        self.ratio += a * (t.ratio - self.ratio);
        self.freeze += f64::from(a) * (t.freeze - self.freeze);
        for (tap, target) in self.taps.iter_mut().zip(&t.taps) {
            tap.toward(target, a);
        }
        self.tap_gain += a * (t.tap_gain - self.tap_gain);
        self.tap_stereo += a * (t.tap_stereo - self.tap_stereo);
        self.tap_cross += a * (t.tap_cross - self.tap_cross);
        self.tap_cross_at += a * (t.tap_cross_at - self.tap_cross_at);
    }

    fn settle(&mut self, t: &Controls) {
        if (t.stereo - self.stereo).abs() < WIDTH_SNAP {
            self.stereo = t.stereo;
        }
        if (t.tap_stereo - self.tap_stereo).abs() < WIDTH_SNAP {
            self.tap_stereo = t.tap_stereo;
        }
        if (t.spread - self.spread).abs() < WIDTH_SNAP {
            self.spread = t.spread;
        }
        if (t.tap_cross - self.tap_cross).abs() < WIDTH_SNAP {
            self.tap_cross = t.tap_cross;
        }
        for (band, target) in self.cuts.iter_mut().chain(&mut self.damps).zip(t.cuts.iter().chain(&t.damps)) {
            band.settle(target);
        }
        for (tap, target) in self.taps.iter_mut().zip(&t.taps) {
            tap.settle(target);
        }
    }

    fn tank(&self, freezing: bool, latched_size: &mut f32) -> Loop {
        let (low, high) = (self.damps[LOW_DAMP].on, self.damps[HIGH_DAMP].on);
        if !freezing {
            *latched_size = self.size;
            return Loop { rate: self.rate, diffusion: self.diffusion, depth: self.depth, size: self.size, gate: 1.0, quant: 0.0, low, high };
        }
        let f = self.freeze as f32;
        let open = 1.0 - f;
        Loop { rate: self.rate * open, diffusion: self.diffusion, depth: self.depth * open, size: self.size + f * (*latched_size - self.size), gate: open, quant: f, low: low * open, high: high * open }
    }

    fn ins(&self) -> [f32; 2] {
        [self.cuts[IN_LOW].on, self.cuts[IN_HIGH].on]
    }

    fn outs(&self) -> [f32; 2] {
        [self.cuts[TAP_LOW].on, self.cuts[TAP_HIGH].on]
    }

    fn tap_reach(&self) -> usize {
        let cross = if self.tap_cross > 0.0 { self.tap_cross_at } else { 0.0 };
        self.taps.iter().filter(|tap| tap.level > 0.0).map(|tap| (tap.delay + cross).ceil() as usize + 1).max().unwrap_or(0)
    }
}

fn alone(tank: Tank) -> ([f32; 2], [bool; 2]) {
    let mut levels = [0.0; 2];
    let mut live = [false; 2];
    levels[tank.index()] = 1.0;
    live[tank.index()] = true;
    (levels, live)
}

pub struct Reverb {
    sample_rate: f64,
    smoothing: f32,
    fade: f32,
    dc_pole: f32,
    mid: Input,
    side: Input,
    tank: Tank,
    plate: Plate,
    hall: Hall,
    levels: [f32; 2],
    live: [bool; 2],
    tap_cuts: [Cuts; 2],
    tap_readers: [[Reader; 2]; TAPS],
    tap_far: Delayed,
    tapped: bool,
    controls: Option<Controls>,
    held: Option<Controls>,
    derived: Derived,
    frozen_size: f32,
    held_frozen_size: f32,
    phase: f64,
    restart: bool,
    tickle: f32,
    shimmered: bool,
    until_hop: usize,
    frames: i64,
    adrift: bool,
    pace: Pace,
    peak: Peak,
    reach: usize,
    tap_reach: usize,
    silence: Silence,
}

impl Reverb {
    fn rest(&mut self) {
        self.clear();
        self.shimmered = false;
        self.controls = None;
        self.tickle = 1.0;
    }

    fn clear(&mut self) {
        self.mid.clear();
        self.side.clear();
        self.plate.clear();
        self.hall.clear();
        self.peak.clear();
        (self.levels, self.live) = alone(self.tank);
        self.quiet_taps();
    }

    fn quiet_taps(&mut self) {
        self.tap_cuts = Default::default();
        self.tap_readers = [[Reader::default(); 2]; TAPS];
        self.tap_far.rest();
        self.tapped = false;
    }

    fn place(&mut self, tank: Tank) {
        match tank {
            Tank::Plate => self.plate.place(self.frames),
            Tank::Hall => self.hall.place(self.frames),
        }
    }

    fn longest_reach(sample_rate: f64, plate: &Plate) -> usize {
        (params::Reverb::MAX_PRE_DELAY_MS * 0.001 * sample_rate + f64::from(plate.round()) * params::Reverb::MAX_SIZE).ceil() as usize
    }

    fn round(&self) -> f32 {
        match self.tank {
            Tank::Plate => self.plate.round(),
            Tank::Hall => self.hall.round(),
        }
    }

    fn empty(&mut self, tank: Tank) {
        match tank {
            Tank::Plate => self.plate.clear(),
            Tank::Hall => self.hall.clear(),
        }
    }
}

impl Unit for Reverb {
    type Params = params::Reverb;

    fn new(sample_rate: f64, _: usize) -> Reverb {
        let scale = sample_rate / FS0;
        let defaults = params::Reverb::DEFAULT;
        let (levels, live) = alone(defaults.tank);
        let plate = Plate::new(scale, sample_rate);
        let longest = Reverb::longest_reach(sample_rate, &plate);
        Reverb {
            sample_rate,
            smoothing: dsp::smoothing(SMOOTH_S, sample_rate) as f32,
            fade: (1.0 / (TANK_FADE_S * sample_rate)) as f32,
            dc_pole: lp_coeff(DC_CUTOFF_HZ, sample_rate),
            mid: Input::new(sample_rate, scale),
            side: Input::new(sample_rate, scale),
            tank: defaults.tank,
            plate,
            hall: Hall::new(sample_rate),
            levels,
            live,
            tap_cuts: Default::default(),
            tap_readers: [[Reader::default(); 2]; TAPS],
            tap_far: Delayed::new(sample_rate),
            tapped: false,
            controls: None,
            held: None,
            derived: Derived::default(),
            frozen_size: defaults.size as f32,
            held_frozen_size: defaults.size as f32,
            phase: 0.0,
            restart: true,
            tickle: 1.0,
            shimmered: false,
            until_hop: 0,
            frames: 0,
            adrift: true,
            pace: Pace::at(sample_rate),
            peak: Peak::new(longest),
            reach: 0,
            tap_reach: 0,
            silence: Silence::default(),
        }
    }

    fn restart(&mut self) {
        self.restart = true;
        if self.silence.lasting(self.sample_rate) && !self.holding() {
            self.rest();
        }
    }

    fn holding(&self) -> bool {
        self.controls.is_some_and(|z| z.freeze > f64::from(FREEZE_EPS))
    }

    fn reach(&self) -> Option<usize> {
        (!self.holding()).then_some(self.reach.max(self.tap_reach))
    }

    fn farthest(&self) -> usize {
        let taps = ((params::Reverb::MAX_TAP_MS + params::Reverb::MAX_CROSS_MS) * 0.001 * self.sample_rate).ceil() as usize + 1;
        Reverb::longest_reach(self.sample_rate, &self.plate).max(taps)
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &params::Reverb, wet: f32, clock: &Clock) {
        dsp::sanitize(l, r);
        let quiet = Silence::trailing(l, r);
        if self.restart {
            self.restart = false;
            self.until_hop = 0;
            self.begin(params, clock);
        }
        let n = l.len().min(r.len());
        let mut done = 0;
        while done < n {
            if self.until_hop == 0 {
                self.held = self.controls;
                self.held_frozen_size = self.frozen_size;
                self.until_hop = HOP;
            }
            let span = (n - done).min(self.until_hop);
            let clock = Clock { beat: clock.beat.map(|beat| Beat { since: beat.since + done as i64, ..beat }), ..*clock };
            self.span(&mut l[done..done + span], &mut r[done..done + span], params, wet, &clock);
            self.until_hop -= span;
            done += span;
        }
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}

impl Reverb {
    fn begin(&mut self, params: &params::Reverb, clock: &Clock) {
        let turns = seconds(clock) * params.mod_rate_hz;
        self.phase = turns - turns.floor();
        self.frames = clock.beat.map_or(0, |beat| (beat.at(0) * beat.frames_per_beat).round() as i64);
        self.adrift = true;
    }

    fn span(&mut self, l: &mut [f32], r: &mut [f32], params: &params::Reverb, wet: f32, clock: &Clock) {
        let sample_rate = self.sample_rate;
        let target = Controls::targets(params, wet, clock, sample_rate, &mut self.derived);
        if self.controls.is_none() {
            self.frozen_size = target.size;
            self.held_frozen_size = target.size;
            self.tank = params.tank;
            (self.levels, self.live) = alone(self.tank);
        }
        if params.tank != self.tank {
            self.tank = params.tank;
            if !self.live[self.tank.index()] {
                self.live[self.tank.index()] = true;
                self.place(self.tank);
            }
        }
        if self.adrift {
            self.plate.place(self.frames);
            self.hall.place(self.frames);
            self.adrift = false;
        }
        let step = params.mod_rate_hz / sample_rate;
        let a = self.smoothing;
        let mut z = self.controls.unwrap_or(target);
        let held = self.held.unwrap_or(target);
        let tapping = params.tapping() || held.taps.iter().any(|tap| tap.level > 0.0);
        let mut frozen_size = self.frozen_size;
        let mut latched = self.held_frozen_size;
        let shaped = held.tank(held.freeze > f64::from(FREEZE_EPS) || target.freeze > 0.0, &mut latched);
        if self.live[PLATE] {
            self.plate.prepare(&shaped, &held.damps, sample_rate);
        }
        if self.live[HALL] {
            self.hall.prepare(&shaped, &held.damps, sample_rate);
        }
        let cuts = self.derived.cuts(&held, sample_rate);
        let band = self.derived.band(&held, sample_rate);
        let (ins, outs) = ([cuts[IN_LOW], cuts[IN_HIGH]], [cuts[TAP_LOW], cuts[TAP_HIGH]]);
        let current = self.tank.index();
        let wander_reach = (SHIMMER_WANDER_MS * sample_rate / 1000.0) as f32;
        let round = self.round();
        let mut phase = self.phase;
        let mut tickle = self.tickle;
        let mut shimmered = self.shimmered;
        let mut blew_up = false;
        let mut settled = None;
        for i in 0..l.len() {
            let fresh;
            let t: &Loop = match &settled {
                Some(t) => t,
                None => {
                    let before = if i == 0 { Some(z) } else { None };
                    z.toward(&target, a);
                    if target.freeze == 1.0 && z.freeze > FREEZE_SNAP {
                        z.freeze = 1.0;
                    }
                    z.settle(&target);
                    let t = z.tank(z.freeze > f64::from(FREEZE_EPS) || target.freeze > 0.0, &mut frozen_size);
                    if before == Some(z) {
                        settled.insert(t)
                    } else {
                        fresh = t;
                        &fresh
                    }
                }
            };
            let shimmering = z.shimmer > FREEZE_EPS || target.shimmer > 0.0;
            if shimmered && !shimmering {
                self.plate.quiet();
                self.hall.quiet();
            }
            shimmered = shimmering;

            let (dry_l, dry_r) = (l[i], r[i]);
            self.reach = (z.pre_delay + round * t.size).ceil() as usize;
            let cap = self.pace.loop_ceiling(self.peak.hear(dry_l.abs().max(dry_r.abs()), self.reach, &self.pace));
            self.mid.pre.push(0.5 * (dry_l + dry_r));
            self.side.pre.push(0.5 * (dry_l - dry_r));
            let base = f64::from(z.pre_delay) + 1.0;
            tickle = -tickle;
            let mid = self.mid.entered(base, z.gain, ins, z.ins(), self.dc_pole, tickle * TICKLE, z.spread);
            let side = self.side.entered(base, z.gain * z.stereo, ins, z.ins(), self.dc_pole, tickle * TICKLE, z.spread);

            let lfo = if t.depth == 0.0 { (0.0, 0.0) } else { ((2.0 * PI * phase) as f32).sin_cos() };
            phase = wrap(phase + step);
            let wandering = shimmering.then_some(wander_reach * z.shimmer * t.gate);
            let shimmer = shimmering.then_some((z.shimmer, z.ratio));
            let (mut tank_l, mut tank_r) = (0.0, 0.0);
            for (index, tank) in Tank::ALL.iter().enumerate() {
                if !self.live[index] {
                    continue;
                }
                let level = stepped(self.levels[index], f32::from(u8::from(index == current)), self.fade);
                self.levels[index] = level;
                if level == 0.0 {
                    self.live[index] = false;
                    self.empty(*tank);
                    continue;
                }
                let (x, y) = match tank {
                    Tank::Plate => self.plate.tick(level * mid, level * side, shimmer, &band, lfo, wandering, t, cap, &self.pace),
                    Tank::Hall => self.hall.tick(level * mid, level * side, shimmer, &band, lfo, wandering, t, cap, &self.pace),
                };
                tank_l += level * x;
                tank_r += level * y;
            }

            let (tap_l, tap_r) = if tapping {
                self.tapped = true;
                let (sum_l, sum_r) = z.taps.iter().zip(&mut self.tap_readers).fold((0.0, 0.0), |(sum_l, sum_r), (tap, [mid_reader, side_reader])| {
                    let at = f64::from(tap.delay) + 1.0;
                    let mid = mid_reader.passed(&self.mid.pre, at);
                    let side = z.tap_stereo * side_reader.passed(&self.side.pre, at);
                    let (to_l, to_r) = tap.placed(tap.level * t.gate, mid, side);
                    (sum_l + to_l, sum_r + to_r)
                });
                let (sum_l, sum_r) = if z.tap_cross > 0.0 || target.tap_cross > 0.0 {
                    self.tap_far.crossed((sum_l, sum_r), f64::from(z.tap_cross_at), z.tap_cross)
                } else {
                    self.tap_far.rest();
                    (sum_l, sum_r)
                };
                (self.tap_cuts[0].tick(z.tap_gain * sum_l, outs, z.outs()), self.tap_cuts[1].tick(z.tap_gain * sum_r, outs, z.outs()))
            } else {
                if self.tapped {
                    self.quiet_taps();
                }
                (0.0, 0.0)
            };

            let (wet_l, wet_r) = widen(tank_l, tank_r, z.width);
            blew_up |= !wet_l.is_finite() || !wet_r.is_finite() || !tap_l.is_finite() || !tap_r.is_finite();
            let dry = 1.0 - z.mix;
            l[i] = dsp::finite(dry * dry_l + z.mix * (z.forward * wet_l + tap_l));
            r[i] = dsp::finite(dry * dry_r + z.mix * (z.forward * wet_r + tap_r));
        }
        self.tap_reach = if tapping { z.tap_reach().max(target.tap_reach()).max(held.tap_reach()) } else { 0 };
        self.controls = Some(z);
        self.frozen_size = frozen_size;
        self.phase = phase;
        self.tickle = tickle;
        self.shimmered = shimmered;
        self.frames += l.len() as i64;
        if blew_up {
            self.clear();
        }
    }
}
