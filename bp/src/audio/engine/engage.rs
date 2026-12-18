use super::{Insert, Line, RowLag};
use sdk::dsp::{Fade, blend};

const FADE_SECONDS: f64 = 0.02;

pub(crate) const LEAVERS: usize = 8;

pub(crate) struct Leaver {
    pub(crate) before: usize,
    pub(crate) lag: RowLag,
    pub(crate) insert: Insert,
    pub(crate) landing: Option<usize>,
}

impl Leaver {
    pub(crate) fn gone(&self) -> bool {
        match &self.insert {
            Insert::Effect { engage, .. } => !engage.sounding(),
            _ => true,
        }
    }
}

pub(crate) type Leavers = [Option<Leaver>; LEAVERS];

pub(crate) fn no_leavers() -> Leavers {
    std::array::from_fn(|_| None)
}

pub(crate) fn leavers_rank(leavers: &Leavers, at: usize) -> usize {
    leavers.iter().take_while(|held| held.as_ref().is_some_and(|leaver| leaver.before <= at)).count()
}

pub(crate) fn leavers_join(leavers: &mut Leavers, rank: usize, leaver: Leaver) -> Option<Leaver> {
    let count = leavers.iter().take_while(|held| held.is_some()).count();
    if count == LEAVERS || rank > count {
        return Some(leaver);
    }
    leavers[rank..=count].rotate_right(1);
    leavers[rank] = Some(leaver);
    None
}

pub(crate) fn leavers_compact(leavers: &mut Leavers) {
    let mut kept = 0;
    for at in 0..LEAVERS {
        if leavers[at].is_some() {
            leavers.swap(kept, at);
            kept += 1;
        }
    }
}

pub(crate) fn leavers_inserted(leavers: &mut Leavers, at: usize) {
    for leaver in leavers.iter_mut().flatten() {
        leaver.before += usize::from(at < leaver.before);
        leaver.landing = leaver.landing.map(|landing| landing + usize::from(at <= landing));
    }
}

pub(crate) fn leavers_removed(leavers: &mut Leavers, at: usize) {
    for leaver in leavers.iter_mut().flatten() {
        leaver.before -= usize::from(at < leaver.before);
        leaver.landing = leaver.landing.filter(|&landing| landing != at).map(|landing| landing - usize::from(at < landing));
    }
}

pub(crate) fn leavers_moved(leavers: &mut Leavers, from: usize, to: usize) {
    for leaver in leavers.iter_mut().flatten() {
        let carried = leaver.landing == Some(from);
        leaver.before -= usize::from(from < leaver.before);
        leaver.before += usize::from(to < leaver.before);
        leaver.landing = if carried { Some(to) } else { leaver.landing.map(|landing| landing - usize::from(from < landing)).map(|landing| landing + usize::from(to <= landing)) };
    }
}

pub(crate) struct Engage {
    fade: Fade,
    wait: usize,
    on: bool,
    held: bool,
    latency: usize,
    dry: Dry,
    kept: usize,
    cold: bool,
    line: Line,
}

fn share(at: usize, span: usize) -> f32 {
    if at == 0 {
        0.0
    } else if at >= span {
        1.0
    } else {
        (0.5 - 0.5 * (std::f64::consts::PI * at as f64 / span as f64).cos()) as f32
    }
}

fn fade_span(sample_rate: f64) -> usize {
    ((FADE_SECONDS * sample_rate).round() as usize).max(1)
}

pub(crate) struct Closing {
    span: usize,
    at: usize,
}

impl Closing {
    pub(crate) fn new(sample_rate: f64) -> Closing {
        let span = fade_span(sample_rate);
        Closing { span, at: span }
    }

    pub(crate) fn open(&mut self) {
        self.at = self.span;
    }

    pub(crate) fn silent(&self) -> bool {
        self.at == 0
    }

    pub(crate) fn apply(&mut self, l: &mut [f32], r: &mut [f32], left: Option<i64>) {
        let (n, span) = (l.len().min(r.len()), self.span);
        let aim = |i: usize| left.map_or(span, |left| (left - i as i64).clamp(0, span as i64) as usize);
        if self.at == span && aim(n.saturating_sub(1)) == span {
            return;
        }
        if self.at == 0 && aim(0) == 0 {
            l[..n].fill(0.0);
            r[..n].fill(0.0);
            return;
        }
        for i in 0..n {
            let aim = aim(i);
            self.at = if aim < self.at { self.at - 1 } else { (self.at + 1).min(aim) };
            let gain = share(self.at, span);
            l[i] *= gain;
            r[i] *= gain;
        }
    }
}

