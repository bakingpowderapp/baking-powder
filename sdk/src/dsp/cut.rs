use crate::dsp::filter::Slope;
use crate::dsp::svf::{Svf, Tap};
use std::f64::consts::{PI, SQRT_2};

const LOW_OFF_HZ: f64 = 20.0;
const HIGH_OFF_HZ: f64 = 20_000.0;
const LOW_REST_HZ: f64 = 1.0;
const NYQUIST_GUARD: f64 = 0.45;
const FADE_SHARE: f64 = 0.25;
const TICKLE: f64 = 1e-25;
const SLOPES: usize = Slope::ALL.len();
const BUTTERWORTH_TWELVE: f64 = SQRT_2;
const BUTTERWORTH_TWENTY_FOUR: [f64; 2] = [1.847_759_065_022_573_5, 0.765_366_864_730_179_5];
const SILENT_SVF: Svf = Svf { s1: 0.0, s2: 0.0 };
const RILEY_TWELVE: Riley = Riley { damping: 2.0, turn: 1.0 };
const RILEY_TWENTY_FOUR: Riley = Riley { damping: BUTTERWORTH_TWELVE, turn: 0.0 };

pub fn low_off(hz: f64) -> bool {
    hz <= LOW_OFF_HZ
}

pub fn high_off(hz: f64) -> bool {
    hz >= HIGH_OFF_HZ
}

fn settled(now: f64, aim: f64, coeff: f64) -> f64 {
    let next = now + coeff * (aim - now);
    if next == now { aim } else { next }
}

fn eased(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

#[derive(Clone, Copy, Debug)]
pub struct Corner {
    keeps: Tap,
    hz: f64,
    shares: [f64; SLOPES],
    on: f64,
}

impl Corner {
    pub fn low(hz: f64, slope: Slope) -> Corner {
        Corner::keeping(Tap::High, hz, slope, !low_off(hz))
    }

    pub fn high(hz: f64, slope: Slope) -> Corner {
        Corner::keeping(Tap::Low, hz, slope, !high_off(hz))
    }

    fn keeping(keeps: Tap, hz: f64, slope: Slope, on: bool) -> Corner {
        Corner { keeps, hz, shares: std::array::from_fn(|index| if index == slope.index() { 1.0 } else { 0.0 }), on: f64::from(u8::from(on)) }
    }

    pub fn glide(&mut self, target: &Corner, coeff: f64) {
        self.hz = settled(self.hz, target.hz, coeff);
        for (now, aim) in self.shares.iter_mut().zip(target.shares) {
            *now = settled(*now, aim, coeff);
        }
        self.on += (target.on - self.on).clamp(-coeff, coeff);
    }

    pub fn warped(&self, sample_rate: f64) -> Warped {
        let top = sample_rate * NYQUIST_GUARD;
        let rest = if self.keeps == Tap::High { LOW_REST_HZ } else { top };
        let lift = eased((self.on - FADE_SHARE) / (1.0 - FADE_SHARE));
        let hz = rest * (self.hz.clamp(LOW_REST_HZ, top) / rest).powf(lift);
        Warped { g: (PI * hz / sample_rate).tan(), shares: self.shares, through: eased(self.on / FADE_SHARE) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Warped {
    g: f64,
    shares: [f64; SLOPES],
    through: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct OnePole {
    s: f64,
}

impl OnePole {
    fn tick(&mut self, x: f64, g: f64, keeps: Tap) -> f64 {
        let v = (x - self.s) * g / (1.0 + g);
        let low = v + self.s;
        self.s = low + v;
        if keeps == Tap::High { x - low } else { low }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cut {
    keeps: Tap,
    tickle: f64,
    six: OnePole,
    twelve: Svf,
    twenty_four: [Svf; 2],
}

impl Cut {
    pub const LOW: Cut = Cut::keeping(Tap::High);
    pub const HIGH: Cut = Cut::keeping(Tap::Low);

    const fn keeping(keeps: Tap) -> Cut {
        Cut { keeps, tickle: TICKLE, six: OnePole { s: 0.0 }, twelve: SILENT_SVF, twenty_four: [SILENT_SVF; 2] }
    }

    pub fn tick(&mut self, x: f64, warped: &Warped) -> f64 {
        let (g, keeps) = (warped.g, self.keeps);
        self.tickle = -self.tickle;
        let fed = x + self.tickle;
        let six = self.six.tick(fed, g, keeps);
        let twelve = self.twelve.tick(fed, g, BUTTERWORTH_TWELVE).at(keeps);
        let half = self.twenty_four[0].tick(fed, g, BUTTERWORTH_TWENTY_FOUR[0]).at(keeps);
        let twenty_four = self.twenty_four[1].tick(half, g, BUTTERWORTH_TWENTY_FOUR[1]).at(keeps);
        let y: f64 = [six, twelve, twenty_four].into_iter().zip(warped.shares).map(|(y, share)| share * y).sum();
        if y.is_finite() {
            return x + warped.through * (y - x);
        }
        *self = Cut::keeping(keeps);
        0.0
    }
}

#[derive(Clone, Copy, Debug)]
struct Riley {
    damping: f64,
    turn: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Bands {
    pub lows: f64,
    pub highs: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Sections {
    first: Svf,
    second: Svf,
}

impl Sections {
    fn split(&mut self, x: f64, g: f64, riley: Riley) -> Bands {
        let first = self.first.tick(x, g, riley.damping);
        let lows = self.second.tick(first.lp - riley.turn * first.hp, g, riley.damping).lp;
        let whole = x - 2.0 * riley.damping * first.bp;
        Bands { lows, highs: whole - lows }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Split {
    tickle: f64,
    six: OnePole,
    twelve: Sections,
    twenty_four: Sections,
}

impl Default for Split {
    fn default() -> Split {
        Split { tickle: TICKLE, six: OnePole::default(), twelve: Sections::default(), twenty_four: Sections::default() }
    }
}

impl Split {
    pub fn tick(&mut self, x: f64, warped: &Warped) -> Bands {
        let g = warped.g;
        self.tickle = -self.tickle;
        let fed = x + self.tickle;
        let low = self.six.tick(fed, g, Tap::Low);
        let six = Bands { lows: low, highs: fed - low };
        let twelve = self.twelve.split(fed, g, RILEY_TWELVE);
        let twenty_four = self.twenty_four.split(fed, g, RILEY_TWENTY_FOUR);
        let bands = [six, twelve, twenty_four].into_iter().zip(warped.shares).fold(Bands::default(), |sum, (bands, share)| Bands { lows: sum.lows + share * bands.lows, highs: sum.highs + share * bands.highs });
        if (bands.lows + bands.highs).is_finite() {
            return Bands { lows: warped.through * bands.lows, highs: x + warped.through * (bands.highs - x) };
        }
        *self = Split::default();
        Bands::default()
    }
}
