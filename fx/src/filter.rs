use crate::params;
use crate::silence::Silence;
use crate::{Clock, Unit};
use sdk::dsp::cut::{Corner, Cut, Warped};
use sdk::dsp::{self, Mix};

const GLIDE_SECONDS: f64 = 0.030;

#[derive(Clone, Copy)]
struct Knobs {
    low_cut: Corner,
    high_cut: Corner,
}

impl Knobs {
    fn of(p: &params::Filter) -> Knobs {
        Knobs { low_cut: Corner::low(p.low_cut_hz, p.low_cut_slope), high_cut: Corner::high(p.high_cut_hz, p.high_cut_slope) }
    }

    fn glide(&mut self, target: &Knobs, coeff: f64) {
        self.low_cut.glide(&target.low_cut, coeff);
        self.high_cut.glide(&target.high_cut, coeff);
    }
}

struct Channel {
    low_cut: Cut,
    high_cut: Cut,
}

impl Channel {
    const SILENT: Channel = Channel { low_cut: Cut::LOW, high_cut: Cut::HIGH };

    fn cut(&mut self, x: f32, low: &Warped, high: &Warped) -> f32 {
        self.high_cut.tick(self.low_cut.tick(f64::from(x), low), high) as f32
    }
}

pub struct Filter {
    sample_rate: f64,
    glide: f64,
    l: Channel,
    r: Channel,
    knobs: Option<Knobs>,
    mix: Mix,
    silence: Silence,
}

impl Unit for Filter {
    type Params = params::Filter;

    fn new(sample_rate: f64, _: usize) -> Filter {
        Filter {
            sample_rate,
            glide: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            l: Channel::SILENT,
            r: Channel::SILENT,
            knobs: None,
            mix: Mix::new(sample_rate),
            silence: Silence::default(),
        }
    }

    fn restart(&mut self) {
        if self.silence.lasting(self.sample_rate) {
            *self = Filter::new(self.sample_rate, 0);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &params::Filter, wet: f32, _: &Clock) {
        dsp::sanitize(l, r);
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        let quiet = Silence::trailing(l, r);
        let sr = self.sample_rate;
        let target = Knobs::of(p);
        let mut knobs = self.knobs.unwrap_or(target);
        let wet = wet.clamp(0.0, 1.0);
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            knobs.glide(&target, self.glide);
            let (low, high) = (knobs.low_cut.warped(sr), knobs.high_cut.warped(sr));
            let (dry_l, dry_r) = (*xl, *xr);
            let (cut_l, cut_r) = (self.l.cut(dry_l, &low, &high), self.r.cut(dry_r, &low, &high));
            let mix = self.mix.tick(wet);
            [*xl, *xr] = [dry_l + mix * (cut_l - dry_l), dry_r + mix * (cut_r - dry_r)];
        }
        self.knobs = Some(knobs);
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
