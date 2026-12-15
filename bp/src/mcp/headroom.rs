use super::tools::{Host, beats_arg};
use super::{bands, counted, object, path, write};
use crate::project::codec::{curve_from_json, curve_to_json, lfo_from_json, lfo_to_json};
use crate::project::{self, Aim, Automation, Curve, LaneLfo, LfoField, Node, Project, Row, TOP_DB, UNITY_POSITION, bowed, chained};
use sdk::json::{self, Json, single};
use sdk::schema::items;

const MOST_RENDERS: usize = 5;
const MARGIN_DB: f64 = 0.01;
const LANDED_DB: f64 = 0.2;
const LEAST_SLOPE: f64 = 0.25;
const LOWEST_CEILING_DB: f64 = -60.0;
const UNITY: f64 = UNITY_POSITION as f64;
const TOP: f64 = TOP_DB as f64;
const PROBES: usize = 64;
const EVEN_DB: f64 = 0.005;

#[derive(Clone, Copy)]
pub struct Level {
    pub lowered: f64,
    pub peak: f64,
    pub between: f64,
}

#[derive(Clone, Copy)]
struct Drop {
    db: f64,
    fader: bool,
}

impl Drop {
    fn factor(self) -> f64 {
        10f64.powf(-self.db / 20.0)
    }

    fn knee(self) -> f64 {
        if self.fader { UNITY } else { 1.0 }
    }

    fn step(self) -> f64 {
        self.db * (1.0 - UNITY) / TOP
    }

    fn lifted(position: f64) -> f64 {
        (position - UNITY) / (1.0 - UNITY) * TOP
    }

    fn lowered(self, position: f64) -> f64 {
        if position <= self.knee() {
            position * self.factor()
        } else if position - self.step() >= UNITY {
            position - self.step()
        } else {
            UNITY * 10f64.powf((Drop::lifted(position) - self.db) / 20.0)
        }
    }

    fn level_db(self, position: f64) -> f64 {
        if self.fader && position > UNITY { Drop::lifted(position) } else { 20.0 * (position / self.knee()).log10() }
    }

    fn even(self, low: f64, high: f64) -> bool {
        low == high || high <= self.knee() || (self.fader && low - self.step() >= UNITY)
    }

    fn strayed(self, was: &[Node], now: &[Node]) -> f64 {
        let ends = |nodes: &[Node]| (f64::from(nodes[0].travel), f64::from(nodes[1].travel));
        let ((from, to), (lower_from, lower_to), bend) = (ends(was), ends(now), was[0].bend);
        if self.even(from.min(to), from.max(to)) {
            return 0.0;
        }
        let off = |t: f64| (self.level_db(bowed(lower_from, lower_to, bend, t)) - self.level_db(bowed(from, to, bend, t)) + self.db).abs();
        (1..PROBES).map(|probe| off(probe as f64 / PROBES as f64)).fold(0.0, f64::max)
    }

    fn curve(self, curve: &Curve) -> (Curve, f64) {
        let nodes: Vec<Node> = curve.nodes.iter().map(|node| Node { travel: self.lowered(f64::from(node.travel)) as f32, ..*node }).collect();
        let off = curve.nodes.windows(2).zip(nodes.windows(2)).map(|(was, now)| self.strayed(was, now)).fold(0.0, f64::max);
        (Curve { nodes, ..curve.clone() }, off)
    }
}

#[derive(Default)]
struct Lowering {
    edits: Vec<Json>,
    faders: Vec<String>,
    sends: Vec<String>,
    sent: usize,
    lanes: Vec<String>,
    near: Vec<String>,
    floored: Vec<String>,
    moved: Vec<usize>,
    rows: Vec<String>,
    unheard: Vec<String>,
}

