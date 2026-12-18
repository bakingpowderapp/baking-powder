use super::*;

const UNMATCHED: i64 = i64::MAX;

#[derive(Clone, Copy)]
struct Listen {
    transport: Transport,
    cut: i64,
    before: i64,
}

impl Listen {
    fn edge(&self, play: &Play, came: i64, at: i64) -> i64 {
        let (first, last) = (self.transport.frame_of(play.start), self.transport.frame_of(play.end));
        if came >= self.before || first >= self.cut || first > at || last <= at {
            return 0;
        }
        let risen = at.min(self.cut - 1) - first + 1;
        risen.min(last - at).clamp(0, SPLICE as i64)
    }
}

impl Renderer {
    pub(super) fn sounding(&self) -> bool {
        self.playing || self.tail.is_some() || self.span.is_some()
    }

    pub(super) fn hand_over(&mut self, now: i64) {
        if !self.playing || self.lifted == now {
            return;
        }
        if self.tail.is_none() {
            self.tail = Some(Outgoing::on(self.line().transport()));
        }
        self.lifted = now;
    }

    pub(super) fn tail_runs(&self, ready: usize) -> bool {
        self.playing && self.tail.is_some_and(|outgoing| outgoing.done > 0) && self.pending[..ready].iter().any(|message| matches!(message, Message::Tempo { .. }))
    }

    fn listens(&self, now: i64) -> [Option<Listen>; 2] {
        let live = self.playing.then(|| Listen { transport: self.line().transport(), cut: NEVER, before: NEVER });
        let tail = self.tail.map(|outgoing| {
            let began = now - outgoing.done as i64;
            Listen { transport: outgoing.transport, cut: began, before: began }
        });
        [live, tail]
    }

    pub(super) fn land_plays(&self, track: usize, plays: Vec<Play>, now: i64) {
        let Some(mut strip) = self.table.tracks.get(track).and_then(|cell| hold(&cell.strip)) else {
            self.retire(Displaced::Plays(plays));
            return;
        };
        let fading = !strip.gone.is_empty() && strip.gone_at != now && now < strip.gone_at + SPLICE as i64;
        if fading && self.sounding() {
            if let Some(stale) = strip.waiting.replace(plays) {
                self.retire(Displaced::Plays(stale));
            }
            self.ebbing.set(true);
            return;
        }
        if let Some(stale) = strip.waiting.take() {
            self.retire(Displaced::Plays(stale));
        }
        self.lay(&mut strip, plays, now);
    }

    pub(super) fn settle_plays(&self) {
        if !self.ebbing.get() {
            return;
        }
        let now = self.frame;
        let mut ebbing = false;
        for cell in self.table.tracks.iter().take(self.count) {
            let Some(mut strip) = hold(&cell.strip) else {
                ebbing = true;
                continue;
            };
            if strip.gone.is_empty() && strip.waiting.is_none() {
                continue;
            }
            let fading = !strip.gone.is_empty() && now < strip.gone_at + SPLICE as i64 && self.sounding();
            if fading || self.retired.load(Ordering::Relaxed) + 2 > BUDGET {
                ebbing = true;
                continue;
            }
            match strip.waiting.take() {
                Some(plays) => self.lay(&mut strip, plays, now),
                None => self.retire(Displaced::Plays(std::mem::take(&mut strip.gone))),
            }
            ebbing |= !strip.gone.is_empty();
        }
        self.ebbing.set(ebbing);
    }

    fn lay(&self, strip: &mut Strip, mut plays: Vec<Play>, now: i64) {
        if !strip.gone.is_empty() {
            let gone = std::mem::take(&mut strip.gone);
            if strip.gone_at == now {
                let unheard = std::mem::replace(&mut strip.plays, gone);
                for play in &mut strip.plays {
                    play.went = NEVER;
                }
                self.retire(Displaced::Plays(unheard));
            } else {
                self.retire(Displaced::Plays(gone));
            }
        }
        let leaving = if self.sounding() {
            self.splice_plays(&mut strip.plays, &mut plays, now)
        } else {
            self.keep_swaps(&strip.plays, &mut plays, now, |_| true);
            false
        };
        let old = std::mem::replace(&mut strip.plays, plays);
        if leaving {
            strip.gone = old;
            strip.gone_at = now;
            self.ebbing.set(true);
        } else {
            self.retire(Displaced::Plays(old));
        }
    }

    fn keep_swaps(&self, old: &[Play], plays: &mut [Play], now: i64, unmatched: impl Fn(&Play) -> bool) {
        let swaps = old.iter().any(|was| was.swapping(now, self.sample_rate));
        let lent = if swaps { old } else { &[] };
        for play in plays.iter_mut().filter(|play| unmatched(play)) {
            play.swap_in(lent, now, self.sample_rate);
        }
    }

    fn splice_plays(&self, old: &mut [Play], plays: &mut [Play], now: i64) -> bool {
        let listens = self.listens(now);
        let listens = listens.iter().flatten();
        for play in plays.iter_mut() {
            play.came = UNMATCHED;
        }
        let mut from = 0;
        for play in plays.iter_mut() {
            while old.get(from).is_some_and(|was| was.start < play.start) {
                from += 1;
            }
            if let Some(was) = old[from..].iter_mut().take_while(|was| was.start == play.start).find(|was| was.went == NEVER && **was == *play) {
                play.carry(was, now);
                was.went = LONG_AGO;
            }
        }
        for play in plays.iter_mut().filter(|play| play.came == UNMATCHED) {
            if !listens.clone().any(|listen| listen.edge(play, LONG_AGO, now) > 0) {
                continue;
            }
            let same = |was: &Play| listens.clone().all(|listen| listen.edge(was, was.came, now) == listen.edge(play, was.came, now));
            if let Some(was) = old.iter_mut().find(|was| was.went == NEVER && was.alike(play) && same(was)) {
                play.carry(was, now);
                was.went = LONG_AGO;
            }
        }
        self.keep_swaps(old, plays, now, |play| play.came == UNMATCHED);
        for play in plays.iter_mut().filter(|play| play.came == UNMATCHED) {
            play.came = now;
        }
        let mut leaving = false;
        for was in old.iter_mut().filter(|was| was.went == NEVER) {
            let heard = was.came < now && listens.clone().any(|listen| listen.edge(was, was.came, now - 1) > 0 && listen.edge(was, was.came, now) > 0);
            was.went = if heard { now } else { LONG_AGO };
            leaving |= heard;
        }
        leaving
    }
}
