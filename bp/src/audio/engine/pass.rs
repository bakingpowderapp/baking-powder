use super::*;
use crate::project::CHAINS;
use std::ops::Range;

fn pack_gauge(level: f32, signal: f32) -> u64 {
    (u64::from(level.to_bits()) << 32) | u64::from(signal.to_bits())
}

fn step_gauge(playing: Option<i64>) -> u64 {
    pack_gauge(0.0, playing.map_or(0.0, |step| (step + 1) as f32))
}

pub(super) struct Pass<'a> {
    pub(super) meters: &'a Meters,
    pub(super) d: &'a Dispatch,
    pub(super) host: Host,
    pub(super) solo: Option<Alone>,
    pub(super) segments: &'a Segments,
    pub(super) measured: Option<(i64, i64)>,
}

const REST_CURVE: [f32; sdk::spectrum::CURVE] = [0.0; sdk::spectrum::CURVE];

static HUSH: [f32; 256] = [0.0; 256];

type Play<'a> = dyn FnMut(usize, &mut Insert, &mut [f32], &mut [f32], bool) -> usize + 'a;

type Lead<'a> = dyn FnMut(usize, &mut [f32], &mut [f32]) -> (RowLag, usize) + 'a;

type Part<'a> = dyn FnMut(usize, &Range<usize>, bool, &mut [f32], &mut [f32]) + 'a;

struct Group {
    bands: [Range<usize>; CHAINS],
    on: [bool; CHAINS],
    end: usize,
}

impl Group {
    fn of(insert: &Insert, head: usize) -> Option<Group> {
        let Insert::Effect { slot: fx::Slot { params: fx::Params::Parallel(parallel), .. }, .. } = insert else {
            return None;
        };
        let mut start = head + 1;
        let bands = parallel.chains().map(|rows| {
            let band = start.min(RACK_ROWS)..(start + rows).min(RACK_ROWS);
            start += rows;
            band
        });
        Some(Group { bands, on: parallel.bands.map(|band| band.on), end: start.min(RACK_ROWS) })
    }

    fn rows(&self) -> Range<usize> {
        self.bands[0].start..self.end
    }

    fn span(&self, band: &fx::Band) -> Range<usize> {
        let first = self.bands[0].start;
        (first + band.rows.start).min(self.end)..(first + band.rows.end).min(self.end)
    }
}

fn enclosing(rows: &Rows, index: usize) -> Option<Group> {
    let mut next = 0;
    while let Some(row) = rows.get(next) {
        let position = next;
        next += 1;
        let Some(row) = grab(row) else {
            continue;
        };
        let Some(insert) = row.as_ref() else {
            break;
        };
        if let Some(group) = Group::of(insert, position) {
            if group.rows().contains(&index) {
                return Some(group);
            }
            next = group.end;
        }
    }
    None
}

pub(in crate::audio) fn banded(rows: &Rows, index: usize) -> bool {
    enclosing(rows, index).is_some()
}

pub(in crate::audio) fn band_off(rows: &Rows, index: usize) -> bool {
    enclosing(rows, index).is_some_and(|group| group.bands.iter().zip(group.on).any(|(band, on)| !on && band.contains(&index)))
}

fn run_band(rows: &Rows, span: Range<usize>, band: &fx::Band, sample_rate: f64, l: &mut [f32], r: &mut [f32], play: &mut Play, part: &mut Part) -> usize {
    let mut latency = 0;
    let (on, start, end) = (band.on, span.start, span.end);
    for at in span {
        part(band.index, &(at..at + 1), true, l, r);
        let Some(mut row) = grab(&rows[at]) else {
            continue;
        };
        let Some(insert) = row.as_mut() else {
            continue;
        };
        let Insert::Effect { slot, .. } = insert else {
            continue;
        };
        let own = slot.latency(sample_rate);
        latency += play(at, insert, l, r, on) + own;
    }
    part(band.index, &(start..end), false, l, r);
    latency
}

