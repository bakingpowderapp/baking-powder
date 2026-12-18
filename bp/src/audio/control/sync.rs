use super::*;
use crate::project::{RowTiming, band_rows, chained, group, idle_rows};

pub(in crate::audio) fn beats_of(cache: &mut Vec<(Arc<Wave>, Arc<Beats>)>, wave: &Arc<Wave>) -> Arc<Beats> {
    if let Some((_, beats)) = cache.iter().find(|(known, _)| Arc::ptr_eq(known, wave)) {
        return Arc::clone(beats);
    }
    let beats = Arc::new(Beats::of(wave));
    cache.push((Arc::clone(wave), Arc::clone(&beats)));
    beats
}

pub(in crate::audio) fn plays(index: usize, track: &Track, waves: &[Arc<Wave>], bpm: f64, cache: &mut Vec<(Arc<Wave>, Arc<Beats>)>, lidding: &mut Lids) -> Vec<Play> {
    let mut plays: Vec<Play> = track
        .clips
        .iter()
        .enumerate()
        .filter_map(|(at, clip)| {
            let file = clip.file.as_ref()?;
            let wave = waves.iter().find(|wave| wave.name == file.name).filter(|wave| wave.frames() > 0)?;
            let regions: Vec<Region> = file.spans.iter().map(|span| Region { from: span.from * wave.rate, to: span.to * wave.rate, gain: span.gain() as f32 }).collect();
            let gain = file.gain() as f32;
            let (lids, swap) = lidding.of((index, at), wave, gain, &regions, file.fades, &file.ceilings);
            let warp = file.warp.then(|| Warped { beats: beats_of(cache, wave), ratio: file.warp_ratio(bpm), mode: file.gap, tau: warp::decay_frames(file.envelope as f32, wave.rate) });
            Some(Play { start: beats(clip.start), end: beats(clip.end()), anchor: file.anchor(beats(clip.start), bpm), ratio: file.ratio(), stop: file.stop(wave.frames(), wave.rate), gain, wave: Arc::clone(wave), regions, fades: file.fades, lids, swap, warp, came: LONG_AGO, went: NEVER })
        })
        .collect();
    plays.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut joined: Vec<Play> = Vec::with_capacity(plays.len());
    for play in plays {
        match joined.last_mut() {
            Some(last) if last.end == play.start && last.ratio == play.ratio && last.stop == play.stop && last.gain == play.gain && (last.anchor - play.anchor).abs() < BEAT_EPSILON && Arc::ptr_eq(&last.wave, &play.wave) && last.regions == play.regions && last.fades == play.fades && same_lids(&last.lids, &play.lids) && last.swap == play.swap && last.warp == play.warp => last.end = play.end,
            _ => joined.push(play),
        }
    }
    joined
}


fn song_lfos(automation: &Automation, rack: &[Row]) -> Vec<LaneLfo> {
    automation.waves().into_iter().filter(|lfo| lfo.aim.fits(rack)).collect()
}

fn sounding(rack: &[Row]) -> Vec<bool> {
    rack.iter().zip(idle_rows(rack)).map(|(row, idle)| row.is_effect() && !row.bypassed() && !idle).collect()
}

fn partners(old: &[Row], new: &[Row]) -> Vec<Option<usize>> {
    let mut claimed = vec![false; new.len()];
    old.iter()
        .map(|row| {
            let at = (0..new.len()).find(|&at| !claimed[at] && new[at].id().same(row.id()) && new[at].same_kind(row))?;
            claimed[at] = true;
            Some(at)
        })
        .collect()
}

type Member = Option<(RowId, usize)>;

fn members(rack: &[Row]) -> Vec<Member> {
    (0..rack.len()).map(|at| chained(rack, at).map(|(head, band)| (rack[head].id(), band))).collect()
}

fn same_member(a: Member, b: Member) -> bool {
    match (a, b) {
        (Some((a, k)), Some((b, j))) => a.same(b) && k == j,
        (None, None) => true,
        _ => false,
    }
}

fn heads(rack: &[Row]) -> impl Iterator<Item = (usize, RowId)> + '_ {
    rack.iter().enumerate().filter(|(_, row)| row.parallel().is_some() && !row.id().is_none()).map(|(at, row)| (at, row.id()))
}

struct Regroup {
    was: Vec<Member>,
    now: Vec<Member>,
    kept: Vec<RowId>,
    held: Vec<RowId>,
    reordered: Vec<(RowId, usize)>,
}