impl Lowering {
    fn eased(&mut self, at: String, level: f32, factor: f64) -> String {
        let (was, now) = (single(level), single((f64::from(level) * factor) as f32));
        self.edits.push(valued(at, Json::Number(now)));
        format!("{} → {}", rounded(was, 4), rounded(now, 4))
    }

    fn lanes(&mut self, track: &Json, at: &str, member: bool, db: f64) -> Option<bool> {
        let aimed = |aim: &Aim| if member { matches!(aim, Aim::Send(_)) } else { *aim == Aim::Gain };
        let written = items(Some(track), "curves");
        let curves: Vec<(usize, Curve)> = written.iter().enumerate().filter_map(|(index, curve)| Some((index, curve_from_json(curve, &|_| None)?))).filter(|(_, curve)| aimed(&curve.aim)).collect();
        let lfos: Vec<(usize, LaneLfo)> = items(Some(track), "lfos").iter().enumerate().filter_map(|(index, lfo)| Some((index, lfo_from_json(lfo, &|_| None)?))).filter(|(_, lfo)| aimed(&lfo.aim)).collect();
        let mut aims: Vec<&Aim> = Vec::new();
        for aim in curves.iter().map(|(_, curve)| &curve.aim).chain(lfos.iter().map(|(_, lfo)| &lfo.aim)) {
            if !aims.contains(&aim) {
                aims.push(aim);
            }
        }
        let mut fresh = written.len();
        let before = self.edits.len();
        for aim in aims {
            let drop = Drop { db, fader: *aim == Aim::Gain };
            let of = |field: Option<LfoField>| curves.iter().find(|(_, curve)| curve.aim == *aim && curve.lfo == field);
            let wave = lfos.iter().find(|(_, lfo)| lfo.aim == *aim);
            let (centre, amount) = (of(Some(LfoField::Center)), of(Some(LfoField::Amount)));
            if wave.is_none() && centre.is_none() && amount.is_none() && of(Some(LfoField::Phase)).is_none() {
                if let Some((index, curve)) = of(None) {
                    let (lane, (lower, off)) = (format!("{at}/curves/{index}"), drop.curve(curve));
                    self.edits.push(valued(lane.clone(), curve_to_json(&lower, &|_| None)?));
                    if off < EVEN_DB {
                        self.lanes.push(lane);
                    } else {
                        self.near.push(format!("{lane}, up to {} dB off between nodes", rounded(off, 2)));
                    }
                }
                continue;
            }
            let blank = LaneLfo::blank(aim.clone());
            let knobs = wave.map_or(&blank, |(_, lfo)| lfo);
            let reach = |curve: Option<&(usize, Curve)>, knob: f64| match curve {
                Some((_, curve)) => curve.nodes.iter().map(|node| f64::from(node.travel)).fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), travel| (low.min(travel), high.max(travel))),
                None => (knob, knob),
            };
            let ((low, high), (_, most)) = (reach(centre, knobs.centre), reach(amount, knobs.amount));
            let (floor, top) = (low - most / 2.0, high + most / 2.0);
            let scaled = top <= drop.knee();
            let even = scaled || (drop.fader && floor - drop.step() >= UNITY && top <= 1.0);
            let swing = if drop.fader && !scaled && low - drop.step() >= UNITY { 1.0 } else { drop.factor() };
            let mut lane = None;
            if let Some((index, lfo)) = wave {
                let lower = LaneLfo { centre: drop.lowered(lfo.centre).clamp(0.0, 1.0), amount: lfo.amount * swing, ..lfo.clone() };
                lane = Some(format!("{at}/lfos/{index}"));
                self.edits.push(valued(format!("{at}/lfos/{index}"), lfo_to_json(&lower, &|_| None)?));
            }
            let held = Curve { aim: aim.clone(), lfo: Some(LfoField::Center), steps: 0, nodes: vec![Node { tick: 0, travel: blank.centre as f32, bend: 0.0 }] };
            let centred = match (centre, wave) {
                (Some((index, curve)), _) => Some((*index, curve)),
                (None, None) => {
                    fresh += 1;
                    Some((fresh - 1, &held))
                }
                (None, Some(_)) => None,
            };
            if let Some((index, curve)) = centred {
                lane.get_or_insert(format!("{at}/curves/{index}"));
                self.edits.push(valued(format!("{at}/curves/{index}"), curve_to_json(&drop.curve(curve).0, &|_| None)?));
            }
            if let Some((index, curve)) = amount.filter(|_| swing != 1.0) {
                let nodes = curve.nodes.iter().map(|node| Node { travel: (f64::from(node.travel) * swing) as f32, ..*node }).collect();
                self.edits.push(valued(format!("{at}/curves/{index}"), curve_to_json(&Curve { nodes, ..curve.clone() }, &|_| None)?));
            }
            let lane = lane?;
            if even {
                self.lanes.push(lane);
            } else {
                self.near.push(format!("{lane}, an LFO {}", if top > 1.0 { "held at the top of its travel" } else { "swinging across unity" }));
            }
        }
        Some(self.edits.len() > before)
    }
}

