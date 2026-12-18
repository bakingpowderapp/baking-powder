use super::*;

const CROWDED_SECONDS: f64 = 1.0;

const DIP_PATIENCE_SECONDS: f64 = 0.1;

const HOSTS: usize = TRACKS + SEND_COUNT + 1;

struct Room {
    chain: [usize; HOSTS],
    cores: [usize; HOSTS],
}

impl Room {
    fn of(table: &Table) -> Room {
        let mut room = Room { chain: [0; HOSTS], cores: [0; HOSTS] };
        for at in 0..HOSTS {
            if let Some(leavers) = table.leaving(Room::host(at)).and_then(grab) {
                (room.chain[at], room.cores[at]) = (leavers.room(), leavers.spare_cores());
            }
        }
        room
    }

    fn host(at: usize) -> Host {
        match at.checked_sub(TRACKS) {
            None => Host::Track(at),
            Some(send) if send < SEND_COUNT => Host::Send(send),
            Some(_) => Host::Master,
        }
    }

    fn at(host: Host) -> usize {
        match host {
            Host::Track(track) => track.min(TRACKS - 1),
            Host::Send(send) => TRACKS + send.min(SEND_COUNT - 1),
            Host::Master => HOSTS - 1,
        }
    }

    fn needed(message: &Message) -> bool {
        matches!(message, Message::InsertRow { .. } | Message::RemoveRow { .. } | Message::MoveRow { .. } | Message::Turn { .. })
    }

    fn take(&mut self, message: &Message) -> bool {
        let (host, places, carries) = match message {
            Message::Clear => {
                for at in 0..HOSTS {
                    (self.chain[at], self.cores[at]) = (LEAVERS, if at < TRACKS { CARRIED } else { 0 });
                }
                return true;
            }
            Message::Insert { .. } | Message::Remove { .. } | Message::Move { .. } => {
                let (chain, cores) = (self.chain[..TRACKS].iter().min().copied().unwrap_or(0), self.cores[..TRACKS].iter().min().copied().unwrap_or(0));
                self.chain[..TRACKS].fill(chain);
                self.cores[..TRACKS].fill(cores);
                return true;
            }
            Message::InsertRow { host, .. } => (*host, 1, false),
            Message::RemoveRow { host, .. } => (*host, 1, true),
            Message::MoveRow { host, insert: Some(_), .. } => (*host, 2, true),
            Message::MoveRow { host, insert: None, .. } => (*host, 1, false),
            Message::Turn { host, .. } => (*host, 1, false),
            _ => return true,
        };
        let at = Room::at(host);
        let cores = usize::from(carries && host.track().is_some());
        let fits = self.chain[at] >= places && self.cores[at] >= cores;
        self.chain[at] = self.chain[at].saturating_sub(places);
        self.cores[at] = self.cores[at].saturating_sub(cores);
        fits
    }
}

impl Renderer {
    fn idle(&self) -> bool {
        if self.table.idle() {
            return true;
        }
        if self.patience < PATIENT {
            return false;
        }
        let began = Instant::now();
        while !self.table.idle() {
            if began.elapsed() >= self.patience {
                return false;
            }
            std::hint::spin_loop();
        }
        true
    }

    pub(crate) fn drain(&mut self) {
        self.unspill();
        if !self.idle() {
            return;
        }
        if self.leaving.get() {
            self.let_go(false);
        }
        if self.departing > 0 && self.ready == 0 {
            self.let_tracks_go();
        }
        self.settle_plays();
        if matches!(self.splice, Splice::Down(_)) {
            return;
        }
        while self.pending.len() < self.pending.capacity()
            && let Ok(message) = self.receiver.try_recv()
        {
            self.pending.push(message);
        }
        let ready = self.affordable();
        if self.splice == Splice::Held {
            self.dipped = None;
            self.install_ready(ready);
            if !self.parted {
                self.splice = Splice::Up(0);
            }
            return;
        }
        if self.closed_at.is_some() && !self.closing.silent() {
            return;
        }
        if self.pending[..ready].iter().any(|message| matches!(message, Message::Split | Message::Mend(_) | Message::Sweep(_)) || (!self.quiet && matches!(message, Message::Clear)) || (self.playing && (matches!(message, Message::Timing(plan) if plan.moves) || self.crosses(message)))) {
            self.ready = ready;
            self.splice = self.splice.down();
            return;
        }
        let ready = self.roomy(ready);
        if self.dipping(ready) {
            return;
        }
        if self.tail_runs(ready) {
            return;
        }
        self.install_ready(ready);
    }

