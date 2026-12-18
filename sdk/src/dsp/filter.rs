use crate::dsp::svf::{Biquad, BiquadCoeffs, band_pass, high_pass, low_pass};
use crate::dsp::{Fade, OnePoleHp, blend, lp_coeff, one_pole_lp, settle};
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

const NYQUIST_GUARD: f64 = 0.45;
const POLES: usize = 4;
const TWOS: usize = 2;
const FLOOR: f64 = 1e-24;
const FADE_SECONDS: f64 = 0.020;

crate::choice!(pub Pass { Low = "LP" / "low-pass", High = "HP" / "high-pass", Band = "BP" / "band-pass" });

crate::choice!(pub Slope { Six = "6" / "6", Twelve = "12" / "12", TwentyFour = "24" / "24" });

crate::params!(Filter {
    flag on = false, "on";
    choice pass: Pass = Pass::Low, "type";
    choice slope: Slope = Slope::Twelve, "slopeDb";
    number hz = 1000.0, "cutoffHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    flag resonant = false, "resonant";
    number q = Filter::FLAT_Q, "q", Filter::MIN_Q..=Filter::MAX_Q;
});

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Path {
    Off,
    Poles(Pass, usize),
    Twos(usize),
}

impl Filter {
    pub const MIN_HZ: f64 = 20.0;
    pub const MAX_HZ: f64 = 20_000.0;
    pub const FLAT_Q: f64 = FRAC_1_SQRT_2;
    pub const MIN_Q: f64 = 0.25;
    pub const MAX_Q: f64 = 10.0;
    pub const LOW_CUT: Filter = Filter { on: true, pass: Pass::High, slope: Slope::Six, hz: 80.0, ..Filter::DEFAULT };
    pub const HIGH_CUT: Filter = Filter { on: true, slope: Slope::Six, hz: 16_000.0, ..Filter::DEFAULT };

    pub fn peaked(&self) -> bool {
        self.pass == Pass::Band || (self.resonant && self.slope != Slope::Six)
    }

    pub fn rings(&self) -> bool {
        self.on && self.peaked() && self.pass != Pass::Band
    }

    pub fn path(&self) -> Path {
        match (self.on, self.peaked(), self.slope) {
            (false, _, _) => Path::Off,
            (true, true, Slope::TwentyFour) => Path::Twos(2),
            (true, true, _) => Path::Twos(1),
            (true, false, Slope::Six) => Path::Poles(self.pass, 1),
            (true, false, Slope::Twelve) => Path::Poles(self.pass, 2),
            (true, false, Slope::TwentyFour) => Path::Poles(self.pass, 4),
        }
    }

