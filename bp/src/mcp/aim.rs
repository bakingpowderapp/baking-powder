use crate::project::codec::{TRACK_GAIN, Units, curve_to_json, fader_position, inside_of, lfo_to_json};
use crate::flatten::Sent;
use crate::project::{Aim, Curve, Host, LfoField, Project, RACK_ROWS, Row, SEND_COUNT, beats};
use sdk::json::{Json, tidy};
use sdk::schema::items;

const SAMPLED: &str = "path is a knob, gain or send: tracks/T/rack/R/key, returns/N/rack/R/key or master/rack/R/key, a gain, or sendLevels/S";

fn aimed(project: &Project, steps: &[String]) -> Result<(Host, Aim, Units, f64), String> {
    let (host, rest) = match steps {
        [tracks, track, rest @ ..] if tracks == "tracks" => (Host::Track(index_of(track, project.tracks.len()).ok_or_else(|| format!("There is no tracks/{track}: the song has {}", super::counted(project.tracks.len(), "track")))?), rest),
        [returns, send, rest @ ..] if returns == "returns" => (Host::Send(index_of(send, SEND_COUNT).ok_or(SAMPLED)?), rest),
        [master, rest @ ..] if master == "master" => (Host::Master, rest),
        _ => return Err(String::from(SAMPLED)),
    };
    let (aim, units, base) = match rest {
        [gain] if gain == TRACK_GAIN => (Aim::Gain, Units::Gain, fader_position(f64::from(project.gain_of(host)))),
        [levels, send] if levels == "sendLevels" => {
            let (Host::Track(track), Some(send)) = (host, index_of(send, SEND_COUNT)) else {
                return Err(String::from(SAMPLED));
            };
            (Aim::Send(send), Units::Share, f64::from(project.tracks[track].sends[send]))
        }
        [rack, row, key @ ..] if rack == "rack" && !key.is_empty() => {
            let row = index_of(row, RACK_ROWS).ok_or(SAMPLED)?;
            let target = project.rack(host).get(row).ok_or_else(|| format!("The rack has no row {row}"))?;
            let key = dotted(key);
            if let Some(mixed) = target.mix_aim(row).filter(|_| key == target.mix_key()) {
                (mixed, Units::Share, target.mix())
            } else {
                let knob = target.knobs().iter().find(|knob| knob.path == key).ok_or_else(|| format!("{key} is not a key a lane moves; the row's manual lists lanes"))?;
                let travel = target.travel_of(knob.band, knob.name).ok_or(SAMPLED)?;
                (Aim::knob(row, knob.band, knob.name), Units::knob(target, knob), travel)
            }
        }
        _ => return Err(String::from(SAMPLED)),
    };
    Ok((host, aim, units, base))
}

pub(crate) fn sampled(project: &Project, sent: &Sent, steps: &[String], beats: &[f64]) -> Result<Vec<f64>, String> {
    let (host, aim, units, base) = aimed(project, steps)?;
    let automation = project.automation(host);
    let curves = &automation.curves;
    let direct = automation.curve(&aim);
    let lives = aim.fits(project.rack(host));
    let lfo = automation.wave(&aim).filter(|lfo| lfo.audio_rate().is_none() && lives);
    let notes = host.track().map_or_else(Vec::new, |track| sent.heard(project, track, &aim));
    let waved = |beat: f64| lfo.as_ref().map(|lfo| lfo.travel(curves, &notes, beat, project.bpm));
    Ok(beats.iter().map(|&beat| units.value(waved(beat).unwrap_or_else(|| direct.map_or(base, |curve| curve.at(beat))))).collect())
}

pub(super) fn sources(document: &Json, steps: &[String], (from, until): (f64, f64)) -> Result<Vec<(&'static str, Json)>, String> {
    let project = Project::from_json(document).ok_or("The document would not read as a project")?;
    let (host, aim, units, _) = aimed(&project, steps)?;
    let automation = project.automation(host);
    let owner = match host {
        Host::Track(track) => format!("tracks/{track}"),
        Host::Send(send) => format!("returns/{send}"),
        Host::Master => String::from("master"),
    };
    let rows = |row: usize| project.rack(host).get(row).copied();
    let curves: Vec<&Curve> = automation.curves.iter().filter(|curve| curve_to_json(curve, &rows).is_some()).collect();
    let mut lanes = Vec::new();
    for (index, curve) in curves.iter().enumerate().filter(|(_, curve)| curve.aim == aim) {
        let at = format!("{owner}/curves/{index}");
        lanes.push(match curve.lfo {
            Some(field) => source_at(at, vec![("moves", Json::from(field.name()))]),
            None => {
                let heard: Vec<f64> = [from, until].into_iter().chain(curve.nodes.iter().map(|node| beats(node.tick)).filter(|beat| (from..until).contains(beat))).map(|beat| units.value(curve.at(beat))).collect();
                let (min, max) = heard.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), &value| (min.min(value), max.max(value)));
                source_at(at, vec![("nodes", Json::Number(curve.nodes.len() as f64)), ("min", Json::Number(tidy(min))), ("max", Json::Number(tidy(max)))])
            }
        });
    }
    for (index, lfo) in automation.lfos.iter().filter(|lfo| lfo_to_json(lfo, &rows).is_some()).enumerate().filter(|(_, lfo)| lfo.aim == aim) {
        lanes.push(source_at(format!("{owner}/lfos/{index}"), vec![("shape", Json::from(lfo.shape.name())), ("amount", Json::Number(lfo.amount)), ("clock", Json::from(lfo.clock.name()))]));
    }
    let inside = match (host.track(), &aim, project.rack(host).get(aim.row_or_top())) {
        (Some(track), Aim::Knob { row, band, name }, Some(Row::Core(layer))) => inside_of(&layer.patch, band, name).into_iter().map(|(key, source, amount)| source_at(format!("tracks/{track}/rack/{row}/{key}"), vec![("source", Json::from(source)), ("amount", Json::Number(amount))])).collect(),
        _ => Vec::new(),
    };
    Ok([("sources", lanes), ("inside", inside)].into_iter().filter(|(_, list)| !list.is_empty()).map(|(key, list)| (key, Json::Array(list))).collect())
}

