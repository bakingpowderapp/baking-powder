use super::{counted, path, presets};
use crate::project::codec::{curve_to_json, lfo_to_json};
use crate::project::{Aim, Curve, Host, LaneLfo, Node, Project, Row, beats, position_to_gain};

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

pub fn duck_refusal(project: &Project, host: Host, row: usize) -> Option<String> {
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
    let Row::Effect(slot @ fx::Slot { params: fx::Params::Sidechain(_), .. }) = entry else {
        let kind = presets::kind_of(entry).unwrap_or_default();
        let arp = if entry.is_midi() { "; write flatten true prints a midi row's arp" } else { "" };
        return Some(format!("{at} is a {kind} row; duck takes a sidechain row, whose DUCK section holds FLATTEN{arp}"));
    };
    if slot.source().is_none() {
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

fn gain_curves(project: &Project, host: Host) -> Vec<(usize, &Curve)> {
    let rows = |at: usize| project.rack(host).get(at).copied();
    project.automation(host).curves.iter().filter(|curve| curve_to_json(curve, &rows).is_some()).enumerate().filter(|(_, curve)| curve.aim == Aim::Gain).collect()
}

fn gain_lfos(project: &Project, host: Host) -> Vec<(usize, &LaneLfo)> {
    let rows = |at: usize| project.rack(host).get(at).copied();
    project.automation(host).lfos.iter().filter(|lfo| lfo_to_json(lfo, &rows).is_some()).enumerate().filter(|(_, lfo)| lfo.aim == Aim::Gain).collect()
}

fn kept_after(held: &[Node], nodes: &[Node]) -> usize {
    (0..held.len().min(nodes.len().saturating_sub(1))).take_while(|&back| held[held.len() - 1 - back] == nodes[nodes.len() - 1 - back]).count()
}

pub fn duck_story(before: &Project, after: &Project, host: Host, row: usize) -> String {
    let (lanes, at) = (owner(host), format!("{}/rack/{row}", owner(host)));
    let bypassed = matches!(before.rack(host).get(row), Some(Row::Effect(slot)) if slot.bypass);
    let left = if bypassed { format!("{at} was bypassed already and stays so, and a lane already holding its print now ducks twice") } else { format!("{at} is bypassed now, its settings kept, so the lane ducks in its place") };
    let lane = format!("the gain lane of {}", named(after, host));
    let printed = gain_curves(after, host).into_iter().find(|(_, curve)| curve.lfo.is_none()).filter(|_| before.automation(host) != after.automation(host));
    let Some((index, curve)) = printed else {
        return format!("{at} never ducks over the song, so nothing was printed and {lane} is as it was; {left}; one undo step");
    };
    let old = gain_curves(before, host);
    let plain = old.iter().find(|(_, curve)| curve.lfo.is_none());
    let kept = kept_after(plain.map_or(&[][..], |(_, curve)| &curve.nodes[..]), &curve.nodes);
    let nodes = &curve.nodes[..curve.nodes.len() - kept];
    let (Some(first), Some(last)) = (nodes.first(), nodes.last()) else {
        return format!("The duck of {at} printed no nodes into {lane}; {left}; one undo step");
    };
    let deepest = nodes.iter().min_by(|a, b| a.travel.total_cmp(&b.travel)).unwrap_or(first);
    let loudest = nodes.iter().max_by(|a, b| a.travel.total_cmp(&b.travel)).unwrap_or(first);
    let level = |node: &Node| decibels(position_to_gain(node.travel));
    let mut story = format!("Printed the duck of {at} into {lane} as {lanes}/curves/{index}: {} from beat {} to {}, between {} and {}, deepest at beat {}", counted(nodes.len(), "node"), beat(first.tick), beat(last.tick), level(deepest), level(loudest), beat(deepest.tick));
    let replaced = match plain {
        Some((was, _)) if kept > 0 => format!(", in place of the nodes up to beat {} of its gain curve, {lanes}/curves/{was} before the print, which keeps its {} after", beat(last.tick), counted(kept, "node")),
        Some((was, held)) => format!(", in place of its gain curve's {}, {lanes}/curves/{was} before the print", counted(held.nodes.len(), "node")),
        None if before.automation(host).wave(&Aim::Gain).is_none() => format!(", each node holding the fader's {} times the duck, as the curve now replaces the fader all song", decibels(before.gain_of(host))),
        None => String::new(),
    };
    story.push_str(&replaced);
    let dropped: Vec<String> = gain_lfos(before, host).into_iter().map(|(was, _)| format!("{lanes}/lfos/{was}")).chain(old.iter().filter(|(_, curve)| curve.lfo.is_some()).map(|(was, _)| format!("{lanes}/curves/{was}"))).collect();
    if !dropped.is_empty() {
        story.push_str(&format!("; dropped, as numbered before the print, the gain LFO and lfoParam curves {}, the print holding what they played up to beat {}", dropped.join(", "), beat(last.tick)));
    }
    format!("{story}; {left}; one undo step")
}
