// This effect is being phased out in favour of its N version; its DSP stays here as a reference in case we want to bring anything back from it.
use sdk::dsp::filter::{Coeffs, Path, State, Tuned};
use sdk::dsp::svf::Svf;
use crate::lfo_shape::{Join, begun, seconds, turns};
use crate::Clock;
use crate::bands::{Engine, GLIDE_SECONDS, Multiband, widened};
use sdk::dsp::{Mix, Ring, db_to_gain, finite, lp_coeff, one_pole_lp, sanitize, sine, smoothing, triangle};
use crate::params::{self, ChorusMode, ChorusShape};
use std::convert::identity;
use std::f64::consts::{PI, SQRT_2};

const RING_SECONDS: f64 = 0.075;
const RING_PAD: usize = 8;
const RING_MIN: usize = 256;
const MIN_READ_DELAY_SAMPLES: f64 = 1.5;
const DC_TICKLE: f32 = 1e-15;
const MODE_GAIN_SECONDS: f64 = 0.005;
const NYQUIST_GUARD: f64 = 0.45;
const RECON_HZ: f64 = 6600.0;
const BBD_COMPRESS_EPS: f32 = 1e-20;
const SPATIAL_CENTER_MS: f64 = 10.0;
const SPATIAL_MIN_READ_MS: f64 = 5.0;
const SPATIAL_HP_HZ: f64 = 80.0;
const FILTERS: usize = params::ChorusStage::FILTERS;
const WET_CUT: usize = 0;
const LINE_CUT: usize = 1;
const TAPS: usize = 3;
const CLASSIC_LOG_SWING: f64 = 0.7;
const FAR_FLOOR: f64 = 0.5 * f64::EPSILON;

impl ChorusMode {
    fn feedback_max(self) -> f32 {
        match self {
            ChorusMode::Standard | ChorusMode::Vintage | ChorusMode::Classic => 0.30,
            ChorusMode::Ensemble => 0.15,
            ChorusMode::Spatial => 0.0,
        }
    }

    fn excursion_ms(self) -> f64 {
        match self {
            ChorusMode::Ensemble => 6.0,
            ChorusMode::Spatial => 2.5,
            ChorusMode::Standard | ChorusMode::Vintage | ChorusMode::Classic => 5.0,
        }
    }
}

impl ChorusShape {
    fn at(self, phase: f64) -> f64 {
        match self {
            ChorusShape::Triangle => triangle(phase),
            ChorusShape::Sine => sine(phase),
        }
    }
}