    fn dips(&self, ready: usize) -> impl Iterator<Item = (Host, RowId)> + '_ {
        self.pending[..ready].iter().enumerate().filter_map(|(at, message)| match message {
            Message::Dip { host, id } => self.host_before(at, *host).map(|host| (host, *id)),
            _ => None,
        })
    }

    fn host_before(&self, at: usize, host: Host) -> Option<Host> {
        let Host::Track(track) = host else {
            return Some(host);
        };
        self.pending[..at].iter().rev().try_fold(track, |track, message| match *message {
            Message::Move { from, to } => Some(moved_index(track, to, from)),
            Message::Insert { at, .. } if track == at => None,
            Message::Insert { at, .. } if track > at => Some(track - 1),
            Message::Remove { at } if track >= at => Some(track + 1),
            _ => Some(track),
        })
        .map(Host::Track)
    }

    fn dipping(&mut self, ready: usize) -> bool {
        if self.playing && self.dips(ready).next().is_some() {
            let low = self.dips(ready).fold(true, |low, (host, id)| self.sink(host, id) && low);
            let patience = (DIP_PATIENCE_SECONDS * self.sample_rate) as i64;
            if !low && self.dipped.is_none_or(|since| self.frame - since < patience) {
                self.dipped.get_or_insert(self.frame);
                return true;
            }
        }
        self.dipped = None;
        false
    }

    fn parallel(&self, host: Host, id: RowId) -> Option<(usize, MutexGuard<'_, Option<Insert>>)> {
        let rows = self.table.rows(host)?;
        let len = Table::len(rows);
        rows[..len].iter().enumerate().find_map(|(at, row)| {
            let row = grab(row)?;
            matches!(row.as_ref(), Some(Insert::Effect { slot, .. }) if slot.id.same(id) && matches!(slot.params, fx::Params::Parallel(_))).then_some((at, row))
        })
    }

    fn sink(&self, host: Host, id: RowId) -> bool {
        let Some((_, mut row)) = self.parallel(host, id) else {
            return true;
        };
        let Some(Insert::Effect { unit, engage, twin, .. }) = row.as_mut() else {
            return true;
        };
        unit.hold(true);
        let mut low = unit.low() || !engage.sounding();
        if let Some(twin) = twin.as_deref_mut() {
            twin.unit.hold(true);
            low &= twin.unit.low() || !twin.engage.sounding();
        }
        low
    }

    fn lift(&self, host: Host, id: RowId) {
        self.drop_banded(host, id);
        if let Some((_, mut row)) = self.parallel(host, id)
            && let Some(Insert::Effect { unit, twin, .. }) = row.as_mut()
        {
            unit.hold(false);
            if let Some(twin) = twin.as_deref_mut() {
                twin.unit.hold(false);
            }
        }
    }

    fn drop_banded(&self, host: Host, id: RowId) {
        let (Some(rows), Some(mut leavers)) = (self.table.rows(host), self.table.leaving(host).and_then(grab)) else {
            return;
        };
        for held in &mut leavers.chain {
            if let Some(leaver) = held.take_if(|leaver| leaver.band.is_some_and(|banded| banded.head.same(id))) {
                self.settle_leaver(rows, leaver);
            }
        }
        leavers_compact(&mut leavers);
    }

    fn crosses(&self, message: &Message) -> bool {
        let Message::InsertRow { host, insert: Insert::Bus { .. }, .. } = message else {
            return false;
        };
        self.table.leaving(*host).and_then(grab).is_some_and(|leavers| leavers.chain.iter().map_while(Option::as_ref).any(Leaver::delays))
    }

    fn roomy(&mut self, ready: usize) -> usize {
        let patience = (CROWDED_SECONDS * self.sample_rate) as i64;
        if !self.pending[..ready].iter().any(Room::needed) || self.crowded.is_some_and(|since| self.frame - since >= patience) {
            self.crowded = None;
            return ready;
        }
        let mut room = Room::of(&self.table);
        let (mut open, mut fits) = (false, 0);
        for (at, message) in self.pending[..ready].iter().enumerate() {
            open = match message {
                Message::Begin => true,
                Message::Split | Message::Commit => false,
                _ => open,
            };
            if !room.take(message) {
                break;
            }
            if !open {
                fits = at + 1;
            }
        }
        self.crowded = (fits < ready).then(|| self.crowded.unwrap_or(self.frame));
        fits
    }

    fn affordable(&self) -> usize {
        let mut room = BUDGET.saturating_sub(self.retired.load(Ordering::Relaxed));
        let (mut open, mut cost, mut ready) = (false, 0, 0);
        for (at, message) in self.pending.iter().enumerate() {
            open = match message {
                Message::Begin => true,
                Message::Split | Message::Commit => false,
                _ => open,
            };
            cost += message.retires();
            if open {
                continue;
            }
            if cost > room {
                break;
            }
            room -= cost;
            cost = 0;
            ready = at + 1;
        }
        ready
    }

    pub(super) fn install_pending(&mut self) {
        let ready = std::mem::take(&mut self.ready);
        self.install_ready(ready);
    }

    fn install_ready(&mut self, ready: usize) {
        let now = self.frame;
        self.lanes_due |= ready > 0;
        let mut pending = std::mem::take(&mut self.pending);
        for message in pending.drain(..ready) {
            self.parted = match message {
                Message::Split => true,
                Message::Commit => false,
                _ => self.parted,
            };
            self.batches += u64::from(matches!(message, Message::Commit));
            self.replan |= matches!(message, Message::Insert { .. } | Message::Remove { .. } | Message::Move { .. } | Message::Clear | Message::Row { .. } | Message::RenewRow { .. } | Message::InsertRow { .. } | Message::RemoveRow { .. } | Message::MoveRow { .. } | Message::Turn { .. });
            self.apply(message, now);
        }
        self.pending = pending;
        if std::mem::take(&mut self.replan) {
            self.plan();
        }
    }

    fn install(&mut self, mut plan: Box<Plan>) {
        if plan.moves && self.playing {
            self.let_go_cores();
            self.hush_departing();
        }
        for (index, cell) in self.table.tracks.iter().enumerate().take(self.count) {
            let Some(mut next) = plan.tracks.get_mut(index).and_then(Option::take) else {
                continue;
            };
            match hold(&cell.strip) {
                Some(mut strip) => {
                    next.adopt(strip.plan.as_deref_mut(), self.playing);
                    if let Some(old) = strip.plan.replace(next) {
                        self.retire(Displaced::Track(old));
                    }
                }
                None => self.retire(Displaced::Track(next)),
            }
        }
        for (cell, next) in self.table.sends.iter().zip(&plan.returns) {
            if let Some(mut ret) = grab(&cell.strip) {
                ret.plan = *next;
            }
        }
        self.master_rows = plan.master;
        self.output = plan.output;
        self.retire(Displaced::Plan(plan));
        let mut reach = 0;
        self.backs(|back| reach = reach.max(back));
        self.reach = reach;
    }

    fn reset_lines(&self) {
        for cell in self.table.tracks.iter().take(self.count) {
            if let Some(mut strip) = hold(&cell.strip) {
                strip.out.clear();
                strip.pre.clear();
                if let Some(twin) = strip.twin.as_deref_mut() {
                    twin.clear();
                }
                if let Some(plan) = strip.plan.as_deref_mut() {
                    plan.clear();
                }
            }
        }
        for cell in &self.table.sends {
            if let Some(mut ret) = grab(&cell.strip) {
                ret.line.clear();
            }
        }
    }

    fn settle_lines(&self) {
        let signal = |lags: &Lags| lags.iter().map(|lag| lag.signal).max().unwrap_or(0);
        let tracks = self.table.tracks.iter().take(self.count).filter_map(|cell| peek(&cell.strip)?.plan.as_ref().map(|plan| plan.reach()));
        let returns = self.table.sends.iter().filter_map(|cell| grab(&cell.strip).map(|ret| signal(&ret.plan.rows)));
        let reach = tracks.chain(returns).fold(signal(&self.master_rows), usize::max);
        for cell in self.table.tracks.iter().take(self.count) {
            if let Some(mut strip) = hold(&cell.strip) {
                strip.out.settle(reach);
                strip.pre.settle(reach);
                if let Some(twin) = strip.twin.as_deref_mut() {
                    twin.settle(reach);
                }
                if let Some(plan) = strip.plan.as_deref_mut() {
                    plan.settle();
                }
            }
        }
        for cell in &self.table.sends {
            if let Some(mut ret) = grab(&cell.strip) {
                let to_master = ret.plan.to_master;
                ret.line.settle(to_master);
            }
        }
    }

    fn apply(&mut self, message: Message, now: i64) {
        match message {
            Message::Begin | Message::Split | Message::Commit => {}
            Message::Timing(plan) => self.install(plan),
            Message::Insert { at, rack, strip } => self.insert_track(at, rack, strip),
            Message::Remove { at } => self.remove_track(at),
            Message::Move { from, to } => self.move_tracks(from, to),
            Message::Clear => self.clear_all(),
            Message::Row { host, index, row } => self.set_row(host, index, row),
            Message::RenewRow { host, index, insert } => self.renew_row(host, index, insert),
            Message::Mend(fresh) => self.mend(fresh),
            Message::Sweep(fresh) => self.sweep(fresh),
            Message::InsertRow { host, index, insert, joins } => self.insert_row(host, index, insert, joins),
            Message::RemoveRow { host, index, seat } => self.remove_row(host, index, seat),
            Message::MoveRow { host, from, to, insert, seat } => self.move_row(host, from, to, insert, seat),
            Message::Dip { host, id } => self.lift(host, id),
            Message::Turn { host, index, insert, seat } => self.turn(host, index, insert, seat),
            Message::Vision { host, index, vision, twin } => self.land(host, index, vision, twin),
            Message::Forget { host, index } => self.forget(host, index),
            Message::Twins { track, lines, units } => self.twin_track(track, lines, units),
            Message::Strip { track, gain, heard, pours, unmuted, group } => {
                let sample_rate = self.sample_rate;
                if let Some(cell) = self.table.tracks.get(track)
                    && let Some(mut strip) = hold(&cell.strip)
                {
                    if strip.unplayed() {
                        strip.gain.set(gain);
                        strip.heard.snap(heard);
                        strip.pours.snap(pours);
                    } else {
                        strip.gain.glide(gain, mix_glide(sample_rate));
                        strip.heard.turn(heard, sample_rate);
                        strip.pours.turn(pours, sample_rate);
                    }
                    strip.unmuted = unmuted;
                    self.replan |= strip.group != group;
                    strip.reroute(group, sample_rate);
                }
            }
            Message::Sends { track, amounts } => {
                let span = mix_glide(self.sample_rate);
                if let Some(cell) = self.table.tracks.get(track)
                    && let Some(mut strip) = hold(&cell.strip)
                {
                    if strip.unplayed() {
                        strip.sends.snap(amounts);
                    } else {
                        strip.sends.glide(amounts, span);
                    }
                }
            }
            Message::Master { gain } if self.unplayed() => self.master.set(gain),
            Message::Master { gain } => self.master.glide(gain, mix_glide(self.sample_rate)),
            Message::PreviewGain { gain } => self.preview_gain = gain,
            Message::PreviewFrom { to } => {
                if let Some(preview) = &mut self.preview {
                    preview.seek(to);
                }
            }
            Message::Return { send, gain } => {
                let (unplayed, span) = (self.unplayed(), mix_glide(self.sample_rate));
                if let Some(cell) = self.table.sends.get(send)
                    && let Some(mut ret) = grab(&cell.strip)
                {
                    if unplayed {
                        ret.gain.set(gain);
                    } else {
                        ret.gain.glide(gain, span);
                    }
                }
            }
            Message::SendSolo { send } if self.unplayed() => {
                self.direct.snap(send.is_none());
                for (index, gate) in self.returned.iter_mut().enumerate() {
                    gate.snap(send.is_none_or(|solo| solo == index));
                }
            }
            Message::SendSolo { send } => {
                self.direct.turn(send.is_none(), self.sample_rate);
                for (index, gate) in self.returned.iter_mut().enumerate() {
                    gate.turn(send.is_none_or(|solo| solo == index), self.sample_rate);
                }
            }
            Message::CoreSolo { track, solo } => {
                if let Some(cell) = self.table.tracks.get(track)
                    && let Some(mut strip) = hold(&cell.strip)
                {
                    strip.core_solo = solo;
                }
            }
            Message::Plays { track, plays } => self.land_plays(track, plays, now),
            Message::Preview(cue) => {
                if let Some(retired) = self.fading.take() {
                    self.retire(Displaced::Preview(retired.cue));
                }
                self.fading = self.preview.take();
                self.preview = cue.map(|cue| {
                    let wait = if cue.warp.is_some() { self.count_in() } else { 0 };
                    Preview::new(cue, wait)
                });
            }
            Message::Rehearse(rehearsal) => self.begin_rehearsal(rehearsal),
            Message::NoteOn { track, midi, velocity } => {
                self.restart_lanes(track);
                each_struck(&self.table, self.count, track, now, velocity, |runner, stream, velocity| runner.note_on(midi, velocity, Articulation::PLAIN, stream, now));
            }
            Message::NoteOff { track, midi } => {
                each_midi(&self.table, self.count, track, now, |runner, stream| runner.note_off(midi, stream));
            }
            Message::Leaders { leaders, order } => {
                self.leaders = leaders.map(|leader| (usize::from(leader) < TRACKS).then_some(usize::from(leader)));
                self.midi_order = order.map(usize::from);
            }
            Message::Song(song) => {
                let old = std::mem::replace(&mut self.song, song);
                self.retire(Displaced::Song(old));
                self.seek_cursors();
                self.resettle_notes();
            }
            Message::Curves(curves, origins) => {
                for (index, (fresh, cell)) in curves.iter().zip(&self.table.tracks).enumerate() {
                    let was = origins.get(index).and_then(|from| self.curves.get(from)).map_or(&[][..], Vec::as_slice);
                    if !gain_curves(was).eq(gain_curves(fresh)) {
                        edit_ride(cell);
                    }
                    lift_sends(cell, sent(fresh) & !sent(was));
                }
                let old = std::mem::replace(&mut self.curves, curves);
                self.retire(Displaced::Curves(old));
            }
            Message::Lfos(lfos, mut lagged) => {
                for (index, (fresh, cell)) in lfos.iter().zip(&self.table.tracks).enumerate() {
                    let lags = lagged.get(index).map_or(&[][..], Vec::as_slice);
                    if regained_lfo(fresh, lags, &self.lfos) {
                        edit_ride(cell);
                    }
                    lift_sends(cell, sent_lfos(fresh, lags, &self.lfos));
                }
                carry(&mut lagged, &self.lagged);
                let old = std::mem::replace(&mut self.lfos, lfos);
                self.retire(Displaced::Lfos(old));
                let old = std::mem::replace(&mut self.lagged, lagged);
                self.retire(Displaced::Lagged(old));
            }
            Message::ReturnCurves(curves) => {
                let unplayed = self.unplayed();
                for (index, (fresh, ride)) in curves.iter().zip(self.return_rides.iter_mut()).enumerate() {
                    let was = self.return_curves.get(index).map_or(&[][..], Vec::as_slice);
                    ride.edited |= !unplayed && !gain_curves(was).eq(gain_curves(fresh));
                }
                let old = std::mem::replace(&mut self.return_curves, curves);
                self.retire(Displaced::Curves(old));
            }
            Message::ReturnLfos(lfos, mut lagged) => {
                let unplayed = self.unplayed();
                for (index, (fresh, ride)) in lfos.iter().zip(self.return_rides.iter_mut()).enumerate() {
                    ride.edited |= !unplayed && regained_lfo(fresh, lagged.get(index).map_or(&[][..], Vec::as_slice), &self.return_lfos);
                }
                carry(&mut lagged, &self.return_lagged);
                let old = std::mem::replace(&mut self.return_lfos, lfos);
                self.retire(Displaced::Lfos(old));
                let old = std::mem::replace(&mut self.return_lagged, lagged);
                self.retire(Displaced::Lagged(old));
            }
            Message::Tempo { bpm } => {
                self.arm();
                self.hand_over(now);
                let ratio = frames_per_beat(self.sample_rate, bpm) / self.frames_per_beat;
                let cells = self.cells();
                for track in 0..cells {
                    each_runner(&self.table, cells, track, |runner| runner.retime(now, ratio));
                }
                let gained = (1.0 - 1.0 / ratio) / self.frames_per_beat;
                retime_onsets(&self.table, cells, now, gained);
                for key in self.keys.iter_mut().flatten().filter(|key| key.frame < now) {
                    key.drift += (now - key.frame) as f64 * gained;
                }
                self.retime_rehearsal(now, ratio);
                if let Some(preview) = &mut self.preview {
                    preview.retime(ratio, self.output);
                }
                self.bpm = bpm;
                self.frames_per_beat = frames_per_beat(self.sample_rate, bpm);
                let line = if self.origin == now { Transport::through(self.position, now, self.frames_per_beat) } else { Transport { beat: self.position, frame: now, frames_per_beat: self.frames_per_beat } };
                (self.anchor, self.anchor_frame) = (line.beat, line.frame);
                if self.playing {
                    self.begin_segment();
                }
            }
            Message::Key { bits } => self.table.key.store(bits, Ordering::Relaxed),
            Message::Metronome { on } => self.click = on,
            Message::Measure { song } => self.measuring = Some(song),
            Message::Play { from } if self.closed_at.is_some() => {
                self.plays = self.plays.wrapping_add(1);
                self.deferred = Some(from);
            }
            Message::Play { from } => {
                self.plays = self.plays.wrapping_add(1);
                self.span = None;
                self.play(from);
            }
            Message::Export { from, lead, song } => {
                self.plays = self.plays.wrapping_add(1);
                self.span = Some((self.frame, self.frame + song as i64));
                self.play(from);
                self.frame -= lead as i64;
                self.position = self.line().beat_at(self.frame);
            }
            Message::Place { beat } => {
                if !self.playing {
                    self.arm();
                    self.position = beat;
                    self.anchor = beat;
                    self.anchor_frame = now;
                    self.publish();
                }
            }
            Message::Stop => self.stop(),
            Message::Loop { range } => self.range = range.filter(|(start, end)| *end > *start),
            Message::End { beat } => self.end = beat,
        }
    }

    pub(super) fn stop(&mut self) {
        self.deferred = None;
        self.release_active();
        self.release_tracks();
        if self.playing {
            self.tail = Some(Outgoing::on(self.line().transport()));
            self.rest();
            self.playing = false;
            self.begin_segment();
        }
    }

    pub(super) fn end_play(&mut self) {
        self.stop();
        self.closed_at = Some(self.frame + self.output as i64);
        self.meters.ended.store(u32::from(self.plays), Ordering::Relaxed);
        self.meters.ends.fetch_add(1, Ordering::Relaxed);
    }

    fn count_in(&self) -> usize {
        let held = if self.playing { ((self.position - BEAT_EPSILON).ceil() - self.position).max(0.0) * self.frames_per_beat } else { 0.0 };
        held.round() as usize + self.output
    }

    fn play(&mut self, from: f64) {
        self.measured = self.measuring.take().map(|song| (self.frame, self.frame + song as i64));
        let cold = !self.playing;
        let settle = cold && (self.quiet || self.span.is_some());
        if cold {
            if self.span.is_some() {
                self.reset_lines();
            } else {
                self.settle_lines();
            }
            self.mark.forget();
            self.let_go(true);
            self.hush_departing();
        }
        for cell in self.table.tracks.iter().take(self.count) {
            let effects = peek(&cell.strip).and_then(|strip| strip.core_solo).is_none_or(|solo| solo.effects);
            restart_rows(&cell.rows, cold, effects);
        }
        for cell in &self.table.sends {
            restart_rows(&cell.rows, cold, true);
        }
        restart_rows(&self.table.master, cold, true);
        if self.playing {
            self.tail = Some(Outgoing::on(self.line().transport()));
        }
        self.playing = true;
        self.closed_at = None;
        self.meters.ended.store(UNENDED, Ordering::Relaxed);
        self.arm();
        self.seek(from);
        if settle {
            self.settle_mix();
        }
    }

    fn unplayed(&self) -> bool {
        self.table.generation.load(Ordering::Relaxed) == 0
    }

    fn settle_mix(&mut self) {
        for cell in self.table.tracks.iter().take(self.count) {
            if let Some(mut strip) = hold(&cell.strip) {
                strip.settle_mix();
            }
        }
        for cell in &self.table.sends {
            if let Some(mut ret) = grab(&cell.strip) {
                ret.gain.settle();
            }
        }
        self.master.settle();
        self.direct.settle();
        for gate in &mut self.returned {
            gate.settle();
        }
        for ride in &mut self.return_rides {
            ride.settle();
        }
        self.armed = LONG_AGO;
    }

    pub(super) fn arm(&mut self) {
        self.armed = self.frame + (self.reach + 3 * LANE_GRID) as i64;
    }

    fn release_tracks(&self) {
        for (track, cell) in self.table.tracks.iter().enumerate().take(self.count) {
            if !self.window_open(track) {
                release_rows(&cell.rows);
                release_carried(&cell.leaving);
            }
        }
    }

    pub(super) fn insert_track(&mut self, at: usize, mut rack: Vec<Insert>, strip: Strip) {
        if self.count >= TRACKS {
            for insert in rack.drain(..) {
                self.retire(Displaced::Insert(insert));
            }
            self.reclaim_strip(strip);
            self.retire(Displaced::Rack(rack));
            return;
        }
        let at = at.min(self.count);
        match self.returning(&rack, &strip) {
            Some(found) => self.come_back(found, at, rack, strip),
            None => {
                if self.cells() >= TRACKS {
                    self.drop_departing(self.cells() - 1);
                }
                self.relocate(self.cells(), at);
                if let Some(cell) = self.table.tracks.get(at) {
                    self.place_rows(&cell.rows, &mut rack);
                    match hold(&cell.strip) {
                        Some(mut slot) => {
                            let old = std::mem::replace(&mut *slot, strip);
                            self.reclaim_strip(old);
                        }
                        None => self.reclaim_strip(strip),
                    }
                }
                self.retire(Displaced::Rack(rack));
            }
        }
        self.count += 1;
        self.keys[at..].rotate_right(1);
        self.keys[at] = None;
        for active in &mut self.active {
            if active.track >= at {
                active.track += 1;
            }
        }
        self.retrack_rehearsal(|track| Some(track + usize::from(track >= at)));
    }

    fn returning(&self, rack: &[Insert], strip: &Strip) -> Option<usize> {
        if strip.id.is_none() {
            return None;
        }
        let same = |rows: &Rows| Table::len(rows) == rack.len() && rows.iter().zip(rack).all(|(row, insert)| grab(row).is_some_and(|row| row.as_ref().is_some_and(|held| held.same_as(insert))));
        (self.count..self.cells()).find(|&index| self.table.tracks.get(index).is_some_and(|cell| peek(&cell.strip).is_some_and(|held| held.id.same(strip.id)) && same(&cell.rows)))
    }

    fn come_back(&mut self, found: usize, at: usize, mut rack: Vec<Insert>, strip: Strip) {
        self.relocate(found, at);
        self.departing -= 1;
        if let Some(cell) = self.table.tracks.get(at)
            && let Some(mut held) = hold(&cell.strip)
        {
            held.rejoin(&strip, self.sample_rate);
        }
        self.land_plays(at, Vec::new(), self.frame);
        for insert in rack.drain(..) {
            self.retire(Displaced::Insert(insert));
        }
        self.retire(Displaced::Rack(rack));
        self.reclaim_strip(strip);
    }

    fn relocate(&self, from: usize, to: usize) {
        if from == to {
            return;
        }
        shift(from, to, |index| self.swap_tracks(index, index + 1));
        self.regroup(|group| Some(moved_index(group, from, to)));
    }

    fn regroup(&self, map: impl Fn(usize) -> Option<usize>) {
        for cell in &self.table.tracks {
            if let Some(mut strip) = hold(&cell.strip) {
                strip.regroup(&map);
            }
        }
    }

    fn see_off(&self, cell: &TrackCell) {
        release_rows(&cell.rows);
        release_carried(&cell.leaving);
        if let Some(mut strip) = hold(&cell.strip) {
            strip.fall(self.sample_rate);
        }
    }

    fn drop_departing(&mut self, index: usize) {
        let last = self.cells() - 1;
        self.relocate(index, last);
        if let Some(cell) = self.table.tracks.get(last) {
            self.clear_cell(cell);
        }
        self.regroup(|group| (group != last).then_some(group));
        self.departing -= 1;
    }

    fn hush_departing(&self) {
        for cell in self.table.tracks.iter().take(self.cells()).skip(self.count) {
            if let Some(mut strip) = hold(&cell.strip) {
                strip.hush();
            }
        }
    }

    fn let_tracks_go(&mut self) {
        let mut dropped = false;
        for index in (self.count..self.cells()).rev() {
            let quiet = self.table.tracks.get(index).and_then(|cell| peek(&cell.strip)).is_some_and(|strip| !strip.heard.sounds() && !strip.pours.sounds());
            if quiet && self.retired.load(Ordering::Relaxed) + CELL_PARTS <= BUDGET {
                self.drop_departing(index);
                dropped = true;
            }
        }
        if dropped {
            self.plan();
        }
    }

    fn place_rows(&self, rows: &Rows, inserts: &mut Vec<Insert>) {
        for (row, insert) in rows.iter().zip(inserts.drain(..)) {
            self.put(row, Some(insert));
        }
    }

    fn take_rows(&self, rows: &Rows) {
        for row in rows {
            self.put(row, None);
        }
    }

    fn put(&self, slot: &Mutex<Option<Insert>>, insert: Option<Insert>) {
        let old = match grab(slot) {
            Some(mut held) => std::mem::replace(&mut *held, insert),
            None => insert,
        };
        if let Some(old) = old {
            self.retire(Displaced::Insert(old));
        }
    }

    fn reclaim_strip(&self, strip: Strip) {
        let Strip { l, r, pre_l, pre_r, signal_l, signal_r, plays, gone, waiting, out, pre, plan, twin, .. } = strip;
        for buffer in [l, r, pre_l, pre_r, signal_l, signal_r] {
            if buffer.capacity() > 0 {
                self.retire(Displaced::Buffer(buffer));
            }
        }
        for plays in [plays, gone].into_iter().chain(waiting) {
            if plays.capacity() > 0 {
                self.retire(Displaced::Plays(plays));
            }
        }
        for line in [out, pre] {
            if line.len() > 0 {
                self.retire(Displaced::Line(line));
            }
        }
        if let Some(plan) = plan {
            self.retire(Displaced::Track(plan));
        }
        if let Some(twin) = twin {
            self.retire(Displaced::TwinLines(twin));
        }
    }

    fn twin_track(&self, track: usize, lines: Option<Box<TwinLines>>, mut units: Vec<Option<Box<Twin>>>) {
        let cell = self.table.tracks.get(track).filter(|_| track < self.count);
        for (at, unit) in units.iter_mut().enumerate() {
            let spare = match cell.and_then(|cell| cell.rows.get(at)).and_then(grab).as_deref_mut() {
                Some(Some(Insert::Effect { twin, .. })) => std::mem::replace(twin, unit.take()),
                _ => unit.take(),
            };
            if let Some(spare) = spare {
                self.retire(Displaced::TwinUnit(spare));
            }
        }
        self.retire(Displaced::TwinUnits(units));
        let spare = match cell.and_then(|cell| hold(&cell.strip)) {
            Some(mut strip) => {
                if let Some(plan) = strip.plan.as_deref_mut() {
                    plan.clear_twin();
                }
                std::mem::replace(&mut strip.twin, lines)
            }
            None => lines,
        };
        if let Some(spare) = spare {
            self.retire(Displaced::TwinLines(spare));
        }
    }

    fn take_leavers(&self, leaving: &Mutex<Leavers>) {
        if let Some(mut leavers) = grab(leaving) {
            for leaver in leavers.chain.iter_mut().filter_map(Option::take) {
                if let Going::Unit(insert) = leaver.going {
                    self.retire(Displaced::Insert(insert));
                }
            }
            for carried in leavers.cores.iter_mut().filter_map(Option::take) {
                self.retire(Displaced::Insert(carried.insert));
            }
        }
    }

    fn clear_cell(&self, cell: &TrackCell) {
        self.take_rows(&cell.rows);
        self.take_leavers(&cell.leaving);
        if let Some(mut strip) = hold(&cell.strip) {
            let old = std::mem::replace(&mut *strip, Strip::empty());
            self.reclaim_strip(old);
        }
    }

    pub(super) fn swap_tracks(&self, a: usize, b: usize) {
        let (Some(cell_a), Some(cell_b)) = (self.table.tracks.get(a), self.table.tracks.get(b)) else {
            return;
        };
        swap_rows(&cell_a.rows, &cell_b.rows);
        if let Some(mut leavers_a) = grab(&cell_a.leaving)
            && let Some(mut leavers_b) = grab(&cell_b.leaving)
        {
            std::mem::swap(&mut *leavers_a, &mut *leavers_b);
        }
        if let Some(mut strip_a) = hold(&cell_a.strip)
            && let Some(mut strip_b) = hold(&cell_b.strip)
        {
            std::mem::swap(&mut *strip_a, &mut *strip_b);
        }
    }

    pub(super) fn remove_track(&mut self, at: usize) {
        if at >= self.count {
            return;
        }
        let Some(cell) = self.table.tracks.get(at) else {
            return;
        };
        let leaves = peek(&cell.strip).is_some_and(|strip| strip.sounds());
        let to = if leaves { self.count - 1 } else { self.cells() - 1 };
        if leaves {
            self.see_off(cell);
        } else {
            self.clear_cell(cell);
        }
        self.relocate(at, to);
        if !leaves {
            self.regroup(|group| (group != to).then_some(group));
        }
        self.count -= 1;
        self.departing += usize::from(leaves);
        self.keys[at..].rotate_left(1);
        self.keys[TRACKS - 1] = None;
        self.active.retain(|active| active.track != at);
        for active in &mut self.active {
            if active.track > at {
                active.track -= 1;
            }
        }
        self.retrack_rehearsal(|track| if track == at { None } else { Some(track - usize::from(track > at)) });
    }

    pub(super) fn move_tracks(&mut self, from: usize, to: usize) {
        if from >= self.count || to >= self.count {
            return;
        }
        self.relocate(from, to);
        if from < to {
            self.keys[from..=to].rotate_left(1);
        } else {
            self.keys[to..=from].rotate_right(1);
        }
        for active in &mut self.active {
            active.track = moved_index(active.track, from, to);
        }
        self.retrack_rehearsal(|track| Some(moved_index(track, from, to)));
    }

    pub(super) fn clear_all(&mut self) {
        for cell in self.table.tracks.iter().take(self.cells()) {
            self.clear_cell(cell);
        }
        self.count = 0;
        self.departing = 0;
        for cell in &self.table.sends {
            self.take_rows(&cell.rows);
            self.take_leavers(&cell.leaving);
        }
        self.take_rows(&self.table.master);
        self.take_leavers(&self.table.master_leaving);
        self.active.clear();
        self.keys = [None; TRACKS];
        self.end_rehearsal();
    }

    fn row(&self, host: Host, index: usize) -> Option<MutexGuard<'_, Option<Insert>>> {
        self.table.rows(host).and_then(|rows| rows.get(index)).and_then(grab)
    }

    pub(super) fn set_row(&self, host: Host, index: usize, row: Row) {
        let stale = self.row(host, index).and_then(|mut slot| slot.as_mut().map(|insert| insert.set(row, self.sample_rate)));
        for vision in stale.into_iter().flatten().flatten() {
            self.retire(Displaced::Vision(vision));
        }
    }

    fn renew_row(&self, host: Host, index: usize, mut insert: Insert) {
        let stale = self.row(host, index).and_then(|mut slot| slot.as_mut().map(|held| held.renew(&mut insert, self.sample_rate)));
        for vision in stale.into_iter().flatten().flatten() {
            self.retire(Displaced::Vision(vision));
        }
        self.retire(Displaced::Insert(insert));
    }

    fn mend(&mut self, fresh: Vec<(Host, usize, Insert)>) {
        self.renew(fresh);
        self.blown = None;
    }

    fn sweep(&mut self, fresh: Vec<(Host, usize, Insert)>) {
        self.renew(fresh);
        if self.closed_at.take().is_some() {
            self.metronome.hush();
            self.closing.open();
        }
        if let Some(from) = self.deferred.take() {
            self.span = None;
            self.play(from);
        }
    }

    fn renew(&mut self, mut fresh: Vec<(Host, usize, Insert)>) {
        self.let_go(true);
        self.hush_departing();
        for (host, index, insert) in &mut fresh {
            if let Some(Some(held)) = self.row(*host, *index).as_deref_mut() {
                held.mend(insert, self.sample_rate);
            }
        }
        self.retire(Displaced::Mended(fresh));
        self.reset_lines();
        let tracks = self.table.tracks.iter().take(self.count).map(|cell| &cell.rows);
        let sends = self.table.sends.iter().map(|cell| &cell.rows);
        for rows in tracks.chain(sends).chain(std::iter::once(&self.table.master)) {
            silence_rows(rows);
        }
    }

    fn land(&self, host: Host, index: usize, mut vision: Box<Vision>, twin: bool) {
        let spare = match self.row(host, index).as_deref_mut() {
            Some(Some(Insert::Effect { slot, twin: Some(double), .. })) if twin && slot.reverse_band().is_some() => double.vision.replace(vision),
            Some(Some(Insert::Effect { slot, vision: mine, .. })) if !twin && slot.reverse_band().is_some() => {
                if let Some(old) = mine.as_deref() {
                    vision.resume(old);
                }
                mine.replace(vision)
            }
            _ => Some(vision),
        };
        if let Some(vision) = spare {
            self.retire(Displaced::Vision(vision));
        }
    }

    fn forget(&self, host: Host, index: usize) {
        let hushed = host.track().and_then(|track| self.table.tracks.get(track)).and_then(|cell| peek(&cell.strip).and_then(|strip| strip.core_solo)).is_some_and(|solo| !solo.effects);
        let quieting = hushed || self.table.rows(host).is_some_and(|rows| band_off(rows, index));
        let stale = match self.row(host, index).as_deref_mut() {
            Some(Some(Insert::Effect { slot, vision, engage, twin, .. })) => {
                let fades = |engage: &Engage| (slot.bypass || quieting) && engage.sounding();
                [vision.take_if(|_| !fades(engage)), twin.as_deref_mut().and_then(|twin| twin.vision.take_if(|_| !fades(&twin.engage)))]
            }
            _ => [None, None],
        };
        for vision in stale.into_iter().flatten() {
            self.retire(Displaced::Vision(vision));
        }
    }

    pub(crate) fn capture(&self, host: Host, index: usize, frames: usize) {
        if let Some(Some(Insert::Effect { capture, .. })) = self.row(host, index).as_deref_mut() {
            *capture = Some(Capture::new(frames));
        }
    }

    pub(crate) fn take_capture(&self, host: Host, index: usize) -> Option<Capture> {
        match self.row(host, index).as_deref_mut() {
            Some(Some(Insert::Effect { capture, .. })) => capture.take(),
            _ => None,
        }
    }

    pub(super) fn insert_row(&self, host: Host, index: usize, mut insert: Insert, joins: bool) {
        insert.enter();
        insert.wake(self.sample_rate);
        let Some(rows) = self.table.rows(host) else {
            self.retire(Displaced::Insert(insert));
            return;
        };
        if matches!(insert, Insert::Bus { .. }) && (self.splice == Splice::Held || self.splice.reached()) {
            self.part_buses(host, rows);
        }
        let len = Table::len(rows);
        if len >= RACK_ROWS {
            self.retire(Displaced::Insert(insert));
            return;
        }
        let index = index.min(len);
        let notes = takes_notes(&insert);
        let joined = joins && index > 0 && join(&rows[index - 1], &mut insert);
        shift(len, index, |at| swap_slots(&rows[at], &rows[at + 1]));
        self.put(&rows[index], Some(insert));
        self.reshape(host, |plan| plan.inserted(index));
        self.shift_leavers(host, |leavers| leavers_inserted(leavers, index));
        self.revive(host, index, |_| true);
        let returned = self.return_core(host, rows, index);
        if notes && !joined && !returned {
            self.release(host, rows);
        }
    }

    fn part_buses(&self, host: Host, rows: &Rows) {
        let Some(mut leavers) = self.table.leaving(host).and_then(grab) else {
            return;
        };
        for held in &mut leavers.chain {
            if let Some(leaver) = held.take_if(|leaver| leaver.delays()) {
                self.settle_leaver(rows, leaver);
            }
        }
        leavers_compact(&mut leavers);
    }

    fn reshape(&self, host: Host, change: impl FnOnce(&mut TrackPlan)) {
        if let Some(track) = host.track()
            && let Some(cell) = self.table.tracks.get(track)
            && let Some(mut strip) = hold(&cell.strip)
            && let Some(plan) = strip.plan.as_deref_mut()
        {
            change(plan);
        }
    }

    pub(super) fn remove_row(&self, host: Host, index: usize, seat: Seat) {
        let Some(rows) = self.table.rows(host) else {
            return;
        };
        let len = Table::len(rows);
        if index >= len {
            return;
        }
        let notes = grab(&rows[index]).is_some_and(|row| row.as_ref().is_some_and(|insert| matches!(insert, Insert::Midi { .. }) && !left(insert)));
        let free = match seat {
            Seat::Rack => !banded(rows, index),
            Seat::Band(_) => true,
            Seat::Held | Seat::Out => false,
        };
        let leaves = self.leaves(host, rows, index, free);
        let goes = self.goes(host, rows, index, 1);
        let splits = self.splits(host, rows, index, len);
        let lag = if leaves { self.lag_at(host, index) } else { RowLag::default() };
        let rank = self.rank(host, index);
        let landed = self.carrying(host, index);
        let mut gone = grab(&rows[index]).and_then(|mut row| row.take());
        if let Some(insert) = gone.as_mut().filter(|_| goes || splits) {
            self.carry_lines(host, index, insert);
        }
        shift(index, len - 1, |at| swap_slots(&rows[at], &rows[at + 1]));
        self.reshape(host, |plan| plan.removed(index));
        self.shift_leavers(host, |leavers| leavers_removed(leavers, index));
        match gone {
            Some(insert) if leaves => self.depart(host, rank, Leaver::unit(index, lag, insert, None).within(seat.band())),
            Some(insert) if splits => self.depart(host, rank, Leaver::unit(index + 1, RowLag::default(), insert, None)),
            Some(insert) if goes => self.carry_off(host, rank, index, insert),
            Some(insert) => self.retire(Displaced::Insert(insert)),
            None => {}
        }
        if let Some(carried) = landed {
            self.shift_leavers(host, |leavers| leavers.fall(carried));
        }
        if notes {
            self.release(host, rows);
        }
    }

    pub(super) fn move_row(&self, host: Host, from: usize, to: usize, fresh: Option<Insert>, seat: Seat) {
        let Some(rows) = self.table.rows(host).filter(|rows| from.max(to) < Table::len(rows)) else {
            if let Some(fresh) = fresh {
                self.retire(Displaced::Insert(fresh));
            }
            return;
        };
        let midi = grab(&rows[from]).is_some_and(|row| matches!(row.as_ref(), Some(Insert::Midi { .. })));
        let core = grab(&rows[from]).is_some_and(|row| matches!(row.as_ref(), Some(Insert::Core { held: false, .. })));
        let leaves = fresh.is_some() && self.leaves(host, rows, from, seat.fades());
        let goes = fresh.is_some() && self.goes(host, rows, from, 2);
        let lag = if leaves { self.lag_at(host, from) } else { RowLag::default() };
        let rank = self.rank(host, from);
        let landed = self.carrying(host, from);
        let fed = feeder(rows, from);
        shift(from, to, |at| swap_slots(&rows[at], &rows[at + 1]));
        self.reshape(host, |plan| plan.moved(from, to));
        self.shift_leavers(host, |leavers| {
            if let Some(carried) = landed {
                leavers.fall(carried);
            }
            leavers_moved(leavers, from, to);
        });
        let refed = feeder(rows, to) != fed.map(|fed| moved_index(fed, from, to));
        match fresh {
            Some(fresh) if goes && !banded(rows, to) => self.carry_across(host, rows, rank, (from, to), fresh, refed),
            Some(mut fresh) => {
                match self.part(rows, to, &mut fresh, leaves) {
                    Some(holding) => self.depart(host, rank, Leaver::unit(from + usize::from(to < from), lag, fresh, holding.then_some(to)).within(seat.band())),
                    None => self.retire(Displaced::Insert(fresh)),
                }
                if core && refed {
                    release_core(&rows[to]);
                }
            }
            None if core && refed => release_core(&rows[to]),
            None => {}
        }
        if let Some(carried) = landed {
            self.reland(host, rows, carried, to, refed);
        }
        if seat.out() {
            self.reenter(rows, to);
        }
        self.revive(host, to, |leaver| Banded::matches(leaver.band, seat.band()));
        if midi {
            self.release(host, rows);
        }
    }

    fn reenter(&self, rows: &Rows, index: usize) {
        if let Some(mut row) = rows.get(index).and_then(grab)
            && let Some(insert) = row.as_mut()
        {
            insert.enter();
            insert.wake(self.sample_rate);
        }
    }

    fn turn(&self, host: Host, index: usize, fresh: Option<Insert>, seat: Seat) {
        let Some(rows) = self.table.rows(host).filter(|rows| index < Table::len(rows)) else {
            if let Some(fresh) = fresh {
                self.retire(Displaced::Insert(fresh));
            }
            return;
        };
        if seat.out() {
            self.reenter(rows, index);
        }
        let Some(mut fresh) = fresh else {
            return;
        };
        let leaves = matches!(seat, Seat::Rack) && self.leaves(host, rows, index, true);
        let (lag, rank) = (self.lag_at(host, index), self.rank(host, index));
        match self.part(rows, index, &mut fresh, leaves) {
            Some(holding) => self.depart(host, rank, Leaver::unit(index, lag, fresh, holding.then_some(index))),
            None => self.retire(Displaced::Insert(fresh)),
        }
    }

    fn release(&self, host: Host, rows: &Rows) {
        release_rows(rows);
        if let Some(leaving) = self.table.leaving(host) {
            release_carried(leaving);
        }
    }

    fn leaves(&self, host: Host, rows: &Rows, index: usize, free: bool) -> bool {
        let room = self.table.leaving(host).and_then(grab).is_some_and(|leavers| leavers.room() > 0);
        room && free && grab(&rows[index]).is_some_and(|row| row.as_ref().is_some_and(|insert| insert.leaves(self.sample_rate)))
    }

    fn splits(&self, host: Host, rows: &Rows, index: usize, len: usize) -> bool {
        let room = self.table.leaving(host).and_then(grab).is_some_and(|leavers| leavers.room() > 0);
        let bus = |row: &Mutex<Option<Insert>>| grab(row).is_some_and(|row| matches!(row.as_ref(), Some(Insert::Bus { .. })));
        room && host.track().is_some() && index + 1 == len && bus(&rows[index]) && !rows[..index].iter().any(bus)
    }

    fn goes(&self, host: Host, rows: &Rows, index: usize, places: usize) -> bool {
        let Some(cell) = host.track().and_then(|track| self.table.tracks.get(track)) else {
            return false;
        };
        let lanes = places == 1;
        let room = grab(&cell.leaving).is_some_and(|leavers| leavers.room() >= places && leavers.free_core().is_some());
        let (plain, lane) = peek(&cell.strip).map_or((false, false), |strip| match strip.plan.as_deref() {
            Some(plan) if lanes => (plan.carriable(index), !plan.lane_quiet(index)),
            Some(plan) => (plan.plain(index), false),
            None => (true, false),
        });
        let sounding = grab(&rows[index]).is_some_and(|row| matches!(row.as_ref(), Some(Insert::Core { core, l, r, held: false, .. }) if lane || core.active() || l.iter().chain(r.iter()).any(|sample| sample.abs() > QUIET)));
        room && plain && sounding && !banded(rows, index)
    }

    fn carry_lines(&self, host: Host, index: usize, insert: &mut Insert) {
        self.reshape(host, |plan| match insert {
            Insert::Core { lane, .. } => *lane = plan.take_lane(index),
            Insert::Bus { sums, .. } => *sums = plan.take_sums(index),
            Insert::Midi { .. } | Insert::Effect { .. } => {}
        });
    }

    fn carrying(&self, host: Host, row: usize) -> Option<usize> {
        self.table.leaving(host).and_then(grab).and_then(|leavers| leavers.carrying(row))
    }

    fn carry_off(&self, host: Host, rank: usize, index: usize, insert: Insert) {
        let Some(mut leavers) = self.table.leaving(host).and_then(grab) else {
            self.retire(Displaced::Insert(insert));
            return;
        };
        let Some(carried) = leavers.free_core() else {
            drop(leavers);
            self.retire(Displaced::Insert(insert));
            return;
        };
        match leavers_join(&mut leavers, rank, Leaver::sound(index, carried, Swell::falling(self.sample_rate))) {
            None => leavers.cores[carried] = Some(Carried::new(insert, None, index)),
            Some(_) => {
                drop(leavers);
                self.retire(Displaced::Insert(insert));
                return;
            }
        }
        self.leaving.set(true);
    }

    fn carry_across(&self, host: Host, rows: &Rows, rank: usize, (from, to): (usize, usize), mut fresh: Insert, refed: bool) {
        let left = from + usize::from(to < from);
        let taken = rows.get(to).and_then(grab).and_then(|mut row| {
            let moved = row.as_mut().filter(|moved| matches!(moved, Insert::Core { .. }))?;
            if let Insert::Core { held, .. } = &mut fresh {
                *held = true;
            }
            std::mem::swap(moved, &mut fresh);
            Some(fresh)
        });
        let Some(mut unit) = taken else {
            if refed {
                release_core(&rows[to]);
            }
            return;
        };
        if refed && let Insert::Core { core, .. } = &mut unit {
            core.release_all();
        }
        let Some(mut leavers) = self.table.leaving(host).and_then(grab) else {
            self.arrive(rows, to, unit);
            return;
        };
        let Some(carried) = leavers.free_core() else {
            drop(leavers);
            self.arrive(rows, to, unit);
            return;
        };
        if leavers_join(&mut leavers, rank, Leaver::sound(left, carried, Swell::falling(self.sample_rate))).is_some() {
            drop(leavers);
            self.arrive(rows, to, unit);
            return;
        }
        leavers.cores[carried] = Some(Carried::new(unit, Some(to), to));
        if !leavers.land(carried, to, self.sample_rate) {
            self.settle_core(rows, &mut leavers, carried, true);
        }
        self.leaving.set(true);
    }

    fn reland(&self, host: Host, rows: &Rows, carried: usize, to: usize, refed: bool) {
        let Some(mut leavers) = self.table.leaving(host).and_then(grab) else {
            return;
        };
        if refed && let Some(Carried { insert: Insert::Core { core, .. }, .. }) = leavers.cores[carried].as_mut() {
            core.release_all();
        }
        if !leavers.land(carried, to, self.sample_rate) {
            self.settle_core(rows, &mut leavers, carried, true);
        }
    }

    fn return_core(&self, host: Host, rows: &Rows, index: usize) -> bool {
        let (Some(leaving), Some(mut row)) = (self.table.leaving(host), rows.get(index).and_then(grab)) else {
            return false;
        };
        let Some(Insert::Core { layer, held, .. }) = row.as_mut().filter(|landed| matches!(landed, Insert::Core { held: false, .. })) else {
            return false;
        };
        let Some(mut leavers) = grab(leaving) else {
            return false;
        };
        let same = |carried: &Carried| carried.landing.is_none() && matches!(&carried.insert, Insert::Core { layer: theirs, lane, .. } if lane.offset == 0 && !layer.id.is_none() && layer.id.same(theirs.id) && layer.seed == theirs.seed);
        let found = leavers.chain.iter().flatten().filter(|leaver| leaver.before == index).find_map(|leaver| match &leaver.going {
            Going::Sound { core, .. } if leavers.cores[*core].as_ref().is_some_and(same) => Some(*core),
            _ => None,
        });
        let Some(carried) = found else {
            return false;
        };
        if !leavers.land(carried, index, self.sample_rate) {
            return false;
        }
        *held = true;
        self.leaving.set(true);
        true
    }

    fn arrive(&self, rows: &Rows, row: usize, mut unit: Insert) {
        if let Some(mut slot) = rows.get(row).and_then(grab)
            && let Some(Insert::Core { layer, core, stream, l, r, pass, level, heard, held: held @ true, .. }) = slot.as_mut()
            && let Insert::Core { layer: was, core: running, stream: fed, l: out_l, r: out_r, pass: rendered, level: glide, heard: fade, .. } = &mut unit
        {
            std::mem::swap(core, running);
            std::mem::swap(stream, fed);
            std::mem::swap(l, out_l);
            std::mem::swap(r, out_r);
            std::mem::swap(level, glide);
            std::mem::swap(heard, fade);
            *pass = *rendered;
            *held = false;
            if layer.patch != was.patch {
                core.set_params(layer.patch);
            }
        }
        self.retire(Displaced::Insert(unit));
    }

    fn settle_core(&self, rows: &Rows, leavers: &mut Leavers, carried: usize, all: bool) -> bool {
        if leavers.cores[carried].is_none() {
            return false;
        }
        if !all && !leavers.arrived(carried) && !leavers.faded(carried) {
            for held in &mut leavers.chain {
                held.take_if(|leaver| leaver.sounds(carried).is_some_and(Swell::gone));
            }
            leavers_compact(leavers);
            return true;
        }
        for held in &mut leavers.chain {
            held.take_if(|leaver| leaver.sounds(carried).is_some());
        }
        leavers_compact(leavers);
        let Some(Carried { mut insert, landing, heard: latest, .. }) = leavers.cores[carried].take() else {
            return false;
        };
        if let Insert::Core { heard, .. } = &mut insert {
            *heard = latest;
        }
        match landing {
            Some(row) => self.arrive(rows, row, insert),
            None => self.retire(Displaced::Insert(insert)),
        }
        false
    }

    fn lag_at(&self, host: Host, index: usize) -> RowLag {
        let lag = match host {
            Host::Track(track) => self.table.tracks.get(track).and_then(|cell| peek(&cell.strip)).and_then(|strip| strip.plan.as_deref().and_then(|plan| plan.lag_at(index))),
            Host::Send(send) => self.table.sends.get(send).and_then(|cell| grab(&cell.strip)).and_then(|ret| ret.plan.rows.get(index).copied()),
            Host::Master => self.master_rows.get(index).copied(),
        };
        RowLag { latency: 0, ..lag.unwrap_or_default() }
    }

    fn part(&self, rows: &Rows, at: usize, fresh: &mut Insert, leaves: bool) -> Option<bool> {
        if !leaves {
            return None;
        }
        let mut row = rows.get(at).and_then(grab)?;
        let moved = row.as_mut().filter(|moved| moved.same_kind(fresh))?;
        let holding = moved.holding();
        fresh.enter();
        fresh.wake(self.sample_rate);
        fresh.hold(holding);
        std::mem::swap(moved, fresh);
        Some(holding)
    }

    fn shift_leavers(&self, host: Host, change: impl FnOnce(&mut Leavers)) {
        if let Some(mut leavers) = self.table.leaving(host).and_then(grab) {
            change(&mut leavers);
        }
    }

    fn rank(&self, host: Host, at: usize) -> usize {
        self.table.leaving(host).and_then(grab).map_or(0, |leavers| leavers_rank(&leavers, at))
    }

    fn depart(&self, host: Host, rank: usize, leaver: Leaver) {
        let spare = match self.table.leaving(host).and_then(grab) {
            Some(mut leavers) => leavers_join(&mut leavers, rank, leaver),
            None => Some(leaver),
        };
        self.leaving.set(true);
        if let Some(leaver) = spare
            && let Some(rows) = self.table.rows(host)
        {
            self.settle_leaver(rows, leaver);
        }
    }

    fn settle_leaver(&self, rows: &Rows, leaver: Leaver) {
        let Going::Unit(mut insert) = leaver.going else {
            return;
        };
        if let Some(mut row) = leaver.landing.and_then(|landing| rows.get(landing)).and_then(grab)
            && let Some(landed) = row.as_mut()
        {
            landed.take_units(&mut insert);
        }
        self.retire(Displaced::Insert(insert));
    }

    fn revive(&self, host: Host, index: usize, fits: impl Fn(&Leaver) -> bool) {
        let (Some(rows), Some(leaving)) = (self.table.rows(host), self.table.leaving(host)) else {
            return;
        };
        let (Some(mut leavers), Some(mut row)) = (grab(leaving), rows.get(index).and_then(grab)) else {
            return;
        };
        let Some(landed) = row.as_mut() else {
            return;
        };
        let chain = &mut leavers.chain;
        let Some(found) = chain.iter().position(|held| held.as_ref().is_some_and(|leaver| leaver.before == index && fits(leaver) && !leaver.gone() && matches!(&leaver.going, Going::Unit(insert) if insert.same_row(landed)))) else {
            return;
        };
        let Some(Leaver { going: Going::Unit(mut insert), landing, .. }) = chain[found].take() else {
            return;
        };
        for after in chain[found..].iter_mut().flatten().filter(|after| after.before == index) {
            after.before += 1;
        }
        leavers_compact(&mut leavers);
        drop(leavers);
        let stale = insert.adopt(landed, self.sample_rate);
        std::mem::swap(landed, &mut insert);
        drop(row);
        for vision in stale.into_iter().flatten() {
            self.retire(Displaced::Vision(vision));
        }
        self.settle_leaver(rows, Leaver::unit(index, RowLag::default(), insert, landing.filter(|&landing| landing != index)));
    }

    fn let_go(&self, all: bool) {
        let (mut left, generation) = (false, self.table.generation.load(Ordering::Relaxed));
        let hosts = (0..TRACKS).map(Host::Track).chain((0..SEND_COUNT).map(Host::Send)).chain(std::iter::once(Host::Master));
        for host in hosts {
            let (Some(rows), Some(leaving)) = (self.table.rows(host), self.table.leaving(host)) else {
                continue;
            };
            let Some(mut leavers) = grab(leaving) else {
                left = true;
                continue;
            };
            for at in 0..leavers.chain.len() {
                let waits = leavers.chain[at].as_ref().is_some_and(Leaver::splits) && !leavers.chain[at + 1..].iter().map_while(Option::as_ref).all(Leaver::gone);
                let held = &mut leavers.chain[at];
                let stray = |leaver: &Leaver| leaver.band.is_some() && leaver.seen != generation;
                match held.take_if(|leaver| matches!(leaver.going, Going::Unit(_)) && (all || stray(leaver) || (leaver.gone() && !waits))) {
                    Some(leaver) => self.settle_leaver(rows, leaver),
                    None => left |= held.as_ref().is_some_and(|leaver| matches!(leaver.going, Going::Unit(_))),
                }
            }
            for carried in 0..leavers.cores.len() {
                left |= self.settle_core(rows, &mut leavers, carried, all);
            }
            leavers_compact(&mut leavers);
        }
        self.leaving.set(left);
    }

    fn let_go_cores(&self) {
        for cell in &self.table.tracks {
            if let Some(mut leavers) = grab(&cell.leaving) {
                for carried in 0..leavers.cores.len() {
                    self.settle_core(&cell.rows, &mut leavers, carried, true);
                }
                leavers_compact(&mut leavers);
            }
        }
    }
}