impl Regroup {
    fn of(old: &[Row], new: &[Row], partners: &[Option<usize>]) -> Regroup {
        let (was, now) = (members(old), members(new));
        let mut kept = Vec::new();
        let mut held = Vec::new();
        let mut reordered = Vec::new();
        for (from, id) in heads(old) {
            let Some(to) = heads(new).find(|(_, other)| other.same(id)).map(|(at, _)| at) else {
                continue;
            };
            kept.push(id);
            let (Some(before), Some(after)) = (old[from].parallel(), new[to].parallel()) else {
                continue;
            };
            let total = |chains: [usize; fx::params::SPLIT_BANDS]| chains.iter().sum::<usize>();
            let dips = before.count() != after.count() || (before.chains() != after.chains() && total(before.chains()) == total(after.chains()));
            let stayed: Vec<Option<usize>> = (from + 1..group(old, from).end).map(|at| partners.get(at).copied().flatten()).collect();
            let landed: Vec<Option<usize>> = (to + 1..group(new, to).end).map(Some).collect();
            let involves = |member: Member| member.is_some_and(|(head, _)| head.same(id));
            let crossed = partners.iter().enumerate().any(|(at, partner)| partner.is_some_and(|moved| (involves(was[at]) || involves(now[moved])) && !same_member(was[at], now[moved])));
            if crossed || (dips && stayed != landed) {
                held.push(id);
            }
            let arrived: Vec<usize> = partners.iter().flatten().copied().collect();
            for (band, (before, after)) in band_rows(old, from).into_iter().zip(band_rows(new, to)).enumerate() {
                let stayed: Vec<usize> = before.filter_map(|at| partners.get(at).copied().flatten()).collect();
                let landed: Vec<usize> = after.filter(|at| arrived.contains(at)).collect();
                if stayed != landed {
                    reordered.push((id, band));
                }
            }
        }
        Regroup { was, now, kept, held, reordered }
    }

    fn stays(&self, id: RowId) -> bool {
        self.kept.iter().any(|kept| kept.same(id))
    }

    fn kept(&self, id: RowId) -> bool {
        self.stays(id) && !self.held.iter().any(|held| held.same(id))
    }

    fn leaving(&self, from: usize) -> Seat {
        match self.was.get(from).copied().flatten() {
            None => Seat::Rack,
            Some((head, band)) if self.kept(head) => Seat::Band(Banded { head, band }),
            Some(_) => Seat::Held,
        }
    }

    fn moving(&self, from: usize, to: usize) -> Seat {
        match (self.was.get(from).copied().flatten(), self.now.get(to).copied().flatten()) {
            (None, _) => Seat::Rack,
            (Some((head, band)), Some((into, landed))) if head.same(into) && band == landed && self.kept(head) && self.reordered.iter().any(|(id, at)| id.same(head) && *at == band) => Seat::Band(Banded { head, band }),
            (Some((id, _)), None) if self.stays(id) => Seat::Out,
            (Some(_), _) => Seat::Held,
        }
    }

    fn turning(&self, from: usize, to: usize) -> Option<Seat> {
        match (self.was.get(from).copied().flatten(), self.now.get(to).copied().flatten()) {
            (None, Some(_)) => Some(Seat::Rack),
            (Some((id, _)), None) if self.stays(id) => Some(Seat::Out),
            (None, None) | (Some(_), _) => None,
        }
    }
}

fn continues(row: &Row, above: &Row) -> bool {
    row.id().same(above.id()) && (!row.id().is_none() || row.repeats(above))
}

fn rewritten(was: &[Row], now: &[Row]) -> bool {
    was != now || was.iter().zip(now).any(|(old, new)| !old.id().same(new.id()))
}

fn staying(seats: &[usize], rows: &[Row]) -> Vec<bool> {
    let weight = |at: usize| if rows[at].takes_notes() { RACK_ROWS + 1 } else { 1 };
    let mut best: Vec<(usize, Option<usize>)> = Vec::with_capacity(seats.len());
    for at in 0..seats.len() {
        let before = (0..at).filter(|&from| seats[from] < seats[at]).max_by_key(|&from| best[from].0);
        best.push((weight(at) + before.map_or(0, |from| best[from].0), before));
    }
    let mut staying = vec![false; seats.len()];
    let mut at = (0..seats.len()).max_by_key(|&at| best[at].0);
    while let Some(here) = at {
        staying[here] = true;
        at = best[here].1;
    }
    staying
}

fn carried(was: &[Row], held: &[usize], now: &[Row]) -> Vec<usize> {
    let mut wanted = vec![0; now.len()];
    for (from, to) in partners(was, now).into_iter().enumerate() {
        if let Some(to) = to.filter(|&to| now[to].is_midi() || now[to].is_core()) {
            let sounding = was[from].times() + held.get(from).copied().unwrap_or(0);
            wanted[to] = sounding.saturating_sub(now[to].times());
        }
    }
    lingering(now, &wanted)
}

