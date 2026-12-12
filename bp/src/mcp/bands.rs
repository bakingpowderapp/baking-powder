use super::arrange::{aimed, listed, owned, rack_of, renumbering, reshuffled};
use super::write::{Edit, Shift};
use super::{counted, path, presets};
use crate::project::{Automation, CHAINS, Project, Row, band_rows, chained, group};
use sdk::json::Json;

pub(super) const IN_BANDS: &str = "a band runs effects alone, no midi, Core, bus or parallel row";
const ROWS: &str = "rows";
const BANDS: &str = "bands";

pub(super) fn band_path(steps: &[String]) -> Option<(&[String], usize)> {
    match steps {
        [row @ .., bands, band] if bands == BANDS && presets::host_of(row).is_some() => Some((row, band.parse().ok()?)),
        _ => None,
    }
}

pub(super) fn spot(rack: &[Row], list: &str, row: usize) -> String {
    match chained(rack, row) {
        Some((head, band)) => format!("{list}/{row}, in {list}/{head}/bands/{band}"),
        None => format!("{list}/{row}"),
    }
}

pub(super) fn named(rack: &[Row], row: usize) -> String {
    let kind = rack.get(row).and_then(presets::kind_of).unwrap_or_default();
    match rack.get(row).and_then(Row::chains).map(|_| group(rack, row).len() - 1) {
        Some(0) => format!("the {kind} row with its bands empty"),
        Some(chain) => format!("the {kind} row with its chain of {}", counted(chain, "row")),
        None => format!("the {kind} row"),
    }
}

pub(super) fn chain_said(rack: &[Row], row: usize) -> Option<String> {
    match rack.get(row).and_then(Row::chains).map(|_| group(rack, row).len() - 1)? {
        0 => Some(String::from("its bands empty")),
        chain => Some(format!("its chain of {} right after it", counted(chain, "row"))),
    }
}

fn by(rows: usize) -> String {
    if rows == 1 { String::from("one") } else { rows.to_string() }
}

pub(super) fn moved_by(map: &[Option<usize>], moving: &[usize], word: &str) -> Option<String> {
    let mut shifted: Vec<(bool, usize, usize)> = Vec::new();
    for (old, new) in map.iter().enumerate() {
        let Some(new) = *new else {
            continue;
        };
        if new == old || moving.contains(&old) {
            continue;
        }
        let (up, rows) = (new < old, new.abs_diff(old));
        match shifted.iter_mut().find(|(was_up, was, _)| *was_up == up && *was == rows) {
            Some((.., count)) => *count += 1,
            None => shifted.push((up, rows, 1)),
        }
    }
    let said: Vec<String> = shifted.into_iter().map(|(up, rows, count)| format!("{}{word} moved {} {}", counted(count, "row"), if up { "up" } else { "down" }, by(rows))).collect();
    (!said.is_empty()).then(|| said.join(", "))
}

pub(super) fn lanes_moved(lanes: &Automation, map: &[Option<usize>]) -> [Option<String>; 2] {
    let gone = aimed(lanes, |row| map.get(row).is_some_and(Option::is_none));
    let moved = aimed(lanes, |row| map.get(row).copied().flatten().is_some_and(|new| new != row));
    [gone.map(|lanes| format!("{lanes} on the rows that went dropped")), moved.map(|lanes| format!("{lanes} renumbered"))]
}

pub(super) fn shifts(map: &[Option<usize>], rows: usize) -> Vec<Shift> {
    let mut origins = vec![None; rows];
    for (old, new) in map.iter().enumerate() {
        if let Some(origin) = new.and_then(|new| origins.get_mut(new)) {
            *origin = Some(old);
        }
    }
    reshuffled(&origins, map.len())
}

pub(super) fn went(rack: &[Row], map: &[Option<usize>], list: &str) -> Option<String> {
    let gone: Vec<usize> = (0..map.len()).filter(|row| map[*row].is_none()).collect();
    let said: Vec<String> = gone.iter().map(|&row| format!("the {} row at {list}/{row}", rack.get(row).and_then(presets::kind_of).unwrap_or_default())).collect();
    match said.len() {
        0 => None,
        1..=3 => Some(said.join(", ")),
        count => Some(format!("{count} rows, {list}/{} to {list}/{}", gone[0], gone[count - 1])),
    }
}