fn valued(at: String, value: Json) -> Json {
    object(vec![("path", Json::String(at)), ("value", value)])
}

fn rounded(value: f64, places: i32) -> String {
    let scale = 10f64.powi(places);
    json::number((value * scale).round() / scale)
}

fn stepped(db: f64) -> f64 {
    ((db + MARGIN_DB) * 10.0).ceil() / 10.0
}

pub fn staging(args: &Json) -> Result<(Option<(f64, f64)>, f64), String> {
    let span = beats_arg(args, "fromBeat and untilBeat go together, untilBeat after fromBeat; or leave both out")?;
    let ceiling = match args.get("ceilingDb").filter(|ceiling| !matches!(ceiling, Json::Null)) {
        None => 0.0,
        Some(ceiling) => ceiling.as_f64().filter(|db| (LOWEST_CEILING_DB..=0.0).contains(db)).ok_or_else(|| format!("ceilingDb is a true peak from {LOWEST_CEILING_DB} to 0 dB, 0 being full scale"))?,
    };
    Ok((span, ceiling))
}

pub fn next_lowering(levels: &[Level], ceiling: f64) -> Option<f64> {
    let &Level { lowered, between, .. } = levels.last()?;
    let over = between - ceiling;
    let landed = over <= 0.0 && (lowered == 0.0 || over >= -LANDED_DB);
    if landed || levels.len() >= MOST_RENDERS {
        return None;
    }
    let slope = match levels.len().checked_sub(2).map(|earlier| levels[earlier]) {
        Some(earlier) if earlier.lowered != lowered => ((earlier.between - between) / (lowered - earlier.lowered)).clamp(LEAST_SLOPE, 1.0 / LEAST_SLOPE),
        _ => 1.0,
    };
    let aimed = stepped(lowered + over / slope).max(stepped(0.0));
    levels.iter().all(|tried| tried.lowered != aimed).then_some(aimed)
}

fn chosen(levels: &[Level], ceiling: f64) -> Option<Level> {
    let heard = |level: &Level| (level.between * 10.0).round();
    let under = levels.iter().filter(|level| level.between <= ceiling).min_by(|a, b| a.lowered.total_cmp(&b.lowered));
    under.or_else(|| levels.iter().min_by(|a, b| heard(a).total_cmp(&heard(b)).then(a.lowered.total_cmp(&b.lowered)))).copied()
}

fn aims(lanes: &Automation) -> impl Iterator<Item = &Aim> {
    lanes.curves.iter().map(|curve| &curve.aim).chain(lanes.lfos.iter().map(|lfo| &lfo.aim))
}