fn followed(strips: &[Banding; RACK_ROWS], kept: &[Option<usize>]) -> [Banding; RACK_ROWS] {
    std::array::from_fn(|slot| kept.get(slot).copied().flatten().and_then(|from| strips.get(from)).copied().unwrap_or(Banding::QUIET))
}

fn row_moves(was: &RowTiming, now: &RowTiming) -> bool {
    (was.before, was.signal, was.upstream, was.latency) != (now.before, now.signal, now.upstream, now.latency) || !was.folds.iter().map(|fold| (fold.lane, fold.sum)).eq(now.folds.iter().map(|fold| (fold.lane, fold.sum)))
}

fn holds_lines(row: &RowTiming) -> bool {
    row.before > 0 || row.folds.iter().any(|fold| fold.lane > 0 || fold.sum > 0)
}

#[derive(Clone, Copy, Default)]
struct Parted {
    track: bool,
    cores: u64,
    bus: Option<usize>,
}

impl Parted {
    fn of(rack: &[Row]) -> Parted {
        let cores = rack.iter().enumerate().filter(|(_, row)| row.is_core()).fold(0, |mask, (at, _)| mask | (1 << at));
        Parted { track: true, cores, bus: rack.iter().position(Row::is_bus) }
    }

    fn leaves(&self, at: usize, row: &RowTiming, was: &RackTiming, kept: &[Option<usize>]) -> bool {
        let core = self.cores & (1 << at) != 0 && row.before == 0 && row.folds.iter().all(|fold| fold.sum == 0);
        let bus = self.bus == Some(at) && summed(row) && (at + 1..was.rows.len()).all(|after| !kept.contains(&Some(after)));
        core || bus
    }

    fn arrives(&self, at: usize, row: &RowTiming, rack: &[Row]) -> bool {
        self.track && rack.get(at).is_some_and(Row::is_bus) && at + 1 == rack.len() && !rack[..at].iter().any(Row::is_bus) && summed(row)
    }
}

fn summed(row: &RowTiming) -> bool {
    row.before == 0 && row.folds.iter().all(|fold| fold.lane == 0)
}

fn rack_moves(was: &RackTiming, now: &RackTiming, kept: &[Option<usize>], rack: &[Row], carried: u64, parted: Parted) -> bool {
    let arrived = now.rows.iter().zip(kept).enumerate().any(|(at, (row, from))| match from.and_then(|from| was.rows.get(from)) {
        Some(before) => row_moves(before, row) || (carried & (1 << at) != 0 && (holds_lines(before) || holds_lines(row))),
        None => !rack.get(at).is_some_and(Row::is_core) && holds_lines(row) && !parted.arrives(at, row, rack),
    });
    arrived || was.rows.iter().enumerate().any(|(at, row)| !kept.contains(&Some(at)) && holds_lines(row) && !parted.leaves(at, row, was, kept))
}

fn track_moves(was: &TrackTiming, now: &TrackTiming, kept: &[Option<usize>], rack: &[Row], carried: u64, parted: Parted) -> bool {
    let parted = if was.pre == 0 { parted } else { Parted { cores: 0, ..parted } };
    (was.latency, was.pre, was.to_master, was.to_returns, was.to_group) != (now.latency, now.pre, now.to_master, now.to_returns, now.to_group) || rack_moves(&was.rack, &now.rack, kept, rack, carried, parted)
}

struct Kept {
    tracks: Vec<Option<usize>>,
    rows: Vec<Vec<Option<usize>>>,
    carried: Vec<u64>,
    parted: Vec<Parted>,
    returns: [Vec<Option<usize>>; SEND_COUNT],
    master: Vec<Option<usize>>,
}

fn moves(was: &Timing, now: &Timing, kept: &Kept, project: &Project) -> bool {
    let track = |index: usize| kept.tracks.get(index).copied().flatten().and_then(|from| was.tracks.get(from)).is_some_and(|before| track_moves(before, &now.tracks[index], &kept.rows[index], &project.tracks[index].rack, kept.carried.get(index).copied().unwrap_or(0), kept.parted.get(index).copied().unwrap_or_default()));
    let ret = |send: usize| was.returns[send].latency != now.returns[send].latency || was.return_to_master[send] != now.return_to_master[send] || rack_moves(&was.returns[send], &now.returns[send], &kept.returns[send], &project.sends[send].rack, 0, Parted::default());
    was.output != now.output || rack_moves(&was.master, &now.master, &kept.master, &project.master.rack, 0, Parted::default()) || (0..SEND_COUNT).any(ret) || (0..now.tracks.len().min(kept.rows.len())).any(track)
}

