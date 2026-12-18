use crate::lfo_shape::Join;
use crate::params::RATE_MAX_HZ;
use crate::silence::Silence;
use crate::{Beat, Clock, Unit, params};
use sdk::dsp;

const GAIN_SMOOTH_SECONDS: f64 = 0.003;
const GLIDE_SECONDS: f64 = 0.030;
const LEAP_FRAMES: f64 = 0.5;

fn frac(x: f64) -> f64 {
    x - x.floor()
}

fn apart(was: f64, now: f64) -> f64 {
    let gap = was - now;
    (gap - gap.round()).abs()
}

fn per_beat_of(rate: f64, bpm: f64) -> f64 {
    rate * 60.0 / bpm.max(1.0)
}

pub struct VolumeLfo {
    sample_rate: f64,
    glide: f64,
    cycle: Option<f64>,
    start: f64,
    beat: Option<f64>,
    rate: f64,
    per_beat: f64,
    offset: f64,
    join: Join,
    joining: bool,
    gain: dsp::Smooth,
    silence: Silence,
    live: f32,
}

impl VolumeLfo {
    fn glided(&mut self, at: f64, aim: f64, bpm: f64) -> f64 {
        self.rate = dsp::settled(self.rate, aim, self.glide);
        let per_beat = per_beat_of(self.rate, bpm);
        if per_beat != self.per_beat {
            self.offset = frac(self.offset + at * (self.per_beat - per_beat));
            self.per_beat = per_beat;
        }
        at * per_beat + self.offset
    }

    fn played(&mut self, l: &mut [f32], r: &mut [f32], beat: Beat, p: &params::VolumeLfo, bpm: f64, aim: f64, target: &impl Fn(f64) -> f64) -> f64 {
        let n = l.len().min(r.len());
        let locked = p.sync && p.division.hz(bpm) <= RATE_MAX_HZ;
        let start = p.phase;
        let first = beat.at(0);
        let resumed = self.beat.is_none();
        let leap = self.beat.is_some_and(|next| ((first - next) * beat.frames_per_beat).abs() > LEAP_FRAMES);
        let rejoin = leap && self.joining;
        if locked || resumed {
            (self.rate, self.offset, self.per_beat) = (aim, 0.0, per_beat_of(aim, bpm));
        } else if rejoin {
            (self.offset, self.per_beat) = (0.0, per_beat_of(self.rate, bpm));
        }
        let now = frac(first * self.per_beat + self.offset) + start;
        let steady = !resumed && !leap;
        let step = (self.per_beat / beat.frames_per_beat).abs();
        match self.cycle.map(|cycle| cycle + self.start) {
            None => self.gain.snap(target(now)),
            Some(was) if rejoin || (steady && apart(was, now) > step) => self.join.begin(was, now, self.sample_rate),
            Some(_) => {}
        }
        self.joining &= !leap;
        for i in 0..n {
            let at = beat.at(i);
            let cycles = if locked { at * self.per_beat } else { self.glided(at, aim, bpm) };
            let gain = self.gain.tick(target(self.join.swept(cycles - cycles.floor() + start))) as f32;
            l[i] *= gain;
            r[i] *= gain;
        }
        let next = beat.at(n);
        self.beat = Some(next);
        let cycles = next * self.per_beat + self.offset;
        cycles - cycles.floor()
    }

    fn rested(&mut self, l: &mut [f32], r: &mut [f32], start: f64, aim: f64, target: &impl Fn(f64) -> f64) -> f64 {
        let mut cycle = self.cycle.unwrap_or(0.0);
        match self.cycle.map(|cycle| cycle + self.start) {
            None => self.gain.snap(target(cycle + start)),
            Some(was) if apart(was, cycle + start) > self.rate / self.sample_rate => self.join.begin(was, cycle + start, self.sample_rate),
            Some(_) => {}
        }
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let gain = self.gain.tick(target(self.join.swept(cycle + start))) as f32;
            *l *= gain;
            *r *= gain;
            self.rate = dsp::settled(self.rate, aim, self.glide);
            cycle = dsp::wrap(cycle + self.rate / self.sample_rate);
        }
        self.beat = None;
        cycle
    }
}

impl Unit for VolumeLfo {
    type Params = params::VolumeLfo;

    fn new(sample_rate: f64, _: usize) -> VolumeLfo {
        VolumeLfo {
            sample_rate,
            glide: dsp::smoothing(GLIDE_SECONDS, sample_rate),
            cycle: None,
            start: 0.0,
            beat: None,
            rate: 0.0,
            per_beat: 0.0,
            offset: 0.0,
            join: Join::default(),
            joining: false,
            gain: dsp::Smooth::new(1.0, GAIN_SMOOTH_SECONDS, sample_rate),
            silence: Silence::default(),
            live: 0.0,
        }
    }

    fn restart(&mut self) {
        let cold = self.beat.is_none() || self.silence.lasting(self.sample_rate);
        if cold {
            self.cycle = None;
        }
        self.joining = !cold;
    }

    fn gauge(&self) -> f32 {
        self.live
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &params::VolumeLfo, wet: f32, clock: &Clock) {
        dsp::sanitize(l, r);
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        let quiet = Silence::trailing(l, r);
        let aim = clock.rate(params.sync, params.division, params.rate_hz);
        let wet = f64::from(wet);
        let target = |read: f64| 1.0 - wet + wet * params.value_at(read);
        if self.cycle.is_none() {
            (self.rate, self.offset, self.per_beat, self.join, self.joining) = (aim, 0.0, per_beat_of(aim, clock.bpm), Join::default(), false);
        }
        let cycle = match clock.beat {
            Some(beat) => self.played(l, r, beat, params, clock.bpm, aim, &target),
            None => self.rested(l, r, params.phase, aim, &target),
        };
        self.cycle = Some(cycle);
        self.start = params.phase;
        let read = cycle + params.phase;
        self.live = (read - read.floor()) as f32;
        self.silence.passed(quiet.min(Silence::trailing(l, r)), n);
    }
}