fn takes_notes(insert: &Insert) -> bool {
    matches!(insert, Insert::Midi { .. } | Insert::Core { .. })
}

fn join(above: &Mutex<Option<Insert>>, insert: &mut Insert) -> bool {
    match (grab(above).as_deref_mut(), insert) {
        (Some(Some(Insert::Core { .. })), Insert::Core { .. }) => true,
        (Some(Some(Insert::Midi { stream: fed, .. })), Insert::Midi { runner, stream, .. }) => {
            runner.join(fed.sounding());
            stream.join(fed);
            true
        }
        _ => false,
    }
}

fn left(insert: &Insert) -> bool {
    match insert {
        Insert::Core { layer, .. } => layer.leaving(),
        Insert::Midi { row, runner, stream } => row.leaving() && runner.idle(stream.sounding()),
        Insert::Effect { .. } | Insert::Bus { .. } => false,
    }
}

fn release_rows(rows: &Rows) {
    for row in rows {
        let Some(mut row) = grab(row) else {
            continue;
        };
        match row.as_mut() {
            Some(Insert::Midi { runner, stream, .. }) => runner.release(stream.as_mut()),
            Some(Insert::Core { core, .. }) => core.release_all(),
            Some(Insert::Effect { .. } | Insert::Bus { .. }) => {}
            None => break,
        }
    }
}