pub(super) fn banding(rack: &[Row], head: usize, band: usize, list: &str) -> Result<(), String> {
    let place = format!("{list}/{head}");
    let count = rack.get(head).and_then(Row::parallel).map(|parallel| parallel.count()).ok_or_else(|| format!("{place} is no parallel row, so it has no band to take rows"))?;
    if band >= count {
        return Err(format!("{place} runs {}, {place}/bands/0 to {place}/bands/{}; raise its bandCount first", counted(count, "band"), count - 1));
    }
    Ok(())
}

fn written_rows(band: &Json) -> Option<usize> {
    band.get(ROWS).and_then(|rows| rows.as_index(usize::MAX))
}

fn with_rows(band: &Json, rows: usize) -> Json {
    let mut fields = match band {
        Json::Object(fields) => fields.clone(),
        _ => Vec::new(),
    };
    fields.retain(|(key, _)| key != ROWS);
    if rows > 0 {
        fields.push((String::from(ROWS), Json::Number(rows as f64)));
    }
    Json::Object(fields)
}

fn kept_rows(place: &str, band: usize, sent: usize, kept: usize, lines: &mut Vec<String>) {
    if sent != kept {
        lines.push(format!("{place}/bands/{band}/rows: sent {sent}, kept {kept}; a band's rows come and go by insert or move at {place}/bands/{band} or at one of its rows, and by null at a row, or with its whole rack written"));
    }
}

fn banded_list(bands: Option<&Json>, kept: [usize; CHAINS], place: &str, lines: &mut Vec<String>) -> Option<Json> {
    let mut items: Vec<Json> = bands.and_then(Json::as_array).map(<[Json]>::to_vec).unwrap_or_default();
    for (band, item) in items.iter().enumerate() {
        if let Some(sent) = written_rows(item) {
            kept_rows(place, band, sent, kept.get(band).copied().unwrap_or_default(), lines);
        }
    }
    let needed = kept.iter().rposition(|rows| *rows > 0).map_or(0, |last| last + 1);
    while items.len() < needed {
        items.push(Json::Object(Vec::new()));
    }
    for (band, item) in items.iter_mut().enumerate() {
        *item = with_rows(item, kept.get(band).copied().unwrap_or_default());
    }
    (bands.is_some() || needed > 0).then_some(Json::Array(items))
}

pub(super) fn row_with_rows(row: &Json, kept: [usize; CHAINS], place: &str, lines: &mut Vec<String>) -> Json {
    let Json::Object(fields) = row else {
        return row.clone();
    };
    let mut fields = fields.clone();
    let at = fields.iter().position(|(key, _)| key == BANDS);
    match (banded_list(at.map(|at| &fields[at].1), kept, place, lines), at) {
        (Some(list), Some(at)) => fields[at].1 = list,
        (Some(list), None) => fields.push((String::from(BANDS), list)),
        (None, _) => {}
    }
    Json::Object(fields)
}

pub(super) fn unchained(row: &Json, place: &str, lines: &mut Vec<String>) -> Json {
    match Row::from_json(row) {
        Some(found) if found.parallel().is_some() => row_with_rows(row, [0; CHAINS], place, lines),
        _ => row.clone(),
    }
}

fn preset_in(json: &Json) -> bool {
    match json {
        Json::Object(fields) => fields.iter().any(|(key, value)| key == "preset" || preset_in(value)),
        Json::Array(items) => items.iter().any(preset_in),
        _ => false,
    }
}