    pub fn magnitude_db(&self, hz: f64, sample_rate: f64) -> f64 {
        let coeffs = Coeffs::of(self, sample_rate);
        let cos = (TAU * hz / sample_rate).cos();
        let pole = f64::from(coeffs.pole);
        let under = 1.0 - 2.0 * pole * cos + pole * pole;
        match self.path() {
            Path::Off => 0.0,
            Path::Poles(Pass::High, count) => count as f64 * 10.0 * (pole * pole * (2.0 - 2.0 * cos) / under).max(FLOOR).log10(),
            Path::Poles(_, count) => count as f64 * 10.0 * ((1.0 - pole) * (1.0 - pole) / under).max(FLOOR).log10(),
            Path::Twos(count) => count as f64 * coeffs.two.magnitude_db(hz, sample_rate),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Coeffs {
    pole: f32,
    two: BiquadCoeffs,
    fade: Fade,
}

impl Coeffs {
    pub fn of(filter: &Filter, sample_rate: f64) -> Coeffs {
        let hz = filter.hz.min(sample_rate * NYQUIST_GUARD);
        let two = match filter.pass {
            Pass::Low => low_pass(hz, filter.q, sample_rate),
            Pass::High => high_pass(hz, filter.q, sample_rate),
            Pass::Band => band_pass(hz, filter.q, sample_rate),
        };
        Coeffs { pole: lp_coeff(filter.hz, sample_rate), two, fade: Fade::new(FADE_SECONDS, sample_rate) }
    }

    pub fn approach(&mut self, target: &Coeffs, a: f32) {
        self.pole = settle(self.pole, target.pole, a);
        self.two.toward(target.two, f64::from(a));
        self.fade = target.fade;
    }
}

impl PartialEq for Coeffs {
    fn eq(&self, other: &Coeffs) -> bool {
        let (mine, theirs) = (self.two, other.two);
        self.pole == other.pole && [mine.b0, mine.b1, mine.b2, mine.a1, mine.a2] == [theirs.b0, theirs.b1, theirs.b2, theirs.a1, theirs.a2]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tuned {
    from: Filter,
    pub path: Path,
    pub coeffs: Coeffs,
}

impl Tuned {
    pub fn of(filter: &Filter, sample_rate: f64) -> Tuned {
        Tuned { from: *filter, path: filter.path(), coeffs: Coeffs::of(filter, sample_rate) }
    }

    pub fn tune(&mut self, filter: &Filter, sample_rate: f64) {
        if *filter != self.from {
            *self = Tuned::of(filter, sample_rate);
        }
    }
}

fn after<T: Copy>(taps: &[T], count: usize, x: T) -> T {
    count.checked_sub(1).and_then(|k| taps.get(k)).copied().unwrap_or(x)
}

fn mended<T: Copy + Default, S: Default>(taps: &mut [T], stages: &mut [S], finite: impl Fn(T) -> bool) {
    if let Some(k) = taps.iter().position(|y| !finite(*y)) {
        stages[k..].iter_mut().for_each(|stage| *stage = S::default());
        taps[k..].fill(T::default());
    }
}

struct Taps {
    high: [f32; POLES],
    low: [f32; POLES],
    two: [f64; TWOS],
}

impl Taps {
    fn at(&self, path: Path, x: f32) -> f32 {
        match path {
            Path::Off => x,
            Path::Poles(Pass::High, count) => after(&self.high, count, x),
            Path::Poles(_, count) => after(&self.low, count, x),
            Path::Twos(count) => after(&self.two, count, f64::from(x)) as f32,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Route {
    paths: [Path; 2],
    toward: bool,
    fade: Fade,
}

impl Route {
    fn heading(&self) -> Path {
        self.paths[usize::from(self.toward)]
    }

    fn passes(&self) -> bool {
        self.heading() == Path::Off && (self.paths == [Path::Off; 2] || self.fade.done(self.toward))
    }

    fn steer(&mut self, path: Path) {
        if path == self.heading() {
            return;
        }
        if path == self.paths[usize::from(!self.toward)] {
            self.toward = !self.toward;
        } else if self.fade.done(self.toward) {
            self.paths[usize::from(!self.toward)] = path;
            self.toward = !self.toward;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct State {
    route: Option<Route>,
    high: [OnePoleHp; POLES],
    low: [f32; POLES],
    two: [Biquad; TWOS],
}

impl Default for State {
    fn default() -> State {
        State { route: None, high: [OnePoleHp::default(); POLES], low: [0.0; POLES], two: [Biquad::default(); TWOS] }
    }
}

impl State {
    pub fn tick(&mut self, x: f32, path: Path, coeffs: &Coeffs) -> f32 {
        let mut route = self.route.unwrap_or(Route { paths: [path; 2], toward: false, fade: coeffs.fade });
        route.steer(path);
        let mut taps = self.run(x, coeffs);
        let share = route.fade.tick(route.toward) as f32;
        let y = blend(taps.at(route.paths[0], x), taps.at(route.paths[1], x), share);
        if !y.is_finite() && !route.passes() {
            let heading = route.heading();
            *self = State { route: Some(Route { paths: [heading; 2], ..route }), ..State::default() };
            return 0.0;
        }
        mended(&mut taps.high, &mut self.high, f32::is_finite);
        mended(&mut taps.low, &mut self.low, f32::is_finite);
        mended(&mut taps.two, &mut self.two, f64::is_finite);
        self.route = Some(route);
        y
    }

    pub fn passes(&self) -> bool {
        self.route.is_some_and(|route| route.passes())
    }

    fn run(&mut self, x: f32, coeffs: &Coeffs) -> Taps {
        let mut high = [0.0; POLES];
        let mut y = x;
        for (stage, tap) in self.high.iter_mut().zip(&mut high) {
            y = stage.tick(y, coeffs.pole);
            *tap = y;
        }
        let mut low = [0.0; POLES];
        let mut y = x;
        for (held, tap) in self.low.iter_mut().zip(&mut low) {
            *held = one_pole_lp(y, coeffs.pole, *held);
            y = *held;
            *tap = y;
        }
        let mut two = [0.0; TWOS];
        let mut y = f64::from(x);
        for (stage, tap) in self.two.iter_mut().zip(&mut two) {
            y = stage.run(coeffs.two, y);
            *tap = y;
        }
        Taps { high, low, two }
    }
}