impl Link {
    pub(super) fn sync_rack(&self, host: Host, mirror: &mut Vec<Row>, rack: &[Row], twinned: bool) -> (bool, Vec<Option<usize>>, u64) {
        let ran = sounding(mirror);
        let partners = partners(mirror, rack);
        let regroup = mirror.iter().chain(rack).any(|row| row.parallel().is_some()).then(|| Regroup::of(mirror, rack, &partners));
        let leaving = |from: usize| regroup.as_ref().map_or(Seat::Rack, |regroup| regroup.leaving(from));
        let shifting = |from: usize, to: usize| regroup.as_ref().map_or(Seat::Rack, |regroup| regroup.moving(from, to));
        let mut kept: Vec<Option<usize>> = (0..mirror.len()).map(Some).collect();
        let mut carried = vec![false; mirror.len()];
        let mut shifted = vec![false; mirror.len()];
        let mut reshaped = false;
        for at in (0..partners.len()).rev().filter(|&at| partners[at].is_none()) {
            self.send(Message::RemoveRow { host, index: at, seat: leaving(at) });
            mirror.remove(at);
            kept.remove(at);
            carried.remove(at);
            shifted.remove(at);
            reshaped = true;
        }
        let mut seats: Vec<usize> = partners.into_iter().flatten().collect();
        let mut settled = staying(&seats, mirror);
        let mut moving: Vec<usize> = seats.iter().zip(&settled).filter(|(_, settled)| !**settled).map(|(seat, _)| *seat).collect();
        moving.sort_unstable();
        for seat in moving {
            let Some(from) = seats.iter().position(|&held| held == seat) else {
                continue;
            };
            seats.remove(from);
            settled.remove(from);
            let to = seats.iter().zip(&settled).rposition(|(&held, &settled)| settled && held < seat).map_or(0, |at| at + 1);
            seats.insert(to, seat);
            settled.insert(to, true);
            if from != to {
                let row = mirror[from];
                let place = kept[from].map_or(Seat::Rack, |was| shifting(was, seat));
                self.send(Message::MoveRow { host, from, to, insert: (row.is_core() || (row.is_effect() && row.parallel().is_none())).then(|| self.insert(row, twinned)), seat: place });
                let row = mirror.remove(from);
                mirror.insert(to, row);
                let held = kept.remove(from);
                kept.insert(to, held);
                carried.remove(from);
                carried.insert(to, row.is_core());
                shifted.remove(from);
                shifted.insert(to, true);
                reshaped = true;
            }
        }
        for (at, row) in rack.iter().enumerate() {
            if seats.get(at) != Some(&at) {
                self.send(Message::InsertRow { host, index: at, insert: self.insert(*row, twinned), joins: at > 0 && continues(row, &rack[at - 1]) });
                mirror.insert(at, *row);
                kept.insert(at, None);
                carried.insert(at, false);
                shifted.insert(at, false);
                seats.insert(at, at);
                reshaped = true;
            }
        }
        if let Some(regroup) = regroup.as_ref() {
            for at in (0..mirror.len()).filter(|&at| !shifted[at]) {
                let Some(seat) = kept[at].and_then(|was| regroup.turning(was, at)) else {
                    continue;
                };
                let insert = (matches!(seat, Seat::Rack) && rack[at].chainable()).then(|| self.insert(rack[at], twinned));
                self.send(Message::Turn { host, index: at, insert, seat });
            }
        }
        let sounds = sounding(rack);
        for (index, (mine, theirs)) in mirror.iter_mut().zip(rack).enumerate() {
            let woken = sounds[index] && kept[index].is_some_and(|from| !ran[from]);
            if woken {
                *mine = *theirs;
                self.renew(host, index, *theirs, twinned);
            } else if mine != theirs {
                *mine = *theirs;
                self.send(Message::Row { host, index, row: *theirs });
            }
        }
        for id in regroup.iter().flat_map(|regroup| &regroup.held) {
            self.send(Message::Dip { host, id: *id });
        }
        let carried = carried.iter().enumerate().filter(|(_, moved)| **moved).fold(0, |mask, (at, _)| mask | (1 << at));
        (reshaped, kept, carried)
    }

    fn renew(&self, host: Host, index: usize, row: Row, twinned: bool) {
        self.send(Message::RenewRow { host, index, insert: self.insert(row, twinned) });
    }
}

impl Audio {
    fn resend_row(&self, project: &Project, track: usize, row: usize) {
        if let Some(found) = project.tracks.get(track).and_then(|found| found.rack.get(row)) {
            self.link.send(Message::Row { host: Host::Track(track), index: row, row: *found });
        }
    }

    fn resend_strip(&self, index: usize) {
        if let Some(mirror) = self.tracks.get(index) {
            self.link.send(Message::Strip { track: index, gain: mirror.gain, heard: mirror.heard, pours: mirror.pours, unmuted: mirror.unmuted, group: mirror.group });
        }
    }