pub(super) fn reheaded(given: &Json, document: &Json, steps: &[String]) -> Result<Option<Vec<Edit>>, String> {
    let Some(depth) = (3..=4).find(|depth| steps.get(..*depth).and_then(presets::host_of).is_some()) else {
        return Ok(None);
    };
    let (row_at, rest) = steps.split_at(depth);
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let regroups = matches!(rest.as_slice(), [] | ["kind"] | ["bandCount"] | [BANDS] | [BANDS, _] | [BANDS, _, ROWS]);
    if !regroups || preset_in(given) || (rest.is_empty() && *given == Json::Null) {
        return Ok(None);
    }
    let Some(project) = Project::from_json(document) else {
        return Ok(None);
    };
    let Some((host, owner)) = rack_of(&project, row_at) else {
        return Ok(None);
    };
    let list_steps = &row_at[..depth - 1];
    let entries = path::locate(document, list_steps).and_then(Json::as_array).unwrap_or(&[]);
    let Some(written) = row_at[depth - 1].parse::<usize>().ok().filter(|written| *written < entries.len()) else {
        return Ok(None);
    };
    let Some(index) = presets::settled(&project, host, entries, written) else {
        return Ok(None);
    };
    let (rack, list, place) = (project.rack(host), path::joined(list_steps), path::joined(row_at));
    let turned_by = |key: &str| {
        let mut entry = entries[written].clone();
        path::place(&mut entry, &[String::from(key)], given.clone()).ok().and_then(|_| Row::from_json(&entry))
    };
    let turned = match rest.as_slice() {
        [] => Row::from_json(given),
        ["kind"] => turned_by("kind"),
        ["bandCount"] => turned_by("bandCount"),
        _ => Some(rack[index]),
    };
    let Some(turned) = turned else {
        return Ok(None);
    };
    if let Some((head, band)) = chained(rack, index)
        && !turned.chainable()
    {
        let kind = presets::kind_of(&turned).unwrap_or_default();
        return Err(format!("{place} runs in {list}/{head}/bands/{band}, and {IN_BANDS}; write the {kind} row at a row outside the bands, or move this row out first"));
    }
    let mut lines = Vec::new();
    let Some(was) = rack[index].chains() else {
        let new = rest.is_empty() && turned.parallel().is_some();
        let value = if new { row_with_rows(given, [0; CHAINS], &place, &mut lines) } else { given.clone() };
        return Ok((value != *given || !lines.is_empty()).then(|| vec![plain(steps, value, lines)]));
    };
    let bands = turned.parallel().map(|parallel| parallel.count());
    let kept: [usize; CHAINS] = std::array::from_fn(|band| if bands.is_some_and(|bands| band < bands) { was[band] } else { 0 });
    let gone: [bool; CHAINS] = std::array::from_fn(|band| was[band] > 0 && kept[band] == 0);
    let value = match rest.as_slice() {
        [] if bands.is_some() => row_with_rows(given, kept, &place, &mut lines),
        [BANDS] => banded_list(Some(given).filter(|given| **given != Json::Null), kept, &place, &mut lines).unwrap_or(Json::Null),
        [BANDS, band] => match band.parse::<usize>().ok().filter(|band| *band < CHAINS) {
            Some(band) if *given != Json::Null => {
                if let Some(sent) = written_rows(given) {
                    kept_rows(&place, band, sent, kept[band], &mut lines);
                }
                with_rows(given, kept[band])
            }
            _ => given.clone(),
        },
        [BANDS, band, ROWS] => match band.parse::<usize>().ok().filter(|band| *band < CHAINS) {
            Some(band) => {
                kept_rows(&place, band, given.as_index(usize::MAX).unwrap_or_default(), kept[band], &mut lines);
                if kept[band] > 0 { Json::Number(kept[band] as f64) } else { Json::Null }
            }
            None => given.clone(),
        },
        _ => given.clone(),
    };
    let mut edits = Vec::new();
    if gone.contains(&true) {
        let mut shed = project.clone();
        let mut head = shed.rack(host)[index];
        head.set_chains(kept);
        shed.rack_mut(host)[index] = head;
        let (before, lanes) = (shed.rack(host).clone(), shed.automation(host).clone());
        let map = shed.shed_bands(host, index, was, gone);
        let dropped: Vec<String> = (0..CHAINS).filter(|band| gone[*band]).map(|band| format!("{place}/bands/{band}")).collect();
        let why = match bands {
            None => format!("{place} turns into a {} row, which runs no bands", presets::kind_of(&turned).unwrap_or_default()),
            Some(bands) => format!("bandCount {bands} at {place} drops {}", dropped.join(" and ")),
        };
        let [lanes_gone, renumbered] = lanes_moved(&lanes, &map);
        let said = listed([went(&before, &map, &list), moved_by(&map, &[], " below"), lanes_gone, renumbered], "nothing else moved");
        let did = format!("{why}, so the rows those bands ran went with them, as the band screen's minus takes a band's rows: {said}");
        edits.extend(owned(&shed, owner, did, None).map(|edits| renumbering(edits, list_steps, shifts(&map, shed.rack(host).len())))?);
    }
    if edits.is_empty() && value == *given && lines.is_empty() {
        return Ok(None);
    }
    edits.push(plain(steps, value, lines));
    Ok(Some(edits))
}