#[derive(Clone, Copy)]
struct Dry {
    from: usize,
    to: usize,
    onward: bool,
    turn: Fade,
}

impl Dry {
    fn new(sample_rate: f64) -> Dry {
        Dry { from: 0, to: 0, onward: false, turn: Fade::new(FADE_SECONDS, sample_rate) }
    }

    fn aim(&self) -> usize {
        if self.onward { self.to } else { self.from }
    }

    fn other(&self) -> usize {
        if self.onward { self.from } else { self.to }
    }

    fn settled(&self) -> bool {
        self.turn.done(self.onward)
    }

    fn still(&self, latency: usize) -> bool {
        self.settled() && self.aim() == latency
    }

    fn deepest(&self) -> usize {
        if self.settled() { self.aim() } else { self.from.max(self.to) }
    }

    fn snap(&mut self, latency: usize) {
        (self.from, self.to) = (latency, latency);
        self.turn.settle(self.onward);
    }

    fn retarget(&mut self, latency: usize) {
        if latency == self.aim() {
            return;
        }
        if latency == self.other() {
            self.onward = !self.onward;
        } else if self.settled() {
            if self.onward {
                self.from = latency;
            } else {
                self.to = latency;
            }
            self.onward = !self.onward;
        }
    }

    fn step(&mut self, history: usize) {
        if self.aim() <= history {
            self.turn.tick(self.onward);
        }
    }

    fn weight(&self) -> f32 {
        self.turn.share() as f32
    }
}

impl Engage {
    pub(crate) fn new(kind: fx::Kind, on: bool, sample_rate: f64, max_frames: usize) -> Engage {
        let mut fade = Fade::new(FADE_SECONDS, sample_rate);
        fade.settle(on);
        Engage { fade, wait: 0, on, held: false, latency: 0, dry: Dry::new(sample_rate), kept: usize::MAX, cold: true, line: Line::new(kind.most_latency(sample_rate) + max_frames) }
    }

    fn steady(&self) -> bool {
        !self.fading() && self.dry.still(self.latency)
    }

    pub(crate) fn fading(&self) -> bool {
        self.wait > 0 || !self.fade.done(self.on)
    }

    pub(crate) fn sounding(&self) -> bool {
        self.on || self.fade.sounding()
    }

    pub(crate) fn delays(&self) -> bool {
        self.latency > 0 || self.dry.deepest() > 0
    }

    pub(crate) fn hold(&mut self, held: bool) {
        self.held = held;
    }

    pub(crate) fn settle(&mut self, on: bool) {
        self.on = on && !self.held;
        self.fade.settle(self.on);
        self.wait = 0;
    }

    pub(crate) fn enter(&mut self) {
        self.settle(false);
        self.cold = false;
        self.kept = 0;
    }

    pub(crate) fn reset(&mut self, on: bool) {
        self.settle(on);
        if !on {
            self.line.clear();
            self.cold = true;
            self.kept = usize::MAX;
        }
    }

    pub(crate) fn begin(&mut self, on: bool, latency: usize, l: &[f32], r: &[f32]) -> bool {
        let on = on && !self.held;
        let n = l.len().min(r.len());
        let latency = latency.min(self.line.len().saturating_sub(n));
        self.latency = latency;
        if std::mem::take(&mut self.cold) || (self.on && !self.fading()) {
            self.dry.snap(latency);
        } else {
            self.dry.retarget(latency);
        }
        if on != self.on {
            let left = self.on;
            self.on = on;
            self.wait = if self.fade.done(left) { latency } else { 0 };
        }
        if self.steady() && (self.on || latency == 0) {
            self.kept = 0;
            return self.on;
        }
        self.line.push(&l[..n], &r[..n]);
        self.kept = self.kept.saturating_add(n);
        self.sounding()
    }

    pub(crate) fn end(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.steady() {
            if !self.on && self.latency > 0 {
                self.line.read(self.latency, l, r);
            }
            return;
        }
        let n = l.len().min(r.len());
        let history = self.kept.saturating_sub(n);
        for i in 0..n {
            let gain = if self.wait > 0 {
                self.wait -= 1;
                self.fade.share()
            } else {
                self.fade.tick(self.on)
            } as f32;
            self.dry.step(history.saturating_add(i));
            let weight = self.dry.weight();
            let back = n - i;
            let (from_l, from_r) = self.line.at(back + self.dry.from);
            let (to_l, to_r) = self.line.at(back + self.dry.to);
            let (dry_l, dry_r) = (blend(from_l, to_l, weight), blend(from_r, to_r, weight));
            l[i] = l[i] * gain + dry_l * (1.0 - gain);
            r[i] = r[i] * gain + dry_r * (1.0 - gain);
        }
    }
}