fn answering(project: &Project, moved: &[usize]) -> (Vec<String>, Vec<String>) {
    let fed = |send: usize| project.tracks.iter().any(|track| track.sends[send] > 0.0 || aims(&track.automation).any(|aim| *aim == Aim::Send(send)));
    let (mut rows, mut unheard) = (Vec::new(), Vec::new());
    for host in project.hosts() {
        let (at, quieter) = match host {
            project::Host::Track(track) => (format!("tracks/{track}"), false),
            project::Host::Send(send) => (format!("returns/{send}"), fed(send)),
            project::Host::Master => (String::from("master"), true),
        };
        let rack = project.rack(host);
        let silent = bands::unheard(project, host);
        for (row, entry) in rack.iter().enumerate() {
            let Row::Effect(slot) = entry else {
                continue;
            };
            let lanes = project.automation(host);
            let steady = !aims(lanes).any(|aim| matches!(aim, Aim::Knob { row: aimed, .. } if *aimed == row));
            let mixed = slot.wet > 0.0 || aims(lanes).any(|aim| *aim == Aim::Wet(row));
            let reacts = mixed.then(|| slot.reacts(steady));
            let key = slot.source().filter(|(source, pre)| reacts.is_some_and(|reacts| reacts.signal) && !pre && moved.contains(source));
            if !(reacts.is_some_and(|reacts| reacts.input) && quieter) && key.is_none() {
                continue;
            }
            let mut line = format!("{at}/rack/{row} {}", slot.kind().name());
            if let Some((head, band)) = chained(rack, row) {
                line.push_str(&format!(", in {at}/rack/{head}/bands/{band}"));
            }
            if slot.limiting() {
                line.push_str(", limiting");
            }
            if let Some((source, _)) = key {
                line.push_str(&format!(", keyed after tracks/{source}'s fader"));
            }
            match &silent[row] {
                Some(why) => unheard.push(format!("{line}: {why}")),
                None => rows.push(line),
            }
        }
    }
    (rows, unheard)
}

fn lowering(document: &Json, db: f64) -> Option<Lowering> {
    let project = Project::from_json(document)?;
    let factor = 10f64.powf(-db / 20.0);
    let mut out = Lowering::default();
    for (index, (track, owner)) in items(Some(document), "tracks").iter().zip(&project.tracks).enumerate() {
        let at = format!("tracks/{index}");
        let member = project.group_of(index).is_some();
        if member {
            let moved: Vec<String> = owner.sends.iter().enumerate().filter(|(_, level)| **level > 0.0).map(|(send, level)| format!("{send}: {}", out.eased(format!("{at}/sendLevels/{send}"), *level, factor))).collect();
            if !moved.is_empty() {
                out.sent += moved.len();
                out.sends.push(format!("{at} {} sendLevels {}", owner.name, moved.join(", ")));
            }
        } else if owner.gain > 0.0 {
            let moved = out.eased(format!("{at}/gain"), owner.gain, factor);
            out.faders.push(format!("{at} {} {moved}", owner.name));
        } else {
            out.floored.push(format!("{at} {}", owner.name));
        }
        let laned = out.lanes(track, &at, member, db)?;
        if !member && (owner.gain > 0.0 || laned) {
            out.moved.push(index);
        }
    }
    (out.rows, out.unheard) = answering(&project, &out.moved);
    Some(out)
}

pub fn lowered(document: &Json, db: f64) -> Option<Project> {
    let lowering = lowering(document, db).filter(|lowering| !lowering.edits.is_empty())?;
    let mut next = document.clone();
    for edit in &lowering.edits {
        path::place(&mut next, &path::steps(edit.get("path")?.as_str()?), edit.get("value")?.clone()).ok()?;
    }
    Project::from_json(&next)
}

