use super::Line;

const FADE_SECONDS: f64 = 0.02;

pub(crate) struct Engage {
    span: usize,
    at: usize,
    wait: usize,
    on: bool,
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

impl Engage {
    pub(crate) fn new(kind: fx::Kind, on: bool, sample_rate: f64, max_frames: usize) -> Engage {
        let span = ((FADE_SECONDS * sample_rate).round() as usize).max(1);
        Engage { span, at: if on { span } else { 0 }, wait: 0, on, latency: 0, line: Line::new(kind.most_latency(sample_rate) + max_frames) }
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

    pub(crate) fn settle(&mut self, on: bool) {
        self.on = on;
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