fn band_leave(pass: &Pass, leavers: Option<&mut Leavers>, (head, band): (RowId, usize), (spots, inside): (&Range<usize>, bool), twin: bool, l: &mut [f32], r: &mut [f32]) {
    let Some(leavers) = leavers else {
        return;
    };
    for leaver in leavers.chain.iter_mut().map_while(Option::as_mut).filter(|leaver| leaver.band.is_some_and(|banded| banded.is(head, band)) && spots.contains(&leaver.before) == inside) {
        let lag = leaver.lag;
        if !twin {
            leaver.seen = pass.d.generation;
        }
        match &mut leaver.going {
            Going::Unit(insert) if twin => twin_fade_out(pass, lag, insert, l, r),
            Going::Unit(insert) => fade_out(pass, lag, insert, l, r),
            Going::Sound { .. } => {}
        }
    }
}

fn rest(pass: &Pass, rows: &Rows, position: usize, n: usize) {
    let gauges = pass.meters.gauges(pass.host);
    gauges.rows[position].store(pack_gauge(0.0, f32::NEG_INFINITY), Ordering::Relaxed);
    let Some(tap) = tap_for(pass.meters, &pass.d.targets, pass.host.insert(position)) else {
        return;
    };
    for start in (0..n).step_by(HUSH.len()) {
        let hush = &HUSH[..HUSH.len().min(n - start)];
        tap.write(hush, hush);
    }
    if let Some(row) = grab(&rows[position])
        && let Some(Insert::Effect { unit, .. }) = row.as_ref()
        && unit.curve().is_some()
    {
        tap.write_curve(&REST_CURVE);
    }
}

fn run_group(pass: &Pass, rows: &Rows, head: &mut Insert, position: usize, group: &Group, l: &mut [f32], r: &mut [f32], stamped: bool, lag: RowLag, lead: &mut Lead, mut leavers: Option<&mut Leavers>) -> u64 {
    let (mut led, mut ran) = (0u64, 0u64);
    let mut play = |at: usize, insert: &mut Insert, l: &mut [f32], r: &mut [f32], on: bool| {
        let (lag, before) = lead(at, l, r);
        led |= 1 << at;
        if apply(pass, insert, at, l, r, stamped, lag, on, None) {
            ran |= 1 << at;
        }
        before
    };
    let id = head.row_id();
    let mut part = |band: usize, spots: &Range<usize>, inside: bool, l: &mut [f32], r: &mut [f32]| band_leave(pass, leavers.as_deref_mut(), (id, band), (spots, inside), false, l, r);
    let mut chain = |band: &fx::Band, l: &mut [f32], r: &mut [f32]| run_band(rows, group.span(band), band, pass.d.clock.sample_rate, l, r, &mut play, &mut part);
    apply(pass, head, position, l, r, stamped, lag, true, Some(&mut chain));
    for at in group.rows().filter(|at| ran & (1 << at) == 0) {
        rest(pass, rows, at, l.len());
    }
    led
}