pub(super) fn displaced(written: &Json, kept: &Json) -> Vec<(String, String)> {
    let listed = ["tracks", "returns"].into_iter().flat_map(|list| items(Some(written), list).iter().enumerate().map(move |(index, owner)| (format!("{list}/{index}"), owner)));
    let owners = listed.chain(written.get("master").map(|master| (String::from("master"), master)));
    owners.flat_map(|(at, owner)| crowded(&at, owner, super::path::locate(kept, &super::path::steps(&at)))).collect()
}

fn crowded(at: &str, owner: &Json, kept: Option<&Json>) -> Vec<(String, String)> {
    let (curves, lfos) = (items(Some(owner), "curves"), items(Some(owner), "lfos"));
    let mut dropped = Vec::new();
    let mut waves: Vec<String> = Vec::new();
    for (index, lfo) in lfos.iter().enumerate() {
        let Some(lane) = lane_of(lfo).filter(|_| lfo.get("amount").and_then(Json::as_f64).is_some_and(|amount| amount > 0.0)) else {
            continue;
        };
        if waves.contains(&lane) {
            dropped.push((format!("{at}/lfos/{index}"), format!("a second LFO on {lane}; the lane keeps its first")));
        } else {
            waves.push(lane);
        }
    }
    let lfos_lost = dropped.len();
    let laned: Vec<(usize, String, Option<LfoField>)> = curves
        .iter()
        .enumerate()
        .filter_map(|(index, curve)| {
            let field = match curve.get("lfoParam") {
                None => None,
                Some(key) => Some(key.as_str().and_then(LfoField::from_name)?),
            };
            Some((index, lane_of(curve).filter(|_| timed(curve))?, field))
        })
        .collect();
    waves.extend(laned.iter().filter(|(_, _, field)| field.is_some()).map(|(_, lane, _)| lane.clone()));
    let mut laid: Vec<(&String, Option<LfoField>)> = Vec::new();
    for (index, lane, field) in &laned {
        let why = if field.is_none() && waves.contains(lane) {
            format!("a curve on {lane}, whose LFO plays instead")
        } else if laid.contains(&(lane, *field)) {
            format!("a second curve on {lane}{}; the lane keeps its first", field.map_or_else(String::new, |field| format!(" LFO {}", field.name())))
        } else {
            laid.push((lane, *field));
            continue;
        };
        dropped.push((format!("{at}/curves/{index}"), why));
    }
    let held = |key: &str| items(kept, key).len();
    let fits = held("lfos") + lfos_lost <= lfos.len() && held("curves") + dropped.len() - lfos_lost <= curves.len();
    if fits { dropped } else { Vec::new() }
}

fn lane_of(item: &Json) -> Option<String> {
    if let Some(send) = item.get("send").and_then(|send| send.as_index(SEND_COUNT)) {
        return Some(format!("send {send}"));
    }
    let param = item.get("param").and_then(Json::as_str)?;
    match item.get("row") {
        None if param == TRACK_GAIN => Some(String::from(TRACK_GAIN)),
        row => Some(format!("row {} {param}", row?.as_index(RACK_ROWS)?)),
    }
}

fn timed(curve: &Json) -> bool {
    items(Some(curve), "nodes").iter().any(|node| ["beat", "bar"].iter().any(|key| node.get(key).is_some()) && ["value", "valueDb"].iter().any(|key| node.get(key).is_some()))
}

fn source_at(path: String, fields: Vec<(&str, Json)>) -> Json {
    Json::Object(std::iter::once((String::from("path"), Json::String(path))).chain(fields.into_iter().map(|(key, value)| (String::from(key), value))).collect())
}

fn index_of(step: &str, most: usize) -> Option<usize> {
    step.parse().ok().filter(|index| *index < most)
}

pub(super) fn dotted(steps: &[String]) -> String {
    steps.iter().fold(String::new(), |mut path, step| {
        match step.parse::<usize>() {
            Ok(index) => path.push_str(&format!("[{index}]")),
            Err(_) => {
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(step);
            }
        }
        path
    })
}
