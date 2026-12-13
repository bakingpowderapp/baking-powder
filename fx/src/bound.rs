use sdk::dsp::{Greatest, db_to_gain, follow, settle, smoothing};

const HEADROOM_DB: f64 = 24.0;
const FLOOR_DB: f64 = 12.0;
const LOOP_HEADROOM_DB: f64 = 18.0;
const LOOP_FLOOR_DB: f64 = 6.0;
const SHOULDER: f32 = 0.122_018_45;
const RIDE_ATTACK_SECONDS: f64 = 0.001;
const RIDE_RELEASE_SECONDS: f64 = 0.200;
const RIDE_SMOOTH_SECONDS: f64 = 0.010;
const FALL_DB_PER_SECOND: f64 = 3.0;
const STRIDE: usize = 64;
const GUARD_HOLD_SECONDS: f64 = 0.030;
const GUARD_FLOOR: f32 = 1e-6;

pub(crate) fn shouldered(x: f32, cap: f32) -> f32 {
    let over = x.abs() - cap;
    let shoulder = SHOULDER * cap;
    if over > 0.0 { (cap + shoulder * (over / shoulder).tanh()).copysign(x) } else { x }
}

#[derive(Clone, Copy)]
pub(crate) struct Pace {
    attack: f32,
    release: f32,
    smooth: f32,
    fall: f32,
    headroom: f32,
    floor: f32,
    loop_headroom: f32,
    loop_floor: f32,
}

impl Pace {
    pub(crate) fn at(sample_rate: f64) -> Pace {
        Pace {
            attack: smoothing(RIDE_ATTACK_SECONDS, sample_rate) as f32,
            release: smoothing(RIDE_RELEASE_SECONDS, sample_rate) as f32,
            smooth: smoothing(RIDE_SMOOTH_SECONDS, sample_rate) as f32,
            fall: db_to_gain(-FALL_DB_PER_SECOND / sample_rate) as f32,
            headroom: db_to_gain(HEADROOM_DB) as f32,
            floor: db_to_gain(FLOOR_DB) as f32,
            loop_headroom: db_to_gain(LOOP_HEADROOM_DB) as f32,
            loop_floor: db_to_gain(LOOP_FLOOR_DB) as f32,
        }
    }

    pub(crate) fn ceiling(&self, peak: f32) -> f32 {
        (self.headroom * peak).max(self.floor)
    }

    pub(crate) fn over(&self, peak: f32) -> f32 {
        (self.headroom * peak).max(GUARD_FLOOR)
    }

    pub(crate) fn loop_ceiling(&self, peak: f32) -> f32 {
        (self.loop_headroom * peak).max(self.loop_floor)
    }

    pub(crate) fn fallen(&self, level: f32) -> f32 {
        level * self.fall
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Rider {
    env: f32,
    gain: f32,
}

impl Rider {
    pub(crate) const OPEN: Rider = Rider { env: 0.0, gain: 1.0 };

    pub(crate) fn gain(&self) -> f32 {
        self.gain
    }

    pub(crate) fn ride(&mut self, level: f32, cap: f32, pace: &Pace) -> f32 {
        self.env = follow(self.env, level, pace.attack, pace.release);
        let aim = cap / self.env.max(cap);
        self.gain = if aim < self.gain { aim } else { settle(self.gain, aim, pace.smooth) };
        self.gain
    }

    pub(crate) fn held(&mut self, x: f32, cap: f32, pace: &Pace) -> f32 {
        shouldered(self.ride(x.abs(), cap, pace) * x, cap)
    }

    pub(crate) fn held_pair(&mut self, [l, r]: [f32; 2], cap: f32, pace: &Pace) -> [f32; 2] {
        let gain = self.ride(l.abs().max(r.abs()), cap, pace);
        [shouldered(gain * l, cap), shouldered(gain * r, cap)]
    }
}

pub(crate) struct Peak {
    strides: Greatest,
    most: usize,
    stride: f32,
    into: usize,
    heard: f32,
    level: f32,
}

impl Peak {
    pub(crate) fn new(longest: usize) -> Peak {
        let most = longest.div_ceil(STRIDE) + 1;
        Peak { strides: Greatest::new(most + 1), most, stride: 0.0, into: 0, heard: 0.0, level: 0.0 }
    }

    pub(crate) fn clear(&mut self) {
        self.strides.clear();
        (self.stride, self.into, self.heard, self.level) = (0.0, 0, 0.0, 0.0);
    }

    pub(crate) fn hear(&mut self, key: f32, reach: usize, pace: &Pace) -> f32 {
        self.stride = self.stride.max(key);
        self.into += 1;
        let loudest = self.heard.max(self.stride);
        if self.into == STRIDE {
            let strides = (reach.div_ceil(STRIDE) + 1).min(self.most);
            self.heard = self.strides.greatest(f64::from(self.stride), strides as u64) as f32;
            (self.stride, self.into) = (0.0, 0);
        }
        self.level = loudest.max(self.level * pace.fall);
        self.level
    }
}

pub struct Guard {
    pace: Pace,
    peak: Peak,
    reach: usize,
    rider: Rider,
}

impl Guard {
    pub(crate) fn new(sample_rate: f64) -> Guard {
        let reach = (GUARD_HOLD_SECONDS * sample_rate).ceil() as usize;
        Guard { pace: Pace::at(sample_rate), peak: Peak::new(reach), reach, rider: Rider::OPEN }
    }

    pub(crate) fn clear(&mut self) {
        self.peak.clear();
        self.rider = Rider::OPEN;
    }

    pub(crate) fn held(&mut self, out: [f32; 2], input: [f32; 2]) -> [f32; 2] {
        let level = self.peak.hear(input[0].abs().max(input[1].abs()), self.reach, &self.pace);
        self.rider.held_pair(out, self.pace.over(level), &self.pace)
    }
}