fn apply(pass: &Pass, insert: &mut Insert, position: usize, l: &mut [f32], r: &mut [f32], stamped: bool, lag: RowLag, band: bool, chain: Option<&mut fx::Chain>) -> bool {
    let n = l.len();
    let gauges = pass.meters.gauges(pass.host);
    let gauge = &gauges.rows[position];
    let d = pass.d;
    let upstream = lag.upstream;
    match insert {
        Insert::Midi { runner, .. } => gauge.store(step_gauge(runner.playing()), Ordering::Relaxed),
        Insert::Core { layer, core, stream, l: core_l, r: core_r, pass: rendered, level, held, .. } => {
            if !stamped && !*held {
                stream.play(core.as_mut(), lane_of(layer, pass.host.track().unwrap_or(TRACKS) * RACK_ROWS + position), layer.leaving(), &mut core_l[..n], &mut core_r[..n], d);
                level.aim(layer.level as f32, n, d.clock.sample_rate);
                *rendered = d.generation;
            }
            gauge.store(step_gauge(None), Ordering::Relaxed);
        }
        Insert::Bus { master, .. } => gauges.restart(position, *master),
        Insert::Effect { slot, unit, vision, capture, warm, engage, .. } => {
            let effects = pass.solo.is_none_or(|solo| solo.effects);
            let resting = slot.bypass || !band;
            let latency = if effects || resting { lag.latency } else { 0 };
            if !band && !engage.sounding() {
                engage.begin(false, latency, l, r);
                engage.end(l, r);
                return false;
            }
            if let Some(capture) = capture {
                capture.record(l, r);
            }
            let heard = !resting && effects;
            let tap = tap_for(pass.meters, &d.targets, pass.host.insert(position));
            if let Some(tap) = tap {
                tap.write_pre(l, r);
            }
            if engage.begin(heard, latency, l, r) {
                let clock = d.behind(upstream, pass.segments);
                let routed = chain.is_some();
                match (chain, pass.measured.filter(|_| slot.kind().meters_reduction())) {
                    (Some(chain), _) => unit.route(l, r, slot, &clock, chain),
                    (None, Some((from, to))) => {
                        let edge = |frame: i64| (frame + upstream as i64 - d.now).clamp(0, n as i64) as usize;
                        measure(unit, slot, l, r, &clock, (edge(from), edge(to)), |level| gauges.hold(position, level));
                    }
                    (None, None) => unit.process(l, r, slot, &clock),
                }
                if let Some((vision, beat)) = vision.as_deref_mut().zip(clock.beat.map(|beat| beat.at(0))) {
                    vision.lay(beat, l, r, (slot.wet * slot.reverse_level()) as f32);
                }
                if scrub(l, r) {
                    pass.meters.fuse.catch(pass.host);
                }
                if routed {
                    warm.reached(slot.latency(clock.sample_rate) + unit.reach().unwrap_or(0));
                }
                warm.apply(l, r);
            }
            engage.end(l, r);
            if let Some(tap) = tap {
                tap.write_post(l, r);
                if let Some(curve) = unit.curve() {
                    tap.write_curve(if heard { curve } else { &REST_CURVE });
                }
            }
            let level = if heard { unit.gauge() } else { 0.0 };
            gauge.store(if heard { pack_gauge(level, unit.signal()) } else { pack_gauge(0.0, f32::NEG_INFINITY) }, Ordering::Relaxed);
            if pass.measured.is_none() && slot.kind().meters_reduction() {
                gauges.hold(position, level);
            }
            let landing = |frame: i64| (frame + upstream as i64 - d.now).clamp(0, n as i64);
            if matches!(slot.kind(), fx::Kind::Utility) && pass.measured.is_some_and(|(from, to)| landing(to) > landing(from)) {
                gauges.hold(position, level);
            }
            if heard && let Some(count) = slot.band_count() {
                gauges.raise_strips(position, pack_strips(unit.strips(), count));
            }
        }
    }
    true
}

fn measure(unit: &mut Effect, slot: &fx::Slot, l: &mut [f32], r: &mut [f32], clock: &Clock, (from, to): (usize, usize), mut hold: impl FnMut(f32)) {
    for (start, end) in [(0, from), (from, to), (to, l.len())] {
        if start == end {
            continue;
        }
        let clock = Clock { beat: clock.beat.map(|beat| Beat { since: beat.since + start as i64, ..beat }), ..*clock };
        unit.process(&mut l[start..end], &mut r[start..end], slot, &clock);
        if (start, end) == (from, to) {
            hold(unit.gauge());
        }
    }
}