    fn resend_sends(&self, index: usize) {
        if let Some(mirror) = self.tracks.get(index) {
            self.link.send(Message::Sends { track: index, amounts: mirror.sends });
        }
    }

    fn resend_return_row(&self, project: &Project, index: usize, row: usize) {
        let host = return_host(index);
        if let Some(found) = project.rack(host).get(row) {
            self.link.send(Message::Row { host, index: row, row: *found });
        }
    }

    fn resend_return_gain(&self, index: usize) {
        match return_host(index) {
            Host::Send(send) => self.link.send(Message::Return { send, gain: self.sends[send].gain }),
            _ => self.link.send(Message::Master { gain: self.master.gain }),
        }
    }

    pub fn insert(&mut self, at: usize, track: &Track) {
        self.link.open();
        let played = played(&track.rack, at);
        let rack = self.link.rack(&played);
        let id = RowId::parse(&track.id).unwrap_or(RowId::NONE);
        self.link.send(Message::Insert { at, rack, strip: Strip { id, ..Strip::fresh(self.link.max_frames, cap(self.link.sample_rate)) } });
        self.tracks.insert(at, Mirror { id: track.id.clone(), gain: 1.0, heard: true, pours: true, unmuted: true, twinned: false, group: None, sends: [0.0; SEND_COUNT], rack: played, places: places(&track.rack), written: track.rack.clone(), lingering: Vec::new(), solo: None, level: (0.0, 0.0), gauges: [0.0; RACK_ROWS], signals: [0.0; RACK_ROWS], strips: NO_STRIPS, plays: Vec::new(), was: None });
    }

    pub fn remove(&mut self, at: usize) {
        self.link.open();
        self.link.send(Message::Remove { at });
        self.tracks.remove(at);
    }

    pub fn move_track(&mut self, from: usize, to: usize) {
        self.link.open();
        self.link.send(Message::Move { from, to });
        let mirror = self.tracks.remove(from);
        self.tracks.insert(to, mirror);
    }

    fn follow(&mut self, tracks: &[Track]) {
        let mut claimed = vec![false; tracks.len()];
        let partners: Vec<Option<usize>> = self
            .tracks
            .iter()
            .map(|mirror| {
                let at = (0..tracks.len()).find(|&at| !claimed[at] && tracks[at].id == mirror.id)?;
                claimed[at] = true;
                Some(at)
            })
            .collect();
        for at in (0..partners.len()).rev().filter(|&at| partners[at].is_none()) {
            self.remove(at);
        }
        let mut seats: Vec<usize> = partners.into_iter().flatten().collect();
        for (at, track) in tracks.iter().enumerate() {
            match seats.iter().position(|&seat| seat == at) {
                Some(from) if from == at => {}
                Some(from) => {
                    self.move_track(from, at);
                    let seat = seats.remove(from);
                    seats.insert(at, seat);
                }
                None => {
                    self.insert(at, track);
                    seats.insert(at, at);
                }
            }
        }
    }

    fn restore(&self, project: &Project, gone: &Gone) {
        for &index in &gone.volume {
            self.resend_strip(index);
        }
        for &index in &gone.sends {
            self.resend_sends(index);
        }
        for &(track, row) in &gone.rows {
            self.resend_row(project, track, row);
        }
    }

    fn restore_returns(&self, project: &Project, gone: &Gone) {
        for &index in &gone.volume {
            self.resend_return_gain(index);
        }
        for &(index, row) in &gone.rows {
            self.resend_return_row(project, index, row);
        }
    }

    pub fn clear(&mut self) {
        self.link.send(Message::Clear);
        self.tracks.clear();
        self.curves.clear();
        self.lfos.clear();
        self.return_curves.clear();
        self.return_lfos.clear();
        for mirror in &mut self.sends {
            mirror.rack.clear();
        }
        self.master.rack.clear();
        self.timing = Timing::default();
        self.cleared = true;
        if self.recipe.take().is_some() {
            self.seer.dispatch(None, self.link.sample_rate);
        }
        if self.twin_recipe.take().is_some() {
            self.twin_seer.dispatch(None, self.link.sample_rate);
        }
    }

    pub fn install(&mut self, project: &Project, solo: Option<usize>, solos: &[Option<CoreSolo>], waves: &[Arc<Wave>]) {
        self.link.open();
        self.clear();
        self.song.clear();
        self.lids.forget_held();
        self.sync(project, solo, solos, waves);
    }

