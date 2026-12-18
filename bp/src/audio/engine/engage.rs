use super::{Insert, Line, RowLag};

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
    span: usize,
    at: usize,
    wait: usize,
    on: bool,
    held: bool,
    latency: usize,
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

impl Engage {
    pub(crate) fn new(kind: fx::Kind, on: bool, sample_rate: f64, max_frames: usize) -> Engage {
        let span = fade_span(sample_rate);
        Engage { span, at: if on { span } else { 0 }, wait: 0, on, held: false, latency: 0, line: Line::new(kind.most_latency(sample_rate) + max_frames) }
    }

    fn rest(&self) -> usize {
        if self.on { self.span } else { 0 }
    }

    fn steady(&self) -> bool {
        self.wait == 0 && self.at == self.rest()
    }

    pub(crate) fn fading(&self) -> bool {
        !self.steady()
    }

    pub(crate) fn sounding(&self) -> bool {
        self.on || self.at > 0
    }

    pub(crate) fn delays(&self) -> bool {
        self.latency > 0
    }

    pub(crate) fn hold(&mut self, held: bool) {
        self.held = held;
    }

    pub(crate) fn settle(&mut self, on: bool) {
        self.on = on && !self.held;
        self.at = self.rest();
        self.wait = 0;
    }

    pub(crate) fn reset(&mut self, on: bool) {
        self.settle(on);
        if !on {
            self.line.clear();
        }
    }

    pub(crate) fn begin(&mut self, on: bool, latency: usize, l: &[f32], r: &[f32]) -> bool {
        let on = on && !self.held;
        let n = l.len().min(r.len());
        let latency = latency.min(self.line.len().saturating_sub(n));
        if self.steady() && !self.on && self.latency == 0 && latency > 0 {
            self.line.clear();
        }
        self.latency = latency;
        if on != self.on {
            let left = self.rest();
            self.on = on;
            self.wait = if self.at == left { self.latency } else { 0 };
        }
        if self.steady() && (self.on || self.latency == 0) {
            return self.on;
        }
        self.line.push(&l[..n], &r[..n]);
        self.fading()
    }

    pub(crate) fn end(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.steady() {
            if !self.on && self.latency > 0 {
                self.line.read(self.latency, l, r);
            }
            return;
        }
        let (span, on) = (self.span, self.on);
        let (mut at, mut wait) = (self.at, self.wait);
        self.line.blend(self.latency, l, r, || {
            if wait > 0 {
                wait -= 1;
            } else if on {
                at = (at + 1).min(span);
            } else {
                at = at.saturating_sub(1);
            }
            share(at, span)
        });
        (self.at, self.wait) = (at, wait);
    }
}