fn twin_apply(pass: &Pass, insert: &mut Insert, l: &mut [f32], r: &mut [f32], lag: RowLag, band: bool, chain: Option<&mut fx::Chain>) -> bool {
    let Insert::Effect { slot, vision, twin, .. } = insert else {
        return true;
    };
    let Some(twin) = twin.as_deref_mut() else {
        return false;
    };
    let Twin { unit, warm, engage, level, vision: seen } = twin;
    if engage.begin(!slot.bypass && band, lag.latency, l, r) {
        let (n, d, upstream) = (l.len(), pass.d, lag.upstream);
        let clock = d.behind(upstream, pass.segments);
        let routed = chain.is_some();
        match (chain, pass.measured.filter(|_| slot.kind().meters_reduction())) {
            (Some(chain), _) => unit.route(l, r, slot, &clock, chain),
            (None, Some((from, to))) => {
                let edge = |frame: i64| (frame + upstream as i64 - d.now).clamp(0, n as i64) as usize;
                measure(unit, slot, l, r, &clock, (edge(from), edge(to)), |_| {});
            }
            (None, None) => unit.process(l, r, slot, &clock),
        }
        if let Some((vision, beat)) = seen.as_deref().or(vision.as_deref()).zip(clock.beat.map(|beat| beat.at(0))) {
            vision.lay_with(level, beat, l, r, (slot.wet * slot.reverse_level()) as f32);
        }
        if scrub(l, r) {
            pass.meters.fuse.catch(pass.host);
        }
        if routed {
            warm.reached(slot.latency(clock.sample_rate) + unit.reach().unwrap_or(0));
        }
        warm.apply(l, r);
    }
    engage.end(l, r);
    true
}

fn fade_out(pass: &Pass, lag: RowLag, insert: &mut Insert, l: &mut [f32], r: &mut [f32]) {
    let Insert::Effect { slot, unit, vision, warm, engage, .. } = insert else {
        return;
    };
    if engage.begin(false, 0, l, r) {
        let clock = pass.d.behind(lag.upstream, pass.segments);
        unit.process(l, r, slot, &clock);
        if let Some((vision, beat)) = vision.as_deref_mut().zip(clock.beat.map(|beat| beat.at(0))) {
            vision.lay(beat, l, r, (slot.wet * slot.reverse_level()) as f32);
        }
        if scrub(l, r) {
            pass.meters.fuse.catch(pass.host);
        }
        warm.apply(l, r);
    }
    engage.end(l, r);
}

fn twin_fade_out(pass: &Pass, lag: RowLag, insert: &mut Insert, l: &mut [f32], r: &mut [f32]) {
    let Insert::Effect { slot, vision, twin: Some(twin), .. } = insert else {
        return;
    };
    let Twin { unit, warm, engage, level, vision: seen } = &mut **twin;
    if engage.begin(false, 0, l, r) {
        let clock = pass.d.behind(lag.upstream, pass.segments);
        unit.process(l, r, slot, &clock);
        if let Some((vision, beat)) = seen.as_deref().or(vision.as_deref()).zip(clock.beat.map(|beat| beat.at(0))) {
            vision.lay_with(level, beat, l, r, (slot.wet * slot.reverse_level()) as f32);
        }
        if scrub(l, r) {
            pass.meters.fuse.catch(pass.host);
        }
        warm.apply(l, r);
    }
    engage.end(l, r);
}

fn leave(pass: &Pass, leavers: Option<&mut Leavers>, left: &mut usize, upto: usize, twin: bool, l: &mut [f32], r: &mut [f32]) {
    let Some(Leavers { chain, cores }) = leavers else {
        return;
    };
    while let Some(leaver) = chain.get_mut(*left).and_then(Option::as_mut).filter(|leaver| leaver.before <= upto) {
        *left += 1;
        if leaver.band.is_some() {
            continue;
        }
        let lag = leaver.lag;
        match &mut leaver.going {
            Going::Sound { core, swell } => {
                let mut carried = cores.get_mut(*core).and_then(Option::as_mut);
                if !twin && let Some(carried) = carried.as_deref_mut() {
                    lag_carried(carried, pass.d.generation, l.len());
                }
                pour_sound(carried, swell, pass.d, (!twin).then_some(pass.solo), l, r);
            }
            Going::Unit(Insert::Bus { glides, l: aside_l, r: aside_r, .. }) => {
                if !twin {
                    for glide in glides.iter_mut() {
                        glide.aim(1.0, l.len(), pass.d.clock.sample_rate);
                    }
                }
                bus_aside(&glides[0], l, r, aside_l, aside_r);
            }
            Going::Unit(insert) if twin => twin_fade_out(pass, lag, insert, l, r),
            Going::Unit(insert) => fade_out(pass, lag, insert, l, r),
        }
    }
}