    pub fn sync(&mut self, project: &Project, solo: Option<usize>, solos: &[Option<CoreSolo>], waves: &[Arc<Wave>]) {
        self.link.flush();
        self.link.open();
        let loose = project.loosened(&self.grips);
        let written = &*loose;
        self.follow(&written.tracks);
        for (mirror, track) in self.tracks.iter_mut().zip(&written.tracks).filter(|(mirror, track)| rewritten(&mirror.written, &track.rack)) {
            mirror.lingering = carried(&mirror.written, &mirror.lingering, &track.rack);
            mirror.written.clone_from(&track.rack);
        }
        let expanded = written.expanded(|track| self.tracks.get(track).map_or(&[], |mirror| &mirror.lingering));
        let project = &*expanded;
        let mut reshaped = false;
        let mut kept = Kept { tracks: self.tracks.iter().map(|mirror| mirror.was).collect(), rows: Vec::with_capacity(self.tracks.len()), carried: Vec::with_capacity(self.tracks.len()), parted: Vec::with_capacity(self.tracks.len()), returns: Default::default(), master: Vec::new() };
        if self.bpm != project.bpm {
            self.bpm = project.bpm;
            self.link.send(Message::Tempo { bpm: project.bpm });
        }
        let key = project.key_bits();
        if self.key != key {
            self.key = key;
            self.link.send(Message::Key { bits: key });
        }
        self.beats.retain(|(wave, _)| waves.iter().any(|kept| Arc::ptr_eq(kept, wave)));
        let tracks = &project.tracks;
        let solo_of = |index: usize| solos.get(index).copied().flatten();
        let audible = heard(project);
        let named = signalled(project);
        let wanted = |index: usize| !tracks[index].audio && (named & (1 << index) != 0 || project.group_of(index).is_some_and(|group| named & (1 << group) != 0));
        let mut twins_changed = false;
        for (index, (track, mirror)) in tracks.iter().zip(self.tracks.iter_mut()).enumerate() {
            mirror.places = places_with(&written.tracks[index].rack, &mirror.lingering);
            let solo = solo_of(index).map(|solo| Alone::of(solo, &mirror.places));
            let group = project.group_of(index);
            let heard = audible[index];
            let pours = pours(project, &audible, index);
            let unmuted = !track.mute;
            if mirror.gain != track.gain || mirror.heard != heard || mirror.pours != pours || mirror.unmuted != unmuted || mirror.group != group {
                mirror.gain = track.gain;
                mirror.heard = heard;
                mirror.pours = pours;
                mirror.unmuted = unmuted;
                mirror.group = group;
                self.link.send(Message::Strip { track: index, gain: track.gain, heard, pours, unmuted, group });
            }
            if mirror.sends != track.sends {
                mirror.sends = track.sends;
                self.link.send(Message::Sends { track: index, amounts: track.sends });
            }
            kept.parted.push(Parted::of(&mirror.rack));
            let (changed, rows, carried) = self.link.sync_rack(Host::Track(index), &mut mirror.rack, &track.rack, mirror.twinned);
            reshaped |= changed;
            mirror.strips = followed(&mirror.strips, &rows);
            kept.rows.push(rows);
            kept.carried.push(carried);
            if mirror.twinned != wanted(index) {
                twins_changed = true;
                mirror.twinned = wanted(index);
                let lines = mirror.twinned.then(|| Box::new(TwinLines::new(self.link.max_frames, cap(self.link.sample_rate))));
                self.link.send(Message::Twins { track: index, lines, units: self.link.twins(&mirror.rack, mirror.twinned) });
            }
            if mirror.solo != solo {
                let woken = mirror.solo.is_some_and(|was| !was.effects) && solo.is_none_or(|now| now.effects);
                mirror.solo = solo;
                self.link.send(Message::CoreSolo { track: index, solo });
                for (row, entry) in mirror.rack.iter().enumerate().filter(|(_, entry)| woken && entry.is_effect() && !entry.bypassed()) {
                    self.link.renew(Host::Track(index), row, *entry, false);
                }
            }
            let plays = plays(index, track, waves, project.bpm, &mut self.beats, &mut self.lids);
            if mirror.plays != plays {
                mirror.plays = plays.clone();
                self.link.send(Message::Plays { track: index, plays });
            }
        }
        self.lids.sweep();
        if self.master.gain != project.master.gain {
            self.master.gain = project.master.gain;
            self.link.send(Message::Master { gain: project.master.gain });
        }
        self.master.places = places(&written.master.rack);
        let (mut restacked, rows, _) = self.link.sync_rack(Host::Master, &mut self.master.rack, &project.master.rack, false);
        kept.master = rows;
        self.master.strips = followed(&self.master.strips, &kept.master);
        for (index, (send, mirror)) in project.sends.iter().zip(self.sends.iter_mut()).enumerate() {
            if mirror.gain != send.gain {
                mirror.gain = send.gain;
                self.link.send(Message::Return { send: index, gain: send.gain });
            }
            mirror.places = places(&written.sends[index].rack);
            let (changed, rows, _) = self.link.sync_rack(Host::Send(index), &mut mirror.rack, &send.rack, false);
            restacked |= changed;
            kept.returns[index] = rows;
            mirror.strips = followed(&mirror.strips, &kept.returns[index]);
        }
        if self.solo != solo {
            self.solo = solo;
            self.link.send(Message::SendSolo { send: solo });
        }
        if self.metronome != project.metronome {
            self.metronome = project.metronome;
            self.link.send(Message::Metronome { on: project.metronome });
        }
        let song: Song = tracks.iter().map(Track::song_notes).collect();
        if song != self.song {
            self.song = song.clone();
            self.link.send(Message::Song(Box::new(song)));
        }
        let leaders = led(project);
        if leaders != self.leaders {
            self.leaders = leaders;
            self.link.send(Message::Leaders { leaders: leaders.0, order: leaders.1 });
        }
        let origin = |index: usize| kept.tracks.get(index).copied().flatten();
        let origins = Origins::of(&kept.tracks);
        let reordered = (0..kept.tracks.len()).any(|index| origin(index) != Some(index));
        let rows: Vec<&[Option<usize>]> = kept.rows.iter().map(Vec::as_slice).collect();
        let curves: Curves = tracks.iter().map(|track| track.automation.curves.clone()).collect();
        if reordered || curves != self.curves {
            let gone = gone(&curves, &self.curves, origin, &rows, |curve| &curve.aim);
            self.curves = curves.clone();
            self.link.send(Message::Curves(Box::new(curves), origins));
            self.restore(project, &gone);
        }
        let lfos: Lfos = tracks.iter().map(|track| song_lfos(&track.automation, &track.rack)).collect();
        if reordered || reshaped || lfos != self.lfos {
            let gone = gone(&lfos, &self.lfos, origin, &rows, |lfo| &lfo.aim);
            let lagged = lags(&lfos, &self.lfos, origin, &rows);
            self.lfos = lfos.clone();
            self.link.send(Message::Lfos(Box::new(lfos), lagged));
            self.restore(project, &gone);
        }
        let return_rows: Vec<&[Option<usize>]> = kept.returns.iter().chain(std::iter::once(&kept.master)).map(Vec::as_slice).collect();
        let return_curves: Curves = project.returns().map(|ret| ret.automation.curves.clone()).collect();
        if return_curves != self.return_curves {
            let gone = gone(&return_curves, &self.return_curves, Some, &return_rows, |curve| &curve.aim);
            self.return_curves = return_curves.clone();
            self.link.send(Message::ReturnCurves(Box::new(return_curves)));
            self.restore_returns(project, &gone);
        }
        let return_lfos: Lfos = project.returns().map(|ret| song_lfos(&ret.automation, &ret.rack)).collect();
        if restacked || return_lfos != self.return_lfos {
            let gone = gone(&return_lfos, &self.return_lfos, Some, &return_rows, |lfo| &lfo.aim);
            let lagged = lags(&return_lfos, &self.return_lfos, Some, &return_rows);
            self.return_lfos = return_lfos.clone();
            self.link.send(Message::ReturnLfos(Box::new(return_lfos), lagged));
            self.restore_returns(project, &gone);
        }
        let timing = Timing::of(project, self.link.sample_rate);
        if reshaped || timing != self.timing {
            let moved = self.cleared || moves(&self.timing, &timing, &kept, project);
            self.link.send(Message::Timing(Box::new(Plan::of(&timing, project, self.link.max_frames, moved))));
            self.timing = timing;
        }
        self.cleared = false;
        for (index, mirror) in self.tracks.iter_mut().enumerate() {
            mirror.was = Some(index);
        }
        self.link.commit();
        if !self.seer.sees() {
            return;
        }
        let soloed = project.tracks.iter().any(|track| track.solo);
        let audible = self.seer.inline().then(|| vision::Audible::of(project, solo, solos));
        let recipe = vision::recipe(project, solo, waves, |host, row| audible.as_ref().is_none_or(|audible| audible.hears(project, host, row)));
        if recipe != self.recipe || (twins_changed && !soloed) {
            for (host, index) in vision::unforeseen(project, recipe.as_ref()) {
                self.link.send(Message::Forget { host, index });
            }
            self.recipe = recipe;
            self.shared = !soloed;
            let rendered = self.seer.dispatch(self.recipe.clone(), self.link.sample_rate);
            self.deliver(rendered);
        }
        let twinned = |host: Host| host.track().and_then(|track| self.tracks.get(track)).is_some_and(|mirror| mirror.twinned);
        let keyed = |host: Host, row: usize| twinned(host) && audible.as_ref().is_none_or(|audible| audible.keys(project, host, row));
        let twin_recipe = (soloed && self.tracks.iter().any(|mirror| mirror.twinned)).then(|| vision::recipe(&unsoloed(project), solo, waves, keyed)).flatten();
        if twin_recipe != self.twin_recipe || (twins_changed && soloed) {
            self.twin_recipe = twin_recipe;
            let rendered = self.twin_seer.dispatch(self.twin_recipe.clone(), self.link.sample_rate);
            self.deliver_twins(rendered);
        }
    }
}