fn samples(ms: f64, sample_rate: f64) -> f64 {
    ms * 0.001 * sample_rate
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

fn fast_rate(params: &params::ChorusStage, rate: f64) -> f64 {
    (rate * params.fast_ratio).max(params.fast_floor_hz)
}

fn bbd_compress(x: f32) -> f32 {
    (x.abs() + BBD_COMPRESS_EPS).sqrt().copysign(x)
}

fn bbd_expand(y: f32) -> f32 {
    y * y.abs()
}

#[derive(Clone, Copy)]
struct Reach {
    excursion: f64,
    longest: f64,
    shape: ChorusShape,
    pair: f32,
    ratio: f64,
    heard: fn(f32) -> f32,
}

impl Reach {
    fn swing(&self, phase: f64) -> f64 {
        self.excursion * f64::from(self.shape.at(phase) as f32)
    }

    fn ensemble(&self, slow: f64, fast: f64, mix: f32) -> f64 {
        self.excursion * f64::from((1.0 - mix) * self.shape.at(slow) as f32 + mix * sine(fast) as f32)
    }
}

fn dual_pair(cl: &mut Channel, cr: &mut Channel, tap: usize, center: f64, reach: &Reach, (slow_l, slow_r): (f64, f64), lag: f64) -> (f32, f32) {
    (cl.read_dual(tap, center, reach, slow_l, slow_r + lag), cr.read_dual(tap, center, reach, slow_r, slow_l + lag))
}

#[derive(Clone, Copy)]
struct Knobs {
    rate: f64,
    depth: f32,
    center: f64,
    far: f64,
    feedback: f32,
    filters: [Coeffs; FILTERS],
    width: f32,
    level: f32,
    pair: f32,
    ratio: f64,
    lag: f64,
    fast: f32,
    spacing: f64,
    trim: f32,
}

impl Knobs {
    fn target(params: &params::ChorusStage, rate: f64, filters: [Coeffs; FILTERS], sample_rate: f64) -> Knobs {
        Knobs {
            rate,
            depth: params.depth as f32,
            center: samples(params.center_ms, sample_rate),
            far: samples(params.far_center_ms, sample_rate),
            feedback: params.mode.feedback_max() * (params.feedback as f32).tanh(),
            filters,
            width: params.width as f32,
            level: params.level as f32,
            pair: params.pair_level as f32,
            ratio: params.dual_ratio,
            lag: params.dual_lag,
            fast: params.fast_mix as f32,
            spacing: samples(params.spacing_ms, sample_rate),
            trim: db_to_gain(params.trim_db) as f32,
        }
    }

    fn glide(&mut self, target: &Knobs, coeff: f64) {
        let c = coeff as f32;
        self.rate += coeff * (target.rate - self.rate);
        self.depth += c * (target.depth - self.depth);
        self.center += coeff * (target.center - self.center);
        self.far += coeff * (target.far - self.far);
        if target.far == 0.0 && self.far < FAR_FLOOR {
            self.far = 0.0;
        }
        self.feedback += c * (target.feedback - self.feedback);
        for (mine, theirs) in self.filters.iter_mut().zip(&target.filters) {
            mine.approach(theirs, c);
        }
        self.width += c * (target.width - self.width);
        self.level += c * (target.level - self.level);
        self.pair += c * (target.pair - self.pair);
        self.ratio += coeff * (target.ratio - self.ratio);
        self.lag += coeff * (target.lag - self.lag);
        self.fast += c * (target.fast - self.fast);
        self.spacing += coeff * (target.spacing - self.spacing);
        self.trim += c * (target.trim - self.trim);
    }
}

struct Channel {
    ring: Ring,
    ap: [f32; 2 * TAPS],
    lows: f32,
    recon: Svf,
    cuts: [State; FILTERS],
}

impl Channel {
    fn new(samples: usize) -> Channel {
        Channel { ring: Ring::new(samples), ap: [0.0; 2 * TAPS], lows: 0.0, recon: Svf::default(), cuts: [State::default(); FILTERS] }
    }

    fn clear(&mut self) {
        self.ring.clear();
        self.ap = [0.0; 2 * TAPS];
        self.lows = 0.0;
        self.recon.reset();
        self.cuts = [State::default(); FILTERS];
    }

    fn read(&mut self, tap: usize, delay: f64) -> f32 {
        let d = delay.max(MIN_READ_DELAY_SAMPLES);
        let m = (d - 0.5) as usize;
        let delta = (d - m as f64) as f32;
        let eta = (1.0 - delta) / (1.0 + delta);
        let y = eta * (self.ring.tap(m) - self.ap[tap]) + self.ring.tap(m + 1);
        self.ap[tap] = y;
        y
    }

    fn hear(&mut self, tap: usize, delay: f64, reach: &Reach) -> f32 {
        (reach.heard)(self.read(tap, delay))
    }

    fn read_two(&mut self, tap: usize, center: f64, far: f64, reach: &Reach, (near_phase, far_phase): (f64, f64)) -> f32 {
        let near = self.hear(tap, center + reach.swing(near_phase), reach);
        let far = self.hear(tap + TAPS, (far + reach.swing(far_phase)).min(reach.longest), reach);
        reach.pair * (near + far)
    }

    fn read_dual(&mut self, tap: usize, center: f64, reach: &Reach, lower: f64, upper: f64) -> f32 {
        let near = self.hear(tap, center + reach.excursion * reach.shape.at(lower), reach);
        let far = self.hear(tap + TAPS, (reach.ratio * center + reach.excursion * reach.shape.at(upper)).min(reach.longest), reach);
        reach.pair * (near + far)
    }

    fn read_log(&mut self, tap: usize, center: f64, swing: f64, longest: f64) -> f32 {
        self.read(tap, (center * swing.exp()).min(longest))
    }

    fn write(&mut self, x: f32, path: Path, coeffs: &Coeffs, bbd: bool, tickle: f32) {
        let toned = finite(self.cuts[LINE_CUT].tick(finite(x), path, coeffs));
        let stored = if bbd { bbd_compress(toned) } else { toned };
        self.ring.push(stored + tickle);
    }

    fn reconstruct(&mut self, x: f32, g: f64) -> f32 {
        self.recon.tick(f64::from(x), g, SQRT_2).lp as f32
    }

    fn high_passed(&mut self, x: f32, coeff: f32) -> f32 {
        self.lows = one_pole_lp(x, coeff, self.lows);
        x - self.lows
    }

    fn cut_wet(&mut self, x: f32, path: Path, coeffs: &Coeffs) -> f32 {
        self.cuts[WET_CUT].tick(x, path, coeffs)
    }
}

pub type Chorus = Multiband<ChorusEngine>;

pub struct ChorusEngine {
    sample_rate: f64,
    recon_g: f64,
    l: Channel,
    r: Channel,
    mode: Option<ChorusMode>,
    knobs: Option<Knobs>,
    filters: [Tuned; FILTERS],
    phases: Option<(f64, f64)>,
    joins: [Join; 2],
    joining: bool,
    mode_gain: f32,
    mix: Mix,
    tickle: f32,
}

impl Engine for ChorusEngine {
    type Stage = params::ChorusStage;

    fn new(sample_rate: f64, _: usize) -> ChorusEngine {
        let ring = ((RING_SECONDS * sample_rate).ceil() as usize + RING_PAD).max(RING_MIN);
        ChorusEngine {
            sample_rate,
            recon_g: (PI * RECON_HZ.min(sample_rate * NYQUIST_GUARD) / sample_rate).tan(),
            l: Channel::new(ring),
            r: Channel::new(ring),
            mode: None,
            knobs: None,
            filters: params::ChorusStage::DEFAULT.filters().map(|filter| Tuned::of(&filter, sample_rate)),
            phases: None,
            joins: [Join::default(); 2],
            joining: false,
            mode_gain: 1.0,
            mix: Mix::new(sample_rate),
            tickle: DC_TICKLE,
        }
    }

    fn clear(&mut self) {
        self.l.clear();
        self.r.clear();
        self.mode = None;
        self.knobs = None;
        self.phases = None;
        self.joins = [Join::default(); 2];
        self.mode_gain = 1.0;
        self.mix = Mix::new(self.sample_rate);
        self.tickle = DC_TICKLE;
    }

    fn restart(&mut self) {
        self.joining = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &params::ChorusStage, wet: f32, clock: &Clock) {
        let n = l.len().min(r.len());
        sanitize(l, r);
        let sr = self.sample_rate;
        let mode = params.mode;
        if matches!(self.mode, Some(was) if was != mode) {
            self.mode_gain = 0.0;
            self.l.clear();
            self.r.clear();
        }
        self.mode = Some(mode);

        for (tuned, filter) in self.filters.iter_mut().zip(params.filters()) {
            tuned.tune(&filter, sr);
        }
        let paths = self.filters.map(|tuned| tuned.path);
        let target = Knobs::target(params, clock.rate(params.sync, params.division, params.rate_hz), self.filters.map(|tuned| tuned.coeffs), sr);
        let mut knobs = self.knobs.unwrap_or(target);
        let (mut phase_slow, mut phase_fast) = match self.phases {
            Some(phases) if !self.joining => phases,
            was => {
                let now = (begun(params.start_phase, turns(clock, params.sync, params.division, params.rate_hz)).1, begun(params.start_phase, seconds(clock) * fast_rate(params, target.rate)).1);
                if let Some(was) = was {
                    self.joins[0].begin(was.0, now.0, sr);
                    self.joins[1].begin(was.1, now.1, sr);
                }
                now
            }
        };
        self.joining = false;
        let mut mode_gain = self.mode_gain;
        let mut tickle = self.tickle;
        let recon_g = self.recon_g;
        let (cl, cr) = (&mut self.l, &mut self.r);

        let spread = params.spread;
        let dual = params.dual;
        let far_phase = params.far_phase;
        let shape = params.shape;
        let glide = smoothing(GLIDE_SECONDS, sr);
        let mode_gain_coeff = smoothing(MODE_GAIN_SECONDS, sr) as f32;
        let max_excursion = samples(mode.excursion_ms(), sr);
        let longest = RING_SECONDS * sr;
        let bbd = mode == ChorusMode::Vintage;
        let heard: fn(f32) -> f32 = if bbd { bbd_expand } else { identity };
        let spatial_center = samples(SPATIAL_CENTER_MS, sr);
        let spatial_coeff = lp_coeff(SPATIAL_HP_HZ, sr);
        let min_read = if mode == ChorusMode::Spatial { samples(SPATIAL_MIN_READ_MS, sr) } else { MIN_READ_DELAY_SAMPLES };

        for i in 0..n {
            tickle = -tickle;
            knobs.glide(&target, glide);
            mode_gain += mode_gain_coeff * (1.0 - mode_gain);

            let tap_below = if mode == ChorusMode::Ensemble { knobs.spacing } else { 0.0 };
            let center = if mode == ChorusMode::Spatial { spatial_center } else { knobs.center };
            let nearest = center - tap_below;
            let available = (nearest - min_read).max(0.0);
            let excursion = (f64::from(knobs.depth) * max_excursion).min(available);
            let reach = Reach { excursion, longest, shape, pair: knobs.pair, ratio: knobs.ratio, heard };

            let (slow_l, fast_l) = (self.joins[0].swept(phase_slow), self.joins[1].swept(phase_fast));
            let slow_r = frac(slow_l + 0.5 * spread);
            let fast_r = frac(fast_l + 0.5 * spread);
            phase_slow = frac(phase_slow + knobs.rate / sr);
            phase_fast = frac(phase_fast + fast_rate(params, knobs.rate) / sr);

            let (mut wet_l, mut wet_r, fb_l, fb_r) = match mode {
                ChorusMode::Standard | ChorusMode::Vintage | ChorusMode::Classic => {
                    let (t_l, t_r) = if knobs.far > 0.0 {
                        (cl.read_two(0, knobs.center, knobs.far, &reach, (slow_l, slow_l + far_phase)), cr.read_two(0, knobs.center, knobs.far, &reach, (slow_r, slow_r + far_phase)))
                    } else if dual {
                        dual_pair(cl, cr, 0, knobs.center, &reach, (slow_l, slow_r), knobs.lag)
                    } else if mode == ChorusMode::Classic {
                        let swing = |phase: f64| CLASSIC_LOG_SWING * f64::from(knobs.depth) * shape.at(phase);
                        (cl.read_log(0, knobs.center, swing(slow_l), longest), cr.read_log(0, knobs.center, swing(slow_r), longest))
                    } else {
                        (cl.hear(0, knobs.center + reach.swing(slow_l), &reach), cr.hear(0, knobs.center + reach.swing(slow_r), &reach))
                    };
                    if bbd { (cl.reconstruct(t_l, recon_g), cr.reconstruct(t_r, recon_g), t_l, t_r) } else { (t_l, t_r, t_l, t_r) }
                }
                ChorusMode::Ensemble => {
                    let (mut sum_l, mut sum_r) = (0.0, 0.0);
                    let (mut first_l, mut first_r) = (0.0, 0.0);
                    for tap in 0..TAPS {
                        let turn = tap as f64 / 3.0;
                        let center = knobs.center + (tap as f64 - 1.0) * knobs.spacing;
                        let (t_l, t_r) = if dual {
                            dual_pair(cl, cr, tap, center, &reach, (slow_l + turn, slow_r + turn), knobs.lag)
                        } else {
                            (cl.read(tap, center + reach.ensemble(slow_l + turn, fast_l + turn, knobs.fast)), cr.read(tap, center + reach.ensemble(slow_r + turn, fast_r + turn, knobs.fast)))
                        };
                        if tap == 0 {
                            (first_l, first_r) = (t_l, t_r);
                        }
                        sum_l += t_l;
                        sum_r += t_r;
                    }
                    (sum_l * (1.0 / 3.0), sum_r * (1.0 / 3.0), first_l, first_r)
                }
                ChorusMode::Spatial => {
                    let (t_l, t_r) = if dual {
                        dual_pair(cl, cr, 0, spatial_center, &reach, (slow_l + 0.5, slow_l), knobs.lag)
                    } else {
                        let swing = reach.swing(slow_l);
                        (cl.read(0, spatial_center - swing), cr.read(0, spatial_center + swing))
                    };
                    let (h_l, h_r) = (cl.high_passed(t_l, spatial_coeff), cr.high_passed(t_r, spatial_coeff));
                    (0.5 * (h_l - h_r), 0.5 * (h_r - h_l), 0.0, 0.0)
                }
            };

            let (x_l, x_r) = (l[i], r[i]);
            let fb_gain = knobs.feedback * mode_gain;
            cl.write(x_l + fb_gain * fb_l, paths[LINE_CUT], &knobs.filters[LINE_CUT], bbd, tickle);
            cr.write(x_r + fb_gain * fb_r, paths[LINE_CUT], &knobs.filters[LINE_CUT], bbd, -tickle);

            let wet_gain = mode_gain * knobs.level;
            wet_l = cl.cut_wet(wet_l * wet_gain, paths[WET_CUT], &knobs.filters[WET_CUT]);
            wet_r = cr.cut_wet(wet_r * wet_gain, paths[WET_CUT], &knobs.filters[WET_CUT]);
            (wet_l, wet_r) = widened(wet_l, wet_r, knobs.width);

            let mix = self.mix.tick(wet);
            let (out_l, out_r) = if params.crossfade {
                let (sin, cos) = (mix * std::f32::consts::FRAC_PI_2).sin_cos();
                (cos.max(0.0) * x_l + sin * wet_l, cos.max(0.0) * x_r + sin * wet_r)
            } else {
                (x_l + mix * wet_l, x_r + mix * wet_r)
            };
            l[i] = finite(knobs.trim * out_l);
            r[i] = finite(knobs.trim * out_r);
        }

        self.knobs = Some(knobs);
        self.phases = Some((phase_slow, phase_fast));
        self.mode_gain = mode_gain;
        self.tickle = tickle;
    }
}