fn bus_aside(glide: &Glide, l: &mut [f32], r: &mut [f32], aside_l: &mut [f32], aside_r: &mut [f32]) {
    let n = l.len().min(r.len()).min(aside_l.len()).min(aside_r.len());
    match glide.steady() {
        Some(level) => {
            for i in 0..n {
                aside_l[i] = l[i] * level;
                aside_r[i] = r[i] * level;
            }
        }
        None => {
            for i in 0..n {
                let level = glide.sweep.at(i);
                aside_l[i] = l[i] * level;
                aside_r[i] = r[i] * level;
            }
        }
    }
    l.fill(0.0);
    r.fill(0.0);
}

fn bus_join(glide: &Glide, l: &mut [f32], r: &mut [f32], aside_l: &[f32], aside_r: &[f32]) {
    let n = l.len().min(r.len()).min(aside_l.len()).min(aside_r.len());
    match glide.steady() {
        Some(level) => {
            for i in 0..n {
                l[i] = l[i] * level + aside_l[i];
                r[i] = r[i] * level + aside_r[i];
            }
        }
        None => {
            for i in 0..n {
                let level = glide.sweep.at(i);
                l[i] = l[i] * level + aside_l[i];
                r[i] = r[i] * level + aside_r[i];
            }
        }
    }
}

fn lag_carried(carried: &mut Carried, generation: u64, n: usize) {
    if let Insert::Core { lane, l, r, .. } = &mut carried.insert
        && lane.offset > 0
        && carried.lagged != generation
    {
        lane.apply(&mut l[..n], &mut r[..n]);
        carried.lagged = generation;
    }
}

fn rejoin(leavers: Option<&mut Leavers>, twin: bool, l: &mut [f32], r: &mut [f32]) {
    let Some(leavers) = leavers else {
        return;
    };
    let count = leavers.chain.iter().take_while(|held| held.is_some()).count();
    for leaver in leavers.chain[..count].iter_mut().rev().flatten() {
        if let Going::Unit(Insert::Bus { glides, l: aside_l, r: aside_r, sums: [sum, twin_sum], .. }) = &mut leaver.going {
            if twin { twin_sum } else { sum }.apply(l, r);
            bus_join(&glides[1], l, r, aside_l, aside_r);
        }
    }
}

fn leavers(leaving: &Mutex<Leavers>) -> Option<MutexGuard<'_, Leavers>> {
    grab(leaving).filter(|leavers| leavers.leaving())
}

fn twin_group(pass: &Pass, rows: &Rows, head: &mut Insert, group: &Group, l: &mut [f32], r: &mut [f32], lag: RowLag, mut plan: Option<&mut TrackPlan>, mut leavers: Option<&mut Leavers>) -> bool {
    let (mut whole, mut ran) = (true, 0u64);
    let mut play = |at: usize, insert: &mut Insert, l: &mut [f32], r: &mut [f32], on: bool| {
        let (lag, before) = match plan.as_deref_mut().and_then(|plan| plan.rows.get_mut(at)) {
            Some(planned) => {
                planned.twin_before.apply(l, r);
                (planned.lag(), planned.twin_before.offset)
            }
            None => (RowLag::default(), 0),
        };
        whole &= twin_apply(pass, insert, l, r, lag, on, None);
        ran |= 1 << at;
        before
    };
    let id = head.row_id();
    let mut part = |band: usize, spots: &Range<usize>, inside: bool, l: &mut [f32], r: &mut [f32]| band_leave(pass, leavers.as_deref_mut(), (id, band), (spots, inside), true, l, r);
    let mut chain = |band: &fx::Band, l: &mut [f32], r: &mut [f32]| run_band(rows, group.span(band), band, pass.d.clock.sample_rate, l, r, &mut play, &mut part);
    let routed = twin_apply(pass, head, l, r, lag, true, Some(&mut chain));
    for at in group.rows().filter(|at| ran & (1 << at) == 0) {
        if let Some(planned) = plan.as_deref_mut().and_then(|plan| plan.rows.get_mut(at)) {
            planned.twin_before.rest();
        }
    }
    routed && whole
}