fn release_core(row: &Mutex<Option<Insert>>) {
    if let Some(mut row) = grab(row)
        && let Some(Insert::Core { core, .. }) = row.as_mut()
    {
        core.release_all();
    }
}

fn release_carried(leaving: &Mutex<Leavers>) {
    if let Some(mut leavers) = grab(leaving) {
        for carried in leavers.cores.iter_mut().flatten() {
            if let Insert::Core { core, .. } = &mut carried.insert {
                core.release_all();
            }
        }
    }
}

fn silence_rows(rows: &Rows) {
    for row in rows {
        let Some(mut row) = grab(row) else {
            continue;
        };
        match row.as_mut() {
            Some(Insert::Core { core, l, r, .. }) => {
                core.silence();
                l.fill(0.0);
                r.fill(0.0);
            }
            Some(Insert::Midi { .. } | Insert::Effect { .. } | Insert::Bus { .. }) => {}
            None => break,
        }
    }
}

fn swap_slots(a: &Mutex<Option<Insert>>, b: &Mutex<Option<Insert>>) {
    if let Some(mut a) = grab(a)
        && let Some(mut b) = grab(b)
    {
        std::mem::swap(&mut *a, &mut *b);
    }
}

fn swap_rows(a: &Rows, b: &Rows) {
    for (row_a, row_b) in a.iter().zip(b) {
        swap_slots(row_a, row_b);
    }
}

