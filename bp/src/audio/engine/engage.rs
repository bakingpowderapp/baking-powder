use super::{Delay, Insert, Line, RACK_ROWS, RowLag, moved_index};
use crate::audio::Banded;
use sdk::dsp::{Fade, Shift, blend};

pub(super) const FADE_SECONDS: f64 = 0.02;

pub(crate) const LEAVERS: usize = 2 * RACK_ROWS;

pub(crate) const CARRIED: usize = RACK_ROWS;

pub(crate) struct Leaver {
    pub(crate) before: usize,
    pub(crate) lag: RowLag,
    pub(crate) going: Going,
    pub(crate) landing: Option<usize>,
    pub(crate) band: Option<Banded>,
    pub(crate) seen: u64,
}

pub(crate) enum Going {
    Unit(Insert),
    Sound { core: usize, swell: Swell },
}

impl Leaver {
    pub(crate) fn unit(before: usize, lag: RowLag, insert: Insert, landing: Option<usize>) -> Leaver {
        Leaver { before, lag, going: Going::Unit(insert), landing, band: None, seen: 0 }
    }

    pub(crate) fn sound(before: usize, core: usize, swell: Swell) -> Leaver {
        Leaver { before, lag: RowLag::default(), going: Going::Sound { core, swell }, landing: None, band: None, seen: 0 }
    }

    pub(crate) fn within(self, band: Option<Banded>) -> Leaver {
        Leaver { band, ..self }
    }

    pub(crate) fn gone(&self) -> bool {
        match &self.going {
            Going::Unit(Insert::Effect { engage, .. }) => !engage.sounding(),
            Going::Unit(Insert::Bus { glides, sums, .. }) => glides.iter().all(|glide| glide.steady() == Some(1.0)) && sums.iter().all(Delay::quiet),
            Going::Unit(_) => true,
            Going::Sound { swell, .. } => swell.gone(),
        }
    }

    pub(crate) fn splits(&self) -> bool {
        matches!(self.going, Going::Unit(Insert::Bus { .. }))
    }

    pub(crate) fn delays(&self) -> bool {
        matches!(&self.going, Going::Unit(Insert::Bus { sums, .. }) if sums.iter().any(|sum| sum.offset > 0))
    }

    pub(crate) fn sounds(&self, carried: usize) -> Option<&Swell> {
        match &self.going {
            Going::Sound { core, swell } if *core == carried => Some(swell),
            _ => None,
        }
    }

    pub(crate) fn sounds_mut(&mut self, carried: usize) -> Option<&mut Swell> {
        match &mut self.going {
            Going::Sound { core, swell } if *core == carried => Some(swell),
            _ => None,
        }
    }
}

pub(crate) struct Carried {
    pub(crate) insert: Insert,
    pub(crate) landing: Option<usize>,
    pub(crate) home: usize,
    pub(crate) heard: Option<Fade>,
    pub(crate) rolled: u64,
    pub(crate) lagged: u64,
}

impl Carried {
    pub(crate) fn new(insert: Insert, landing: Option<usize>, home: usize) -> Carried {
        let heard = match &insert {
            Insert::Core { heard, .. } => *heard,
            _ => None,
        };
        Carried { insert, landing, home, heard, rolled: 0, lagged: 0 }
    }

    pub(crate) fn fed(&self) -> usize {
        self.landing.unwrap_or(self.home)
    }
}

pub(crate) struct Leavers {
    pub(crate) chain: Vec<Option<Leaver>>,
    pub(crate) cores: Vec<Option<Carried>>,
}

impl Leavers {
    pub(crate) fn occupied(&self) -> bool {
        self.leaving() || self.cores.iter().any(Option::is_some)
    }

    pub(crate) fn leaving(&self) -> bool {
        self.chain.first().is_some_and(Option::is_some)
    }

    pub(crate) fn carries(&self) -> bool {
        self.chain.iter().map_while(Option::as_ref).any(|leaver| matches!(leaver.going, Going::Sound { .. }))
    }

    pub(crate) fn room(&self) -> usize {
        self.chain.len() - self.chain.iter().take_while(|held| held.is_some()).count()
    }

    pub(crate) fn free_core(&self) -> Option<usize> {
        self.cores.iter().position(Option::is_none)
    }

    pub(crate) fn spare_cores(&self) -> usize {
        self.cores.iter().filter(|held| held.is_none()).count()
    }

    pub(crate) fn carrying(&self, row: usize) -> Option<usize> {
        self.cores.iter().position(|carried| carried.as_ref().is_some_and(|carried| carried.landing == Some(row)))
    }

    pub(crate) fn fall(&mut self, carried: usize) {
        for swell in self.chain.iter_mut().flatten().filter_map(|leaver| leaver.sounds_mut(carried)) {
            swell.turn(false);
        }
    }

