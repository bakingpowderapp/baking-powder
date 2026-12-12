use super::{counted, path, presets};
use crate::project::codec::{curve_to_json, lfo_to_json};
use crate::project::{Aim, Curve, Host, LaneLfo, Node, Project, Row, beats, chained, duck_lane, position_to_gain};
use fx::params::Parallel;

pub(super) fn duck_row(at: &str) -> Option<(Host, usize)> {
    presets::host_of(&path::steps(at.trim()))
}

fn owner(host: Host) -> String {
    match host {
        Host::Track(track) => format!("tracks/{track}"),
        Host::Send(send) => format!("returns/{send}"),
        Host::Master => String::from("master"),
    }
}

fn named(project: &Project, host: Host) -> String {
    match host {
        Host::Track(track) => format!("tracks/{track} {}", project.tracks[track].name),
        Host::Send(_) | Host::Master => owner(host),
    }
}

pub fn duck_refusal(project: &Project, host: Host, row: usize, signal: impl Fn(&Row) -> Option<bool>) -> Option<String> {
    if let Host::Track(track) = host
        && track >= project.tracks.len()
    {
        return Some(format!("There is no tracks/{track}: the song has {}", counted(project.tracks.len(), "track")));
    }
    let at = format!("{}/rack/{row}", owner(host));
    let rack = project.rack(host);
    let Some(entry) = rack.get(row) else {
        return Some(format!("No row at {at}: the rack has {}", counted(rack.len(), "row")));
    };
    let Some(signalled) = signal(entry) else {
        let kind = presets::kind_of(entry).unwrap_or_default();
        let arp = if entry.is_midi() { "; write flatten true prints a midi row's arp" } else { "" };
        return Some(format!("{at} is a {kind} row; duck takes a sidechain row, whose DUCK section holds FLATTEN{arp}"));
    };
    if !signalled {
        return Some(format!("{at} takes its signal from no track, so it ducks nothing and its face shows no FLATTEN; write its sourceTrack first"));
    }
    if project.lock {
        return Some(String::from("The song's lanes are locked, automationLock true, so the app answers FLATTEN with LANES LOCKED"));
    }
    (project.end() <= 0).then(|| String::from("The song holds no clips, so there is no duck to print"))
}

fn beat(tick: i32) -> f64 {
    (beats(tick) * 1000.0).round() / 1000.0
}

fn decibels(gain: f32) -> String {
    let db = 20.0 * gain.log10();
    if gain <= 0.0 { String::from("silence") } else if db.abs() < 0.05 { String::from("0.0 dB") } else { format!("{db:.1} dB") }
}

fn lane_curves<'a>(project: &'a Project, host: Host, aim: &Aim) -> Vec<(usize, &'a Curve)> {
    let rows = |at: usize| project.rack(host).get(at).copied();
    project.automation(host).curves.iter().filter(|curve| curve_to_json(curve, &rows).is_some()).enumerate().filter(|(_, curve)| curve.aim == *aim).collect()
}

fn lane_lfos<'a>(project: &'a Project, host: Host, aim: &Aim) -> Vec<(usize, &'a LaneLfo)> {
    let rows = |at: usize| project.rack(host).get(at).copied();
    project.automation(host).lfos.iter().filter(|lfo| lfo_to_json(lfo, &rows).is_some()).enumerate().filter(|(_, lfo)| lfo.aim == *aim).collect()
}

struct Target {
    lane: String,
    curve: String,
    rest: String,
    holds: &'static str,
    banded: Option<(usize, usize)>,
}

impl Target {
    fn of(project: &Project, host: Host, row: usize) -> Target {
        let Some((head, band)) = chained(project.rack(host), row) else {
            return Target { lane: format!("the gain lane of {}", named(project, host)), curve: String::from("gain"), rest: format!("the fader's {}", decibels(project.gain_of(host))), holds: "fader", banded: None };
        };
        let param = &Parallel::BAND_LEVEL[band];
        let level = project.rack(host).get(head).and_then(Row::parallel).map_or(1.0, |parallel| parallel.bands[band].stage.level);
        let curve = format!("{} {}", param.band, param.name);
        Target { lane: format!("the {curve} lane of the parallel row {}/rack/{head}", owner(host)), curve, rest: format!("the band's level of {}", decibels(level as f32)), holds: "level", banded: Some((head, band)) }
    }

    fn gain(&self, travel: f32) -> f32 {
        if self.banded.is_some() { travel } else { position_to_gain(travel) }
    }
}