fn plain(steps: &[String], sent: Json, kept: Vec<String>) -> Edit {
    Edit { steps: steps.to_vec(), sent, did: None, arranged: false, said: None, shifts: Vec::new(), kept }
}

pub(super) fn unbanded(document: &Json, steps: &[String]) -> Result<Option<Vec<Edit>>, String> {
    let Some((row_at, band)) = band_path(steps) else {
        return Ok(None);
    };
    let Some(mut project) = Project::from_json(document) else {
        return Ok(None);
    };
    let Some((host, owner)) = rack_of(&project, row_at) else {
        return Ok(None);
    };
    let list_steps = &row_at[..row_at.len() - 1];
    let entries = path::locate(document, list_steps).and_then(Json::as_array).unwrap_or(&[]);
    let Some(written) = row_at.last().and_then(|row| row.parse::<usize>().ok()).filter(|written| *written < entries.len()) else {
        return Ok(None);
    };
    let Some(index) = presets::settled(&project, host, entries, written) else {
        return Ok(None);
    };
    let (list, place) = (path::joined(list_steps), path::joined(row_at));
    let before = project.rack(host).clone();
    let Row::Effect(mut slot) = before[index] else {
        return Ok(None);
    };
    let Some(count) = slot.band_count() else {
        return Ok(None);
    };
    let kind = slot.kind().name();
    if count < 2 {
        return Err(format!("{place} runs one band, and a {kind} row keeps one; the band screen offers its minus from two bands, so remove the row at {place} instead"));
    }
    if band >= count {
        return Err(format!("{place} runs {count} bands, {place}/bands/0 to {place}/bands/{}; {} is past them", count - 1, path::joined(steps)));
    }
    let was = before[index].chains();
    slot.remove_band(band);
    project.rack_mut(host)[index] = Row::Effect(slot);
    let lanes = project.automation(host).clone();
    let map = match was {
        Some(was) => project.shed_bands(host, index, was, std::array::from_fn(|at| at == band)),
        None => (0..before.len()).map(Some).collect(),
    };
    let above = (band + 1 < count).then(|| format!("the bands above it moved down one, now {place}/bands/{band} to {place}/bands/{}", count - 2));
    let rows = was.map(|_| match went(&before, &map, &list) {
        Some(rows) => format!("the rows it ran went with it: {rows}"),
        None => String::from("it ran no rows"),
    });
    let [lanes_gone, renumbered] = lanes_moved(&lanes, &map);
    let said = listed([above, rows, moved_by(&map, &[], " below"), lanes_gone, renumbered], "nothing else moved");
    let did = format!("Removed {} from the {kind} row as the band screen's minus does, its crossover going with it: {said}", path::joined(steps));
    owned(&project, owner, did, None).map(|edits| Some(renumbering(edits, list_steps, shifts(&map, project.rack(host).len()))))
}

pub(super) fn into_band(rack: &[Row], head: usize, band: usize, at: usize, from: Option<usize>) -> usize {
    let rows = band_rows(rack, head)[band].clone();
    at.saturating_sub(rows.start) - usize::from(from.is_some_and(|from| rows.contains(&from) && from < at))
}