pub(super) fn run_twin(rows: &Rows, leaving: &Mutex<Leavers>, pass: &Pass, l: &mut [f32], r: &mut [f32], (aside_l, aside_r): (&mut [f32], &mut [f32]), mut plan: Option<&mut TrackPlan>) -> bool {
    let (mut split, mut whole) = (None, true);
    let (mut leavers, mut left) = (leavers(leaving), 0);
    let mut next = 0;
    while let Some(row) = rows.get(next) {
        let position = next;
        next += 1;
        leave(pass, leavers.as_deref_mut(), &mut left, position, true, l, r);
        let Some(mut row) = grab(row) else {
            continue;
        };
        let Some(insert) = row.as_mut() else {
            break;
        };
        let mut planned = plan.as_deref_mut().and_then(|plan| plan.rows.get_mut(position));
        let lag = planned.as_ref().map_or(RowLag::default(), |planned| planned.lag());
        if let Some(planned) = planned.as_deref_mut() {
            planned.twin_before.apply(l, r);
        }
        if let Some(group) = Group::of(insert, position) {
            next = group.end;
            whole &= twin_group(pass, rows, insert, &group, l, r, lag, plan.as_deref_mut(), leavers.as_deref_mut());
            continue;
        }
        let fold = planned.and_then(|planned| planned.folds.iter_mut().find(|fold| fold.core == position));
        match insert {
            Insert::Effect { .. } => whole &= twin_apply(pass, insert, l, r, lag, true, None),
            Insert::Core { level, l: core_l, r: core_r, pass: rendered, .. } => {
                if let Some(fold) = fold {
                    fold.twin_sum.apply(l, r);
                }
                if *rendered == pass.d.generation {
                    pour_core(level, core_l, core_r, l, r);
                }
            }
            Insert::Bus { glides, .. } if split.is_none() => {
                if let Some(fold) = fold {
                    fold.twin_lane.apply(l, r);
                }
                bus_aside(&glides[0], l, r, aside_l, aside_r);
                split = Some(position);
            }
            Insert::Midi { .. } | Insert::Bus { .. } => {}
        }
    }
    leave(pass, leavers.as_deref_mut(), &mut left, usize::MAX, true, l, r);
    rejoin(leavers.as_deref_mut(), true, l, r);
    drop(leavers);
    let Some(position) = split else {
        return whole;
    };
    if let Some(fold) = plan.and_then(|plan| plan.rows.get_mut(position)).and_then(|planned| planned.folds.iter_mut().find(|fold| fold.core == position)) {
        fold.twin_sum.apply(l, r);
    }
    if let Some(row) = grab(&rows[position])
        && let Some(Insert::Bus { glides, .. }) = row.as_ref()
    {
        bus_join(&glides[1], l, r, aside_l, aside_r);
    }
    whole
}

fn pour(pass: &Pass, insert: &mut Insert, position: usize, l: &mut [f32], r: &mut [f32]) {
    let Insert::Core { level, heard, l: core_l, r: core_r, pass: rendered, .. } = insert else {
        return;
    };
    if *rendered != pass.d.generation {
        return;
    }
    let holds = pass.solo.is_none_or(|solo| solo.holds(position));
    pour_heard(level, heard, holds, pass.d.clock.sample_rate, core_l, core_r, l, r);
}

pub(in crate::audio) fn run_rows(rows: &Rows, leaving: &Mutex<Leavers>, host: Host, l: &mut [f32], r: &mut [f32], meters: &Meters, d: &Dispatch, lags: &Lags, segments: &Segments, measured: Option<(i64, i64)>) {
    let pass = Pass { meters, d, host, solo: None, segments, measured };
    let (mut leavers, mut left) = (leavers(leaving), 0);
    let mut next = 0;
    while let Some(row) = rows.get(next) {
        let position = next;
        next += 1;
        leave(&pass, leavers.as_deref_mut(), &mut left, position, false, l, r);
        let Some(mut row) = grab(row) else {
            continue;
        };
        let Some(insert) = row.as_mut() else {
            break;
        };
        if let Some(group) = Group::of(insert, position) {
            next = group.end;
            run_group(&pass, rows, insert, position, &group, l, r, false, lags[position], &mut |at, _, _| (lags[at], 0), leavers.as_deref_mut());
            continue;
        }
        apply(&pass, insert, position, l, r, false, lags[position], true, None);
        pour(&pass, insert, position, l, r);
    }
    leave(&pass, leavers.as_deref_mut(), &mut left, usize::MAX, false, l, r);
    rejoin(leavers.as_deref_mut(), false, l, r);
}