fn shift(from: usize, to: usize, mut swap: impl FnMut(usize)) {
    if from < to {
        for at in from..to {
            swap(at);
        }
    } else {
        for at in (to..from).rev() {
            swap(at);
        }
    }
}

fn carry(fresh: &mut Lagged, held: &Lagged) {
    for lag in fresh.iter_mut().flatten() {
        lag.held = lag.from.and_then(|(index, lane)| held.get(index).and_then(|lanes| lanes.get(lane))).and_then(|was| was.held);
    }
}

fn gain_curves(curves: &[Curve]) -> impl Iterator<Item = &Curve> {
    curves.iter().filter(|curve| curve.aim == Aim::Gain)
}

fn regained_lfo(fresh: &[LaneLfo], lagged: &[Lag], held: &Lfos) -> bool {
    fresh.iter().zip(lagged).any(|(lfo, lag)| lfo.aim == Aim::Gain && lag.from.and_then(|(index, lane)| held.get(index)?.get(lane)) != Some(lfo))
}

fn sent(curves: &[Curve]) -> u64 {
    curves.iter().filter(|curve| curve.lfo.is_none()).fold(0, |mask, curve| match curve.aim {
        Aim::Send(send) => mask | 1u64.checked_shl(send as u32).unwrap_or(0),
        _ => mask,
    })
}

fn sent_lfos(fresh: &[LaneLfo], lagged: &[Lag], held: &Lfos) -> u64 {
    fresh.iter().zip(lagged).fold(0, |mask, (lfo, lag)| match lfo.aim {
        Aim::Send(send) if lag.from.and_then(|(index, lane)| held.get(index)?.get(lane)).is_none_or(|was| was.aim != lfo.aim) => mask | 1u64.checked_shl(send as u32).unwrap_or(0),
        _ => mask,
    })
}

fn lift_sends(cell: &TrackCell, added: u64) {
    if added == 0 {
        return;
    }
    if let Some(mut strip) = hold(&cell.strip).filter(|strip| !strip.unplayed()) {
        strip.sends.lift(added);
    }
}

fn edit_ride(cell: &TrackCell) {
    if let Some(mut strip) = hold(&cell.strip).filter(|strip| !strip.unplayed()) {
        strip.ride.edited = true;
    }
}