    pub(crate) fn land(&mut self, carried: usize, row: usize, sample_rate: f64) -> bool {
        self.fall(carried);
        let found = self.chain.iter().position(|held| held.as_ref().is_some_and(|leaver| leaver.before == row && leaver.sounds(carried).is_some()));
        match found {
            Some(found) => {
                if let Some(swell) = self.chain[found].as_mut().and_then(|leaver| leaver.sounds_mut(carried)) {
                    swell.turn(true);
                }
                for after in self.chain[found + 1..].iter_mut().flatten().filter(|after| after.before == row) {
                    after.before += 1;
                }
            }
            None => {
                let rank = leavers_rank(self, row);
                if leavers_join(self, rank, Leaver::sound(row, carried, Swell::rising(sample_rate))).is_some() {
                    return false;
                }
            }
        }
        if let Some(held) = self.cores[carried].as_mut() {
            held.landing = Some(row);
            held.home = row;
        }
        true
    }

    pub(crate) fn arrived(&self, carried: usize) -> bool {
        let Some(landing) = self.cores[carried].as_ref().and_then(|held| held.landing) else {
            return false;
        };
        let mut sounds = self.chain.iter().flatten().filter_map(|leaver| leaver.sounds(carried).map(|swell| (leaver.before, swell)));
        sounds.all(|(before, swell)| swell.gone() || (swell.full() && before == landing))
    }

    pub(crate) fn faded(&self, carried: usize) -> bool {
        self.cores[carried].as_ref().is_some_and(|held| held.landing.is_none()) && self.chain.iter().flatten().filter_map(|leaver| leaver.sounds(carried)).all(Swell::gone)
    }

    pub(crate) fn step(&mut self, carried: usize, frames: usize) {
        for swell in self.chain.iter_mut().map_while(Option::as_mut).filter_map(|leaver| leaver.sounds_mut(carried)) {
            swell.step(frames);
        }
    }
}

pub(crate) fn no_leavers(carries: bool) -> Leavers {
    Leavers { chain: (0..LEAVERS).map(|_| None).collect(), cores: (0..if carries { CARRIED } else { 0 }).map(|_| None).collect() }
}

pub(crate) fn leavers_rank(leavers: &Leavers, at: usize) -> usize {
    leavers.chain.iter().take_while(|held| held.as_ref().is_some_and(|leaver| leaver.before <= at)).count()
}

pub(crate) fn leavers_join(leavers: &mut Leavers, rank: usize, leaver: Leaver) -> Option<Leaver> {
    let chain = &mut leavers.chain;
    let count = chain.iter().take_while(|held| held.is_some()).count();
    if count == chain.len() || rank > count {
        return Some(leaver);
    }
    chain[rank..=count].rotate_right(1);
    chain[rank] = Some(leaver);
    None
}

pub(crate) fn leavers_compact(leavers: &mut Leavers) {
    let chain = &mut leavers.chain;
    let mut kept = 0;
    for at in 0..chain.len() {
        if chain[at].is_some() {
            chain.swap(kept, at);
            kept += 1;
        }
    }
}

pub(crate) fn leavers_inserted(leavers: &mut Leavers, at: usize) {
    for leaver in leavers.chain.iter_mut().flatten() {
        leaver.before += usize::from(at < leaver.before);
        leaver.landing = leaver.landing.map(|landing| landing + usize::from(at <= landing));
    }
    for carried in leavers.cores.iter_mut().flatten() {
        carried.home += usize::from(at < carried.home);
        carried.landing = carried.landing.map(|landing| landing + usize::from(at <= landing));
    }
    follow(leavers);
}

pub(crate) fn leavers_removed(leavers: &mut Leavers, at: usize) {
    for leaver in leavers.chain.iter_mut().flatten() {
        leaver.before -= usize::from(at < leaver.before);
        leaver.landing = leaver.landing.filter(|&landing| landing != at).map(|landing| landing - usize::from(at < landing));
    }
    for carried in leavers.cores.iter_mut().flatten() {
        carried.home -= usize::from(at < carried.home);
        if carried.landing == Some(at) {
            carried.home = at;
        }
        carried.landing = carried.landing.filter(|&landing| landing != at).map(|landing| landing - usize::from(at < landing));
    }
}

pub(crate) fn leavers_moved(leavers: &mut Leavers, from: usize, to: usize) {
    let moved = |landing: usize| moved_index(landing, from, to);
    for leaver in leavers.chain.iter_mut().flatten() {
        leaver.before -= usize::from(from < leaver.before);
        leaver.before += usize::from(to < leaver.before);
        leaver.landing = leaver.landing.map(moved);
    }
    for carried in leavers.cores.iter_mut().flatten() {
        carried.home -= usize::from(from < carried.home);
        carried.home += usize::from(to < carried.home);
        carried.landing = carried.landing.map(moved);
    }
    follow(leavers);
}