fn lingers(insert: &Insert, n: usize) -> bool {
    match insert {
        Insert::Core { layer, core, l, r, .. } => layer.leaving() && (core.active() || l[..n].iter().chain(&r[..n]).any(|sample| sample.abs() > QUIET)),
        Insert::Midi { row, runner, stream } => row.leaving() && !runner.idle(stream.sounding()),
        Insert::Effect { .. } | Insert::Bus { .. } => false,
    }
}

pub(super) fn run_routed(rows: &Rows, leaving: &Mutex<Leavers>, pass: &Pass, l: &mut [f32], r: &mut [f32], mut plan: Option<&mut TrackPlan>) {
    let n = l.len();
    let mut split = None;
    let mut sounding = 0;
    let (mut leavers, mut left) = (leavers(leaving), 0);
    let mut next = 0;
    while let Some(row) = rows.get(next) {
        let position = next;
        next += 1;
        leave(pass, leavers.as_deref_mut(), &mut left, position, false, l, r);
        let Some(mut row) = grab(row) else {
            continue;
        };
        let Some(insert) = row.as_mut() else {
            break;
        };
        let mut planned = plan.as_deref_mut().and_then(|plan| plan.rows.get_mut(position));
        let lag = planned.as_ref().map_or(RowLag::default(), |planned| planned.lag());
        if let Some(planned) = planned.as_deref_mut() {
            planned.before.apply(l, r);
        }
        if let Some(group) = Group::of(insert, position) {
            next = group.end;
            let mut lead = |at: usize, l: &mut [f32], r: &mut [f32]| match plan.as_deref_mut().and_then(|plan| plan.rows.get_mut(at)) {
                Some(planned) => {
                    planned.before.apply(l, r);
                    (planned.lag(), planned.before.offset)
                }
                None => (RowLag::default(), 0),
            };
            let led = run_group(pass, rows, insert, position, &group, l, r, true, lag, &mut lead, leavers.as_deref_mut());
            for at in group.rows().filter(|at| led & (1 << at) == 0) {
                if let Some(planned) = plan.as_deref_mut().and_then(|plan| plan.rows.get_mut(at)) {
                    planned.before.rest();
                }
            }
            continue;
        }
        apply(pass, insert, position, l, r, true, lag, true, None);
        sounding |= u64::from(lingers(insert, n)) << position;
        let fold = planned.and_then(|planned| planned.folds.iter_mut().find(|fold| fold.core == position));
        match insert {
            Insert::Core { .. } => {
                if let Some(fold) = fold {
                    delay_lane(insert, n, &mut fold.lane);
                    fold.sum.apply(l, r);
                }
                pour(pass, insert, position, l, r);
            }
            Insert::Bus { levels, glides, l: aside_l, r: aside_r, .. } if split.is_none() && aside_l.len() >= n => {
                if let Some(fold) = fold {
                    fold.lane.apply(l, r);
                }
                for (glide, level) in glides.iter_mut().zip(levels.iter()) {
                    glide.aim(*level, n, pass.d.clock.sample_rate);
                }
                bus_aside(&glides[0], l, r, aside_l, aside_r);
                split = Some(position);
            }
            Insert::Midi { .. } | Insert::Effect { .. } | Insert::Bus { .. } => {}
        }
    }
    leave(pass, leavers.as_deref_mut(), &mut left, usize::MAX, false, l, r);
    rejoin(leavers.as_deref_mut(), false, l, r);
    drop(leavers);
    pass.meters.gauges(pass.host).linger(sounding, pass.d.batches);
    let Some(position) = split else {
        return;
    };
    if let Some(fold) = plan.and_then(|plan| plan.rows.get_mut(position)).and_then(|planned| planned.folds.iter_mut().find(|fold| fold.core == position)) {
        fold.sum.apply(l, r);
    }
    if let Some(row) = grab(&rows[position])
        && let Some(Insert::Bus { glides, l: aside_l, r: aside_r, .. }) = row.as_ref()
    {
        bus_join(&glides[1], l, r, &aside_l[..n], &aside_r[..n]);
    }
}