fn unsoloed(project: &Project) -> Project {
    let mut calm = project.clone();
    for track in &mut calm.tracks {
        track.solo = false;
    }
    calm
}

pub(in crate::audio) fn unled() -> ([u8; TRACKS], [u8; TRACKS]) {
    ([u8::MAX; TRACKS], std::array::from_fn(|track| track as u8))
}

fn led(project: &Project) -> ([u8; TRACKS], [u8; TRACKS]) {
    let count = project.tracks.len().min(TRACKS);
    let mut leaders: Vec<Option<usize>> = project.tracks.iter().take(count).enumerate().map(|(track, owner)| owner.follows.filter(|&leader| leader < count && leader != track)).collect();
    while let Some(cycle) = (0..count).find_map(|track| looped(&leaders, track)) {
        leaders[cycle] = None;
    }
    let depth = |track: usize| std::iter::successors(Some(track), |&at| leaders[at]).count();
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&track| depth(track));
    let (mut led, mut ordered) = unled();
    for (track, leader) in leaders.iter().enumerate() {
        led[track] = leader.map_or(u8::MAX, |leader| leader as u8);
    }
    for (slot, track) in order.into_iter().enumerate() {
        ordered[slot] = track as u8;
    }
    (led, ordered)
}

fn looped(leaders: &[Option<usize>], track: usize) -> Option<usize> {
    let mut path = vec![track];
    let mut at = track;
    while let Some(next) = leaders[at] {
        if let Some(from) = path.iter().position(|&seen| seen == next) {
            return path[from..].iter().copied().min();
        }
        path.push(next);
        at = next;
    }
    None
}

