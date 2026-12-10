use super::tools::{Host, beats_arg};
use super::{counted, notes, object, path, write};
use crate::project::Project;
use crate::project::codec::TRACK_GAIN;
use sdk::json::{self, Json, single};
use sdk::schema::items;

pub type Level = (f64, f64);

const MOST_RENDERS: usize = 5;
const MARGIN_DB: f64 = 0.01;
const LANDED_DB: f64 = 0.2;
const LEAST_SLOPE: f64 = 0.25;
const LOWEST_CEILING_DB: f64 = -60.0;
const PHASE: &str = "startPhase";

#[derive(Default)]
struct Lowering {
    edits: Vec<Json>,
    faders: Vec<String>,
    sends: Vec<String>,
    sent: usize,
    lanes: Vec<String>,
    floored: Vec<String>,
}

impl Lowering {
    fn eased(&mut self, at: String, level: f32, factor: f64) -> String {
        let (was, now) = (single(level), single((f64::from(level) * factor) as f32));
        self.edits.push(valued(at, Json::Number(now)));
        format!("{} → {}", rounded(was, 4), rounded(now, 4))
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
        Some(ceiling) => ceiling.as_f64().filter(|db| (LOWEST_CEILING_DB..=0.0).contains(db)).ok_or_else(|| format!("ceilingDb is a level from {LOWEST_CEILING_DB} to 0 dB, 0 being full scale"))?,
    };
    Ok((span, ceiling))
}

pub fn next_lowering(levels: &[Level], ceiling: f64) -> Option<f64> {
    let &(lowered, peak) = levels.last()?;
    let over = peak - ceiling;
    let landed = over <= 0.0 && (lowered == 0.0 || over >= -LANDED_DB);
    if landed || levels.len() >= MOST_RENDERS {
        return None;
    }
    let slope = match levels.len().checked_sub(2).map(|earlier| levels[earlier]) {
        Some((earlier, louder)) if earlier != lowered => ((louder - peak) / (lowered - earlier)).clamp(LEAST_SLOPE, 1.0 / LEAST_SLOPE),
        _ => 1.0,
    };
    let aimed = stepped(lowered + over / slope).max(stepped(0.0));
    levels.iter().all(|&(tried, _)| tried != aimed).then_some(aimed)
}

fn chosen(levels: &[Level], ceiling: f64) -> Option<Level> {
    let heard = |peak: f64| (peak * 10.0).round();
    let under = levels.iter().filter(|(_, peak)| *peak <= ceiling).min_by(|a, b| a.0.total_cmp(&b.0));
    under.or_else(|| levels.iter().min_by(|a, b| heard(a.1).total_cmp(&heard(b.1)).then(a.0.total_cmp(&b.0)))).copied()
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
        let aimed = |lane: &Json| if member { lane.get("send").is_some() } else { lane.get("row").is_none() && lane.get("param").and_then(Json::as_str) == Some(TRACK_GAIN) };
        for (lane, curve) in items(Some(track), "curves").iter().enumerate().filter(|(_, curve)| aimed(curve) && curve.get("lfoParam").and_then(Json::as_str) != Some(PHASE)) {
            let lane = format!("{at}/curves/{lane}");
            if let Ok((scaled, _)) = notes::scaled(curve, &Json::Number(factor), &lane, &notes::Filter::default()) {
                out.edits.push(valued(lane.clone(), scaled));
                out.lanes.push(lane);
            }
        }
        for (lane, lfo) in items(Some(track), "lfos").iter().enumerate().filter(|(_, lfo)| aimed(lfo)) {
            let lane = format!("{at}/lfos/{lane}");
            for key in ["center", "amount"] {
                if let Some(value) = lfo.get(key).and_then(Json::as_f64) {
                    out.edits.push(valued(format!("{lane}/{key}"), Json::Number(value * factor)));
                }
            }
            out.lanes.push(lane);
        }
    }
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

pub fn staged(host: &mut dyn Host, levels: &[Level], span: (f64, f64), ceiling: f64) -> Result<String, String> {
    let (Some(&(_, before)), Some((lowered, after))) = (levels.first(), chosen(levels, ceiling)) else {
        return Err(String::from("The render stopped before it ended"));
    };
    let heard = format!("over beats {} to {}, ceiling {} dB", json::number(span.0), json::number(span.1), json::number(ceiling));
    let renders = counted(levels.len(), "render");
    let tried = levels.iter().map(|level| level.0).fold(0.0, f64::max);
    if before <= ceiling {
        return Ok(format!("Nothing lowered: the master's peak before its clamp is {} dB {heard}, so nothing is over and every fader stays as it was", rounded(before, 2)));
    }
    if tried <= 0.0 {
        return Ok(format!("Nothing lowered: the master's peak before its clamp is {} dB {heard}, yet every fader feeding it sits at 0, its floor, so none can come down", rounded(before, 2)));
    }
    if lowered <= 0.0 {
        return Ok(format!("Nothing lowered: the master's peak before its clamp is {} dB {heard}, and taking up to {} dB off the faders feeding it brought that peak no lower in {renders}, so what makes that level sits after the faders, in a return's or the master's rack or the master's own fader, and every fader stays as it was", rounded(before, 2), rounded(tried, 1)));
    }
    let Lowering { edits, faders, sends, sent, lanes, floored } = lowering(&host.document(), lowered).ok_or("The document would not read as a project")?;
    let moved: Vec<String> = [(faders.len(), "fader"), (sent, "send"), (lanes.len(), "lane")].into_iter().filter(|(count, _)| *count > 0).map(|(count, noun)| counted(count, noun)).collect();
    let edit = write::written(host, &object(vec![("edits", Json::Array(edits))]))?;
    let mut out = format!("Took {} dB off {}: master peak before its clamp {} → {} dB {heard}, {renders}", rounded(lowered, 1), moved.join(", "), rounded(before, 2), rounded(after, 2));
    if after > ceiling {
        out.push_str(&format!("; still {} dB over the ceiling when it stopped, so a return's or the master's rack, or the master's own fader, holds that peak up", rounded(after - ceiling, 2)));
    } else if after < ceiling - LANDED_DB {
        out.push_str(&format!("; {} dB under the ceiling, as near as those renders came", rounded(ceiling - after, 2)));
    }
    write::listed(&mut out, "Faders, gain before → after:", &faders);
    write::listed(&mut out, "Group members' sends, level before → after:", &sends);
    write::listed(&mut out, "Gain and send lanes, scaled alike:", &lanes);
    write::listed(&mut out, "At 0, a fader's floor, so left there:", &floored);
    out.push_str("\nKept as they were: group members' faders, carried by their group's; returns, fed after the faders; the master's fader\n");
    out.push_str(&edit);
    Ok(out)
}