fn delay_lane(insert: &mut Insert, n: usize, delay: &mut Delay) {
    if let Insert::Core { l, r, .. } = insert {
        delay.apply(&mut l[..n], &mut r[..n]);
    }
}

fn each_runner_of(rows: &Rows, f: &mut impl FnMut(usize, &MidiRow, &mut Runner, &mut Stream)) {
    for (position, row) in rows.iter().enumerate() {
        let Some(mut row) = grab(row) else {
            continue;
        };
        match row.as_mut() {
            Some(Insert::Midi { row, runner, stream }) => f(position, row, runner.as_mut(), stream.as_mut()),
            Some(Insert::Core { .. } | Insert::Effect { .. } | Insert::Bus { .. }) => {}
            None => break,
        }
    }
}

pub(in crate::audio) fn each_struck(table: &Table, count: usize, track: usize, now: i64, velocity: u8, mut f: impl FnMut(&mut Runner, &mut Stream, u8)) {
    if track >= count {
        return;
    }
    if let Some(cell) = table.tracks.get(track) {
        let key = table.key.load(Ordering::Relaxed);
        each_runner_of(&cell.rows, &mut |position, row, runner, stream| {
            if position == 0 {
                stream.now = now;
                runner.snap_to(row.snap(key));
                runner.transpose_by(row.shift());
                f(runner, stream, row.struck(velocity));
            }
        });
    }
}

pub(in crate::audio) fn each_midi(table: &Table, count: usize, track: usize, now: i64, mut f: impl FnMut(&mut Runner, &mut Stream)) {
    each_struck(table, count, track, now, 0, |runner, stream, _| f(runner, stream));
}

pub(in crate::audio) fn forget_onsets(table: &Table, count: usize) {
    for cell in table.tracks.iter().take(count) {
        each_runner_of(&cell.rows, &mut |_, _, _, stream| stream.onsets_mut().forget());
    }
}

pub(in crate::audio) fn retime_onsets(table: &Table, count: usize, now: i64, gained: f64) {
    for cell in table.tracks.iter().take(count) {
        each_runner_of(&cell.rows, &mut |_, _, _, stream| stream.onsets_mut().retime(now, gained));
    }
}

pub(in crate::audio) fn each_runner(table: &Table, count: usize, track: usize, mut f: impl FnMut(&mut Runner)) {
    if track >= count {
        return;
    }
    if let Some(cell) = table.tracks.get(track) {
        each_runner_of(&cell.rows, &mut |_, _, runner, _| f(runner));
    }
}

pub(in crate::audio) fn restart_rows(rows: &Rows, cold: bool, effects: bool) {
    for (index, row) in rows.iter().enumerate() {
        let quiet = cold && band_off(rows, index);
        let Some(mut row) = grab(row) else {
            continue;
        };
        if let Some(Insert::Core { heard, .. }) = row.as_mut()
            && cold
        {
            *heard = None;
        }
        if let Some(Insert::Bus { levels, glides, .. }) = row.as_mut()
            && cold
        {
            *glides = levels.map(Glide::at);
        }
        if let Some(Insert::Effect { slot, unit, warm, engage, twin, .. }) = row.as_mut() {
            unit.restart();
            if let Some(twin) = twin.as_deref_mut() {
                twin.unit.restart();
            }
            if cold {
                *warm = Warm::SETTLED;
                engage.reset(!slot.bypass && !quiet && effects);
                if let Some(twin) = twin.as_deref_mut() {
                    twin.warm = Warm::SETTLED;
                    twin.engage.reset(!slot.bypass && !quiet);
                }
            }
        }
    }
}