fn follow(leavers: &mut Leavers) {
    for carried in 0..leavers.cores.len() {
        let Some(row) = leavers.cores[carried].as_ref().and_then(|held| held.landing) else {
            continue;
        };
        let strayed = leavers.chain.iter().position(|held| held.as_ref().is_some_and(|leaver| leaver.before != row && leaver.sounds(carried).is_some_and(|swell| swell.on)));
        let Some(mut leaver) = strayed.and_then(|at| leavers.chain[at].take()) else {
            continue;
        };
        leavers_compact(leavers);
        leaver.before = row;
        let rank = leavers_rank(leavers, row);
        leavers_join(leavers, rank, leaver);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Swell {
    span: usize,
    from: usize,
    at: usize,
    on: bool,
}

impl Swell {
    pub(crate) fn rising(sample_rate: f64) -> Swell {
        Swell { span: fade_span(sample_rate), from: 0, at: 0, on: true }
    }

    pub(crate) fn falling(sample_rate: f64) -> Swell {
        let span = fade_span(sample_rate);
        Swell { span, from: span, at: span, on: false }
    }

    fn settled(on: bool, sample_rate: f64) -> Swell {
        let span = fade_span(sample_rate);
        let at = if on { span } else { 0 };
        Swell { span, from: at, at, on }
    }

    fn rests(&self) -> bool {
        self.from == if self.on { self.span } else { 0 }
    }

    pub(crate) fn turn(&mut self, on: bool) {
        self.on = on;
    }

    pub(crate) fn step(&mut self, frames: usize) {
        self.from = self.at;
        self.at = if self.on { (self.at + frames).min(self.span) } else { self.at.saturating_sub(frames) };
    }

    pub(crate) fn gain(&self, frame: usize) -> f32 {
        share(if self.on { (self.from + frame + 1).min(self.span) } else { self.from.saturating_sub(frame + 1) }, self.span)
    }

    pub(crate) fn gone(&self) -> bool {
        !self.on && self.at == 0
    }

    pub(crate) fn full(&self) -> bool {
        self.on && self.at == self.span
    }

    fn mirror(&mut self) {
        self.from = self.span - self.from;
        self.at = self.span - self.at;
    }

    fn leads(&self) -> bool {
        2 * self.at >= self.span
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Gate {
    on: bool,
    swell: Option<Swell>,
}

impl Gate {
    pub(crate) const OPEN: Gate = Gate { on: true, swell: None };

    pub(crate) fn turn(&mut self, on: bool, sample_rate: f64) {
        if on == self.on {
            return;
        }
        let was = self.on;
        self.swell.get_or_insert_with(|| Swell::settled(was, sample_rate)).turn(on);
        self.on = on;
    }

    pub(crate) fn snap(&mut self, on: bool) {
        *self = Gate { on, swell: None };
    }

    pub(crate) fn settle(&mut self) {
        self.swell = None;
    }

    pub(crate) fn step(&mut self, frames: usize) {
        if let Some(swell) = &mut self.swell {
            swell.step(frames);
            if swell.rests() {
                self.swell = None;
            }
        }
    }

    pub(crate) fn on(&self) -> bool {
        self.on
    }

    pub(crate) fn sounds(&self) -> bool {
        self.on || self.swell.is_some()
    }

    pub(crate) fn steady(&self) -> bool {
        self.swell.is_none()
    }

    pub(crate) fn gain(&self, frame: usize) -> f32 {
        match &self.swell {
            Some(swell) => swell.gain(frame),
            None if self.on => 1.0,
            None => 0.0,
        }
    }

    pub(crate) fn mirror(&mut self) {
        if let Some(swell) = &mut self.swell {
            swell.mirror();
        }
    }

    pub(crate) fn leads(&self) -> bool {
        self.swell.map_or(self.on, |swell| swell.leads())
    }
}

pub(crate) struct Engage {
    fade: Fade,
    wait: usize,
    on: bool,
    held: bool,
    latency: usize,
    dry: Shift<usize>,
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

impl Engage {
    pub(crate) fn new(kind: fx::Kind, on: bool, sample_rate: f64, max_frames: usize) -> Engage {
        let mut fade = Fade::new(FADE_SECONDS, sample_rate);
        fade.settle(on);
        Engage { fade, wait: 0, on, held: false, latency: 0, dry: Shift::new(0, FADE_SECONDS, sample_rate), kept: usize::MAX, cold: true, line: Line::new(kind.most_latency(sample_rate) + max_frames) }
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
        let (from, to) = self.dry.ends();
        self.latency > 0 || if self.dry.settled() { self.dry.aim() > 0 } else { from.max(to) > 0 }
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
            let weight = if self.dry.aim() <= history.saturating_add(i) { self.dry.tick() } else { self.dry.weight() };
            let (back, (from, to)) = (n - i, self.dry.ends());
            let (from_l, from_r) = self.line.at(back + from);
            let (to_l, to_r) = self.line.at(back + to);
            let (dry_l, dry_r) = (blend(from_l, to_l, weight), blend(from_r, to_r, weight));
            l[i] = l[i] * gain + dry_l * (1.0 - gain);
            r[i] = r[i] * gain + dry_r * (1.0 - gain);
        }
    }
}
