use crate::lfo_shape::{Join, seconds};
use crate::params::{self, ReverbNTank};
use crate::silence::Silence;
use crate::{Clock, Unit};
use sdk::dsp::cut::{Corner, Cut, Warped};
use sdk::dsp::{self, DcBlock, Mix, Ring, lp_coeff, one_pole_lp, settle, wrap};
use sdk::param::high_cut_off;
use std::f64::consts::{LN_10, PI};

const FS0: f64 = 29_761.0;
const DIFFUSER: [(usize, f32); 4] = [(142, 0.75), (107, 0.75), (379, 0.625), (277, 0.625)];
const G_MOD: f32 = -0.70;
const MOD_REACH: f32 = 0.9;
const MOD_RATE_HZ: f64 = 0.7;
const SWAY_PAD: usize = 16;
const READ_PAD: usize = 8;
const ARM_A: Geometry = Geometry { modulated: 672.0, delay1: 4453.0, decay: 1800.0, delay2: 3720.0, same: [353.0, 3627.0, 1228.0, 2673.0], cross: [1990.0, 187.0, 1066.0] };
const ARM_B: Geometry = Geometry { modulated: 908.0, delay1: 4217.0, decay: 2656.0, delay2: 3163.0, same: [266.0, 2974.0, 1913.0, 1996.0], cross: [2111.0, 335.0, 121.0] };
const PLATE_OUT: f32 = 0.6;
const LINES: usize = 16;
const LINE_MS: [f64; LINES] = [11.3, 14.9, 18.7, 22.1, 25.9, 29.3, 33.7, 38.3, 43.1, 47.9, 53.3, 58.1, 63.7, 69.1, 75.7, 83.3];
const LINE_DIFFUSER_MS: [f64; LINES] = [1.1, 1.7, 2.3, 2.9, 3.7, 4.3, 5.1, 5.9, 1.3, 1.9, 2.7, 3.1, 3.9, 4.7, 5.3, 6.1];
const LINE_SIGNS: [f32; LINES] = [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0];
const LINE_SIDES: [f32; LINES] = [1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0];
const LINE_FLIPS: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0];
const LINE_TURN: usize = 5;
const HALL_OUT: f32 = 0.34;
const LATTICE_SCALE: f32 = 0.25;
const DC_CUTOFF_HZ: f64 = 35.0;
const GLIDE_SECONDS: f64 = 0.030;
const TANK_FADE_SECONDS: f64 = 0.1;
const ON_SNAP: f32 = 1e-4;
const TICKLE: f32 = 1e-20;
const HOP: usize = 64;
const PLATE: usize = 0;
const HALL: usize = 1;

#[derive(Clone, Copy)]
struct Geometry {
    modulated: f32,
    delay1: f32,
    decay: f32,
    delay2: f32,
    same: [f32; 4],
    cross: [f32; 3],
}