fn mixed(project: &Project, host: Host, (head, band): (usize, usize)) -> Option<String> {
    let rack = project.rack(host);
    let (Row::Effect(slot), Some(parallel)) = (rack.get(head)?, rack.get(head).and_then(Row::parallel)) else {
        return None;
    };
    let wet = &Parallel::LEVELS[band].wet;
    let lanes = project.automation(host);
    let laned = |aim: &Aim| lanes.curves.iter().map(|curve| &curve.aim).chain(lanes.lfos.iter().map(|lfo| &lfo.aim)).any(|held| held == aim);
    let moved = laned(&Aim::Wet(head)) || laned(&Aim::knob(head, wet.band, wet.name));
    let share = slot.wet * parallel.bands[band].wet;
    if share >= 1.0 && !moved {
        return None;
    }
    let set = format!("{}%", (share * 100.0).round());
    let at = if moved { format!("the share its lanes give, {set} as set") } else { set };
    Some(format!("; the band mixes its chain in at {at}, the parallel row's wet times the band's wet, so each node takes the duck only at that share, as the rest of the band passed the row unducked"))
}

fn kept_after(held: &[Node], nodes: &[Node]) -> usize {
    (0..held.len().min(nodes.len().saturating_sub(1))).take_while(|&back| held[held.len() - 1 - back] == nodes[nodes.len() - 1 - back]).count()
}

fn whole(host: Host) -> &'static str {
    match host {
        Host::Track(_) => "track",
        Host::Send(_) => "return",
        Host::Master => "master",
    }
}

pub fn duck_story(before: &Project, after: &Project, host: Host, row: usize) -> String {
    let lanes = owner(host);
    let (aim, target) = (duck_lane(before.rack(host), row), Target::of(before, host, row));
    let place = format!("{lanes}/rack/{row}");
    let at = match target.banded {
        Some((head, band)) => format!("{place}, in {lanes}/rack/{head}/bands/{band},"),
        None => place.clone(),
    };
    let bypassed = matches!(before.rack(host).get(row), Some(Row::Effect(slot)) if slot.bypass);
    let left = if bypassed { format!("{place} was bypassed already and stays so, and a lane already holding its print now ducks twice") } else { format!("{place} is bypassed now, its settings kept, so the lane ducks in its place") };
    let lane = &target.lane;
    let printed = lane_curves(after, host, &aim).into_iter().find(|(_, curve)| curve.lfo.is_none()).filter(|_| before.automation(host) != after.automation(host));
    let Some((index, curve)) = printed else {
        let what = if target.banded.is_some() { " its band" } else { "" };
        return format!("{at} never ducks{what} over the song, so nothing was printed and {lane} is as it was; {left}; one undo step");
    };
    let old = lane_curves(before, host, &aim);
    let plain = old.iter().find(|(_, curve)| curve.lfo.is_none());
    let kept = kept_after(plain.map_or(&[][..], |(_, curve)| &curve.nodes[..]), &curve.nodes);
    let nodes = &curve.nodes[..curve.nodes.len() - kept];
    let (Some(first), Some(last)) = (nodes.first(), nodes.last()) else {
        return format!("The duck of {at} printed no nodes into {lane}; {left}; one undo step");
    };
    let deepest = nodes.iter().min_by(|a, b| a.travel.total_cmp(&b.travel)).unwrap_or(first);
    let loudest = nodes.iter().max_by(|a, b| a.travel.total_cmp(&b.travel)).unwrap_or(first);
    let level = |node: &Node| decibels(target.gain(node.travel));
    let (noun, holds) = (&target.curve, target.holds);
    let mut story = format!("Printed the duck of {at} into {lane} as {lanes}/curves/{index}: {} from beat {} to {}, between {} and {}, deepest at beat {}", counted(nodes.len(), "node"), beat(first.tick), beat(last.tick), level(deepest), level(loudest), beat(deepest.tick));
    let replaced = match plain {
        Some((was, _)) if kept > 0 => format!(", in place of the nodes up to beat {} of its {noun} curve, {lanes}/curves/{was} before the print, which keeps its {} after", beat(last.tick), counted(kept, "node")),
        Some((was, held)) => format!(", in place of its {noun} curve's {}, {lanes}/curves/{was} before the print", counted(held.nodes.len(), "node")),
        None if before.automation(host).wave(&aim).is_none() => format!(", each node holding {} times the duck, as the curve now replaces the {holds} all song", target.rest),
        None => String::new(),
    };
    story.push_str(&replaced);
    if let Some((head, band)) = target.banded {
        story.push_str(&mixed(before, host, (head, band)).unwrap_or_default());
        story.push_str(&format!("; that lane is param bands[{band}].level of {lanes}/rack/{head}, so the duck lands on {lanes}/rack/{head}/bands/{band} alone and not the whole {}", whole(host)));
    }
    let dropped: Vec<String> = lane_lfos(before, host, &aim).into_iter().map(|(was, _)| format!("{lanes}/lfos/{was}")).chain(old.iter().filter(|(_, curve)| curve.lfo.is_some()).map(|(was, _)| format!("{lanes}/curves/{was}"))).collect();
    if !dropped.is_empty() {
        story.push_str(&format!("; dropped, as numbered before the print, the {noun} LFO and lfoParam curves {}, the print holding what they played up to beat {}", dropped.join(", "), beat(last.tick)));
    }
    format!("{story}; {left}; one undo step")
}