pub fn staged(host: &mut dyn Host, levels: &[Level], span: (f64, f64), ceiling: f64, soloed: Option<String>) -> Result<String, String> {
    let (Some(&before), Some(after)) = (levels.first(), chosen(levels, ceiling)) else {
        return Err(String::from("The render stopped before it ended"));
    };
    let read = format!("true peak {} dB, sample peak {} dB, before its clamp over beats {} to {}", rounded(before.between, 2), rounded(before.peak, 2), json::number(span.0), json::number(span.1));
    let against = format!("the ceiling of {} dB true peak", json::number(ceiling));
    let renders = counted(levels.len(), "render");
    let tried = levels.iter().map(|level| level.lowered).fold(0.0, f64::max);
    let soloed = soloed.map_or_else(String::new, |soloed| format!("\n{soloed}"));
    if before.between <= ceiling {
        return Ok(format!("Nothing lowered: the master reads {read}, at or under {against}, so every fader stays as it was{soloed}"));
    }
    if tried <= 0.0 {
        return Ok(format!("Nothing lowered: the master reads {read}, over {against}, yet every fader feeding it sits at 0, its floor, so none can come down{soloed}"));
    }
    if after.lowered <= 0.0 {
        return Ok(format!("Nothing lowered: the master reads {read}, over {against}, and taking up to {} dB off the faders feeding it brought that true peak no lower in {renders}, so what makes that level sits after the faders, in a return's or the master's rack or the master's own fader, and every fader stays as it was{soloed}", rounded(tried, 1)));
    }
    let Lowering { edits, faders, sends, sent, lanes, near, floored, rows, unheard, .. } = lowering(&host.document(), after.lowered).ok_or("The document would not read as a project")?;
    let moved: Vec<String> = [(faders.len(), "fader"), (sent, "send"), (lanes.len() + near.len(), "lane")].into_iter().filter(|(count, _)| *count > 0).map(|(count, noun)| counted(count, noun)).collect();
    let edit = write::written(host, &object(vec![("edits", Json::Array(edits))]))?;
    let taken = rounded(after.lowered, 1);
    let mut out = format!("Took {taken} dB off {}: master true peak {} → {} dB, sample peak {} → {} dB, before its clamp over beats {} to {}, against {against}; {renders}, the first to measure and {} to correct", moved.join(", "), rounded(before.between, 2), rounded(after.between, 2), rounded(before.peak, 2), rounded(after.peak, 2), json::number(span.0), json::number(span.1), levels.len() - 1);
    if after.between > ceiling {
        out.push_str(&format!("; still {} dB over the ceiling when it stopped, so a return's or the master's rack, or the master's own fader, holds that peak up", rounded(after.between - ceiling, 2)));
    } else if after.between < ceiling - LANDED_DB {
        out.push_str(&format!("; {} dB under the ceiling, as near as those renders came", rounded(ceiling - after.between, 2)));
    }
    out.push_str(&soloed);
    match (rows.len(), near.is_empty()) {
        (0, true) => out.push_str("\nBalance unchanged: no heard row that answers to level sits after a moved fader or takes its signal there"),
        (0, false) => out.push_str("\nBalance unchanged but for the lanes named below: no heard row that answers to level sits after a moved fader or takes its signal there"),
        (count, _) => write::listed(&mut out, &format!("Balance may have shifted through {}, which answer to level and now hear {taken} dB less:", counted(count, "row")), &rows),
    }
    write::listed(&mut out, "Rows in a parallel row's band that answer to level but go unheard, so the balance passes over them:", &unheard);
    write::listed(&mut out, "Faders, gain before → after:", &faders);
    write::listed(&mut out, "Group members' sends, level before → after:", &sends);
    write::listed(&mut out, "Gain and send lanes, lowered evenly at every beat:", &lanes);
    write::listed(&mut out, "Lanes lowered evenly at their nodes and centers only, uneven between, a fader's travel running by level under unity and by dB over it:", &near);
    write::listed(&mut out, "At 0, a fader's floor, so left there:", &floored);
    out.push_str("\nKept as they were: group members' faders, carried by their group's; returns, fed after the faders; the master's fader\n");
    out.push_str(&edit);
    Ok(out)
}