impl Geometry {
    fn scaled(&self, scale: f64) -> Geometry {
        let r = |base: f32| (f64::from(base) * scale).round() as f32;
        Geometry { modulated: r(self.modulated), delay1: r(self.delay1), decay: r(self.decay), delay2: r(self.delay2), same: self.same.map(r), cross: self.cross.map(r) }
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

fn stepped(level: f32, goal: f32, step: f32) -> f32 {
    if level < goal { (level + step).min(goal) } else { (level - step).max(goal) }
}

fn alone(tank: ReverbNTank) -> ([f32; 2], [bool; 2]) {
    let mut levels = [0.0; 2];
    let mut live = [false; 2];
    levels[tank.index()] = 1.0;
    live[tank.index()] = true;
    (levels, live)
}

#[derive(Clone, Copy)]
struct Damping {
    hz: f32,
    on: f32,
}

impl Damping {
    fn at(hz: f64) -> Damping {
        Damping { hz: hz.min(params::ReverbN::MAX_DAMPING_HZ).ln() as f32, on: f32::from(u8::from(!high_cut_off(hz))) }
    }

    fn toward(&mut self, target: &Damping, a: f32) {
        self.hz += a * (target.hz - self.hz);
        self.on += a * (target.on - self.on);
        if (target.on - self.on).abs() < ON_SNAP {
            self.on = target.on;
        }
    }

    fn hertz(&self) -> f64 {
        f64::from(self.hz).exp()
    }

    fn shade(&self, rate: f32, samples: f64, sample_rate: f64) -> f32 {
        let spread = (-2.0 * f64::from(rate) * samples).exp_m1().max(0.0).sqrt();
        lp_coeff(self.hertz() / spread, sample_rate)
    }
}

#[derive(Clone, Copy, Default)]
struct Damp {
    y: f32,
}

impl Damp {
    fn tick(&mut self, x: f32, shade: f32, t: &Loop) -> f32 {
        self.y = one_pole_lp(x, shade * t.high, self.y);
        self.y
    }
}

#[derive(Clone, Copy)]
struct Loop {
    rate: f32,
    diffusion: f32,
    depth: f32,
    size: f32,
    high: f32,
}

impl Loop {
    fn lost(&self, samples: f64) -> f32 {
        (f64::from(self.rate) * samples).exp() as f32
    }
}

#[derive(Clone, Copy)]
struct Cuts {
    low: Warped,
    high: Warped,
}

#[derive(Clone, Copy)]
struct Knobs {
    pre_delay: f32,
    low_cut: Corner,
    high_cut: Corner,
    damping: Damping,
    rate: f32,
    diffusion: f32,
    size: f32,
    depth: f32,
}

impl Knobs {
    fn of(p: &params::ReverbN, sample_rate: f64) -> Knobs {
        Knobs {
            pre_delay: (p.pre_delay_ms.clamp(0.0, params::ReverbN::MAX_PRE_DELAY_MS) * 0.001 * sample_rate) as f32,
            low_cut: Corner::low(p.low_cut_hz, p.low_cut_slope),
            high_cut: Corner::high(p.high_cut_hz, p.high_cut_slope),
            damping: Damping::at(p.damping_hz),
            rate: (-3.0 * LN_10 / (p.decay_s.max(params::ReverbN::MIN_DECAY_S) * sample_rate)) as f32,
            diffusion: p.diffusion as f32,
            size: p.size.clamp(params::ReverbN::MIN_SIZE, params::ReverbN::MAX_SIZE) as f32,
            depth: (p.mod_depth_ms.clamp(0.0, params::ReverbN::MAX_MOD_DEPTH_MS) * (sample_rate / 1000.0)) as f32,
        }
    }

    fn toward(&mut self, target: &Knobs, a: f64) {
        let b = a as f32;
        self.pre_delay += b * (target.pre_delay - self.pre_delay);
        self.low_cut.glide(&target.low_cut, a);
        self.high_cut.glide(&target.high_cut, a);
        self.damping.toward(&target.damping, b);
        self.rate += b * (target.rate - self.rate);
        self.diffusion += b * (target.diffusion - self.diffusion);
        self.size += b * (target.size - self.size);
        self.depth = settle(self.depth, target.depth, b);
    }

    fn tank(&self) -> Loop {
        Loop { rate: self.rate, diffusion: self.diffusion, depth: self.depth, size: self.size, high: self.damping.on }
    }

    fn cuts(&self, sample_rate: f64) -> Cuts {
        Cuts { low: self.low_cut.warped(sample_rate), high: self.high_cut.warped(sample_rate) }
    }
}

type Prepared = Option<[u32; 3]>;

fn preparing(t: &Loop, damping: &Damping, prepared: &mut Prepared) -> bool {
    let inputs = Some([t.rate, t.size, damping.hz].map(f32::to_bits));
    let fresh = inputs != *prepared;
    *prepared = inputs;
    fresh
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
    shade: f32,
    out: f32,
    readers: ArmReaders,
}

impl Arm {
    fn new(geometry: &Geometry, scale: f64, sample_rate: f64) -> Arm {
        let len = geometry.scaled(scale);
        let sway = (params::ReverbN::MAX_MOD_DEPTH_MS * sample_rate / 1000.0).ceil() as usize + SWAY_PAD;
        let room = |base: f32, pad: usize| Ring::new((f64::from(base) * params::ReverbN::MAX_SIZE) as usize + pad);
        Arm {
            len,
            modulated: room(len.modulated, sway),
            delay1: room(len.delay1, 4),
            decay: room(len.decay, 4),
            delay2: room(len.delay2, 4),
            damp: Damp::default(),
            shade: 0.0,
            out: 0.0,
            readers: ArmReaders::default(),
        }
    }

    fn clear(&mut self) {
        for ring in [&mut self.modulated, &mut self.delay1, &mut self.decay, &mut self.delay2] {
            ring.clear();
        }
        self.damp = Damp::default();
        self.out = 0.0;
        self.readers = ArmReaders::default();
    }

    fn feed(&self, t: &Loop) -> f32 {
        t.lost(f64::from(self.len.delay2 * t.size)) * self.out
    }

    fn tick(&mut self, input: f32, lfo: f32, t: &Loop) -> (f32, f32) {
        let len = self.len;
        let at = |base: f32| f64::from(base * t.size);
        let r = &mut self.readers;
        let same = r.same[0].passed(&self.delay1, at(len.same[0])) + r.same[1].passed(&self.delay1, at(len.same[1])) - r.same[2].passed(&self.decay, at(len.same[2])) + r.same[3].passed(&self.delay2, at(len.same[3]));
        let cross = r.cross[0].passed(&self.delay1, at(len.cross[0])) + r.cross[1].passed(&self.decay, at(len.cross[1])) + r.cross[2].passed(&self.delay2, at(len.cross[2]));
        let swing = t.depth.min(len.modulated * t.size * MOD_REACH);
        let swayed = f64::from(len.modulated * t.size + lfo * swing);
        let modulated = r.modulated.allpass(&mut self.modulated, swayed, G_MOD, input, t.lost(swayed));
        let first_at = at(len.delay1);
        let first = r.delay1.passed(&self.delay1, first_at);
        self.delay1.push(modulated);
        let damped = t.lost(first_at) * self.damp.tick(first, self.shade, t);
        let decay_at = at(len.decay);
        let diffused = r.decay.allpass(&mut self.decay, decay_at, t.diffusion, damped, t.lost(decay_at));
        self.out = r.delay2.passed(&self.delay2, at(len.delay2));
        self.delay2.push(diffused);
        (same, cross)
    }
}

struct Plate {
    a: Arm,
    b: Arm,
    prepared: Prepared,
}

impl Plate {
    fn new(scale: f64, sample_rate: f64) -> Plate {
        Plate { a: Arm::new(&ARM_A, scale, sample_rate), b: Arm::new(&ARM_B, scale, sample_rate), prepared: None }
    }

    fn clear(&mut self) {
        self.a.clear();
        self.b.clear();
    }

    fn round(&self) -> f32 {
        self.a.len.total() + self.b.len.total()
    }

    fn prepare(&mut self, t: &Loop, damping: &Damping, sample_rate: f64) {
        if !preparing(t, damping, &mut self.prepared) {
            return;
        }
        for arm in [&mut self.a, &mut self.b] {
            arm.shade = damping.shade(t.rate, f64::from(arm.len.total() * t.size), sample_rate);
        }
    }

    fn tick(&mut self, mid: f32, side: f32, lfo: (f32, f32), t: &Loop) -> (f32, f32) {
        let in_a = mid - side + self.b.feed(t);
        let in_b = mid + side + self.a.feed(t);
        let (same_a, cross_a) = self.a.tick(in_a, lfo.0, t);
        let (same_b, cross_b) = self.b.tick(in_b, lfo.1, t);
        (PLATE_OUT * (same_b - cross_a), PLATE_OUT * (same_a - cross_b))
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
    shade: f32,
    reader: Reader,
}

impl Line {
    fn new(index: usize, sample_rate: f64) -> Line {
        let length = LINE_MS[index] * sample_rate / 1000.0;
        let sway = (params::ReverbN::MAX_MOD_DEPTH_MS * sample_rate / 1000.0).ceil() as usize + SWAY_PAD;
        let diffuser_delay = (LINE_DIFFUSER_MS[index] * sample_rate / 1000.0).round() as usize;
        Line {
            ring: Ring::new((length * params::ReverbN::MAX_SIZE) as usize + sway),
            diffuser: Ring::new(diffuser_delay + 4),
            length: length as f32,
            diffuser_delay,
            gain: 0.0,
            diffuser_loss: 1.0,
            damp: Damp::default(),
            shade: 0.0,
            reader: Reader::default(),
        }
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
    prepared: Prepared,
}

impl Hall {
    fn new(sample_rate: f64) -> Hall {
        Hall { lines: std::array::from_fn(|index| Line::new(index, sample_rate)), prepared: None }
    }

    fn clear(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
    }

    fn round(&self) -> f32 {
        self.lines.iter().map(|line| line.length).fold(0.0, f32::max)
    }

    fn prepare(&mut self, t: &Loop, damping: &Damping, sample_rate: f64) {
        if !preparing(t, damping, &mut self.prepared) {
            return;
        }
        for line in &mut self.lines {
            let outer = f64::from(line.length * t.size);
            let inner = line.diffuser_delay as f64;
            line.gain = t.lost(outer);
            line.diffuser_loss = t.lost(inner);
            line.shade = damping.shade(t.rate, outer + inner, sample_rate);
        }
    }

    fn tick(&mut self, mid: f32, side: f32, lfo: (f32, f32), t: &Loop) -> (f32, f32) {
        let mut read = [0f32; LINES];
        let (mut left, mut right) = (0.0, 0.0);
        for (index, line) in self.lines.iter_mut().enumerate() {
            let base = line.length * t.size;
            let motion = if index % 2 == 1 { [lfo.0, lfo.1, -lfo.0, -lfo.1][(index / 2) % 4] * t.depth.min(base * MOD_REACH) } else { 0.0 };
            let tapped = line.reader.passed(&line.ring, f64::from(base + motion));
            let passed = line.damp.tick(line.gain * tapped, line.shade, t);
            read[index] = passed;
            if LINE_SIDES[index] > 0.0 {
                left += LINE_SIGNS[index] * passed;
            } else {
                right += LINE_SIGNS[index] * passed;
            }
        }
        hadamard(&mut read);
        for (index, line) in self.lines.iter_mut().enumerate() {
            let mixed = LINE_FLIPS[index] * read[(index + LINE_TURN) % LINES];
            let fed = LINE_SIGNS[index] * (mid + side * LINE_SIDES[index]) + mixed;
            let diffused = lossy_allpass(&mut line.diffuser, line.diffuser_delay, t.diffusion, fed, line.diffuser_loss);
            line.ring.push(diffused);
        }
        (HALL_OUT * left, HALL_OUT * right)
    }
}

struct Allpass {
    ring: Ring,
    delay: usize,
    gain: f32,
}

struct Input {
    pre: Ring,
    reader: Reader,
    low_cut: Cut,
    high_cut: Cut,
    dc: DcBlock,
    diffuser: [Allpass; 4],
}

impl Input {
    fn new(sample_rate: f64, scale: f64) -> Input {
        let reach = (params::ReverbN::MAX_PRE_DELAY_MS * 0.001 * sample_rate).ceil() as usize + READ_PAD;
        Input {
            pre: Ring::new(reach),
            reader: Reader::default(),
            low_cut: Cut::LOW,
            high_cut: Cut::HIGH,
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
        self.low_cut = Cut::LOW;
        self.high_cut = Cut::HIGH;
        self.dc = DcBlock::default();
        for allpass in &mut self.diffuser {
            allpass.ring.clear();
        }
    }

    fn entered(&mut self, at: f64, cuts: &Cuts, dc_pole: f32, tickle: f32) -> f32 {
        let delayed = self.reader.passed(&self.pre, at);
        let cut = self.high_cut.tick(self.low_cut.tick(f64::from(delayed), &cuts.low), &cuts.high) as f32;
        let blocked = self.dc.tick(cut, dc_pole);
        self.diffuser.iter_mut().fold(blocked + tickle, |x, allpass| allpass.ring.allpass(allpass.delay, allpass.gain, x))
    }
}

pub struct ReverbN {
    sample_rate: f64,
    glide: f64,
    fade: f32,
    dc_pole: f32,
    mid: Input,
    side: Input,
    tank: ReverbNTank,
    plate: Plate,
    hall: Hall,
    levels: [f32; 2],
    live: [bool; 2],
    knobs: Option<Knobs>,
    held: Option<Knobs>,
    phase: Option<f64>,
    join: Join,
    joining: bool,
    mix: Mix,
    forward: Mix,
    tickle: f32,
    until_hop: usize,
    reach: usize,
    silence: Silence,
    broken: bool,
}

impl ReverbN {
    fn rest(&mut self) {
        self.mid.clear();
        self.side.clear();
        self.plate.clear();
        self.hall.clear();
        (self.levels, self.live) = alone(self.tank);
        (self.knobs, self.held, self.phase, self.join, self.joining) = (None, None, None, Join::default(), false);
        self.mix = Mix::new(self.sample_rate);
        self.forward = Mix::new(self.sample_rate);
        self.tickle = TICKLE;
        self.broken = false;
    }

    fn empty(&mut self, index: usize) {
        if index == PLATE {
            self.plate.clear();
        } else {
            self.hall.clear();
        }
    }

    fn round(&self) -> f32 {
        match self.tank {
            ReverbNTank::Plate => self.plate.round(),
            ReverbNTank::Hall => self.hall.round(),
        }
    }

    fn begin(&mut self, clock: &Clock) -> f64 {
        let phase = match self.phase {
            Some(phase) if !self.joining => phase,
            was => {
                let turns = seconds(clock) * MOD_RATE_HZ;
                let now = turns - turns.floor();
                if let Some(was) = was {
                    self.join.begin(was, now, self.sample_rate);
                }
                now
            }
        };
        self.joining = false;
        phase
    }

    fn span(&mut self, l: &mut [f32], r: &mut [f32], p: &params::ReverbN, wet: f32, phase: &mut f64) {
        let sample_rate = self.sample_rate;
        let target = Knobs::of(p, sample_rate);
        if self.knobs.is_none() {
            self.tank = p.tank;
            (self.levels, self.live) = alone(self.tank);
        }
        if p.tank != self.tank {
            self.tank = p.tank;
            self.live[self.tank.index()] = true;
        }
        let mut z = self.knobs.unwrap_or(target);
        let held = self.held.unwrap_or(target);
        let shaped = held.tank();
        if self.live[PLATE] {
            self.plate.prepare(&shaped, &held.damping, sample_rate);
        }
        if self.live[HALL] {
            self.hall.prepare(&shaped, &held.damping, sample_rate);
        }
        let current = self.tank.index();
        let step = MOD_RATE_HZ / sample_rate;
        let (glide, fade, dc_pole) = (self.glide, self.fade, self.dc_pole);
        let mut tickle = self.tickle;
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            z.toward(&target, glide);
            let t = z.tank();
            let (dry_l, dry_r) = (*xl, *xr);
            self.mid.pre.push(0.5 * (dry_l + dry_r));
            self.side.pre.push(0.5 * (dry_l - dry_r));
            let at = f64::from(z.pre_delay) + 1.0;
            tickle = -tickle;
            let cuts = z.cuts(sample_rate);
            let mid = self.mid.entered(at, &cuts, dc_pole, tickle);
            let side = self.side.entered(at, &cuts, dc_pole, tickle);
            let swept = self.join.swept(*phase);
            let lfo = if t.depth == 0.0 { (0.0, 0.0) } else { ((2.0 * PI * swept) as f32).sin_cos() };
            *phase = wrap(*phase + step);
            let (mut tail_l, mut tail_r) = (0.0, 0.0);
            for index in [PLATE, HALL] {
                if !self.live[index] {
                    continue;
                }
                let level = stepped(self.levels[index], f32::from(u8::from(index == current)), fade);
                self.levels[index] = level;
                if level == 0.0 {
                    self.live[index] = false;
                    self.empty(index);
                    continue;
                }
                let (x, y) = if index == PLATE { self.plate.tick(level * mid, level * side, lfo, &t) } else { self.hall.tick(level * mid, level * side, lfo, &t) };
                tail_l += level * x;
                tail_r += level * y;
            }
            self.broken |= !tail_l.is_finite() || !tail_r.is_finite();
            let mix = self.mix.tick(wet);
            let forward = self.forward.tick(p.forward as f32);
            [*xl, *xr] = [(1.0 - mix) * dry_l + mix * (forward * tail_l), (1.0 - mix) * dry_r + mix * (forward * tail_r)];
        }
        self.reach = (z.pre_delay + self.round() * z.size).ceil() as usize;
        self.knobs = Some(z);
        self.tickle = tickle;
    }
}

impl Unit for ReverbN {
    type Params = params::ReverbN;

    fn new(sample_rate: f64, _: usize) -> ReverbN {
        let scale = sample_rate / FS0;
        let tank = params::ReverbN::DEFAULT.tank;
        let (levels, live) = alone(tank);
        ReverbN {
            sample_rate,
            glide: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            fade: (1.0 / (TANK_FADE_SECONDS * sample_rate)) as f32,
            dc_pole: lp_coeff(DC_CUTOFF_HZ, sample_rate),
            mid: Input::new(sample_rate, scale),
            side: Input::new(sample_rate, scale),
            tank,
            plate: Plate::new(scale, sample_rate),
            hall: Hall::new(sample_rate),
            levels,
            live,
            knobs: None,
            held: None,
            phase: None,
            join: Join::default(),
            joining: false,
            mix: Mix::new(sample_rate),
            forward: Mix::new(sample_rate),
            tickle: TICKLE,
            until_hop: 0,
            reach: 0,
            silence: Silence::default(),
            broken: false,
        }
    }

    fn restart(&mut self) {
        self.joining = true;
        self.until_hop = 0;
        if self.broken || self.silence.lasting(self.sample_rate) {
            self.rest();
        }
    }

    fn reach(&self) -> Option<usize> {
        Some(self.reach)
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::ReverbN, wet: f32, clock: &Clock) {
        dsp::sanitize(l, r);
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        let quiet = Silence::trailing(l, r);
        let wet = wet.clamp(0.0, 1.0);
        let mut phase = self.begin(clock);
        let mut done = 0;
        while done < n {
            if self.until_hop == 0 {
                self.held = self.knobs;
                self.until_hop = HOP;
            }
            let span = (n - done).min(self.until_hop);
            self.span(&mut l[done..done + span], &mut r[done..done + span], p, wet, &mut phase);
            self.until_hop -= span;
            done += span;
        }
        self.phase = Some(phase);
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