#[derive(Default)]
struct Gone {
    volume: Vec<usize>,
    sends: Vec<usize>,
    rows: Vec<(usize, usize)>,
}

fn landings<T>(was: &[T], rows: &[Option<usize>], aim: impl Fn(&T) -> &Aim) -> Vec<Option<Aim>> {
    let landed = |row: usize| rows.iter().position(|&from| from == Some(row));
    was.iter()
        .map(|lane| {
            let mut landing = aim(lane).clone();
            landing.remap(&landed).then_some(landing)
        })
        .collect()
}

fn lags(now: &Lfos, before: &Lfos, origin: impl Fn(usize) -> Option<usize>, kept: &[&[Option<usize>]]) -> Lagged {
    let lagged = now.iter().enumerate().map(|(index, lanes)| {
        let from = origin(index);
        let was = from.and_then(|from| before.get(from)).map_or(&[][..], Vec::as_slice);
        let landings = landings(was, kept.get(index).copied().unwrap_or_default(), |lfo| &lfo.aim);
        let mut claimed = vec![false; was.len()];
        let lagged = lanes.iter().map(|lane| {
            let continued = (0..was.len()).find(|&at| !claimed[at] && landings[at].as_ref() == Some(&lane.aim));
            if let Some(at) = continued {
                claimed[at] = true;
            }
            Lag { held: None, from: from.zip(continued) }
        });
        lagged.collect()
    });
    lagged.collect()
}

fn gone<T>(now: &[Vec<T>], before: &[Vec<T>], origin: impl Fn(usize) -> Option<usize>, kept: &[&[Option<usize>]], aim: impl Fn(&T) -> &Aim + Copy) -> Gone {
    let mut gone = Gone::default();
    for (index, lanes) in now.iter().enumerate() {
        let was = origin(index).and_then(|from| before.get(from)).map_or(&[][..], Vec::as_slice);
        let landings = landings(was, kept.get(index).copied().unwrap_or_default(), aim);
        let lost: Vec<Aim> = landings.into_iter().flatten().filter(|landing| !lanes.iter().any(|lane| aim(lane) == landing)).collect();
        if lost.contains(&Aim::Gain) {
            gone.volume.push(index);
        }
        if lost.iter().any(|lost| matches!(lost, Aim::Send(_))) {
            gone.sends.push(index);
        }
        gone.rows.extend(lost.iter().filter_map(Aim::row).map(|row| (index, row)));
    }
    gone.rows.sort_unstable();
    gone.rows.dedup();
    gone
}
