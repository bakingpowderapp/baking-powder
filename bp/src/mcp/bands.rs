use super::arrange::{aimed, listed, owned, rack_of, renumbering, reshuffled};
use super::write::{Banding, Edit, Placed, Shift, Shifted};
use super::{counted, path, presets};
use crate::project::codec::{Laned, curve_to_json, lanes_landed, lfo_to_json};
use crate::project::{Aim, Automation, CHAINS, Followed, Host, Project, Row, band_level, band_rows, band_wet, bands_below, chained, group, tops};
use sdk::json::Json;

pub(super) const IN_BANDS: &str = "a band runs effects alone, no midi, Core, bus or parallel row";
const ROWS: &str = "rows";
const BANDS: &str = "bands";
const LANES: [&str; 2] = ["curves", "lfos"];

pub(super) fn band_path(steps: &[String]) -> Option<(&[String], usize)> {
    match steps {
        [row @ .., bands, band] if bands == BANDS && presets::host_of(row).is_some() => Some((row, band.parse().ok()?)),
        _ => None,
    }
}

pub(super) fn spot(rack: &[Row], list: &str, row: usize) -> String {
    Written::settled(rack.len()).spot(rack, list, row)
}

pub(super) struct Written(Vec<Option<usize>>);

impl Written {
    pub(super) fn of(project: &Project, host: Host, entries: &[Json]) -> Written {
        Written((0..entries.len()).map(|written| presets::settled(project, host, entries, written)).collect())
    }

    fn settled(rows: usize) -> Written {
        Written((0..rows).map(Some).collect())
    }

    pub(super) fn row(&self, settled: usize) -> usize {
        self.0.iter().position(|row| *row == Some(settled)).unwrap_or(settled)
    }

    pub(super) fn at(&self, written: usize) -> Option<usize> {
        self.0.get(written).copied().flatten()
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn spot(&self, rack: &[Row], list: &str, row: usize) -> String {
        match chained(rack, row) {
            Some((head, band)) => format!("{list}/{}, in {list}/{}/bands/{band}", self.row(row), self.row(head)),
            None => format!("{list}/{}", self.row(row)),
        }
    }

    pub(super) fn shifts(&self, map: &[Option<usize>], rows: usize) -> Vec<Shift> {
        let mut origins = vec![None; rows];
        for (written, row) in self.0.iter().enumerate() {
            if let Some(origin) = row.and_then(|row| map.get(row).copied().flatten()).and_then(|new| origins.get_mut(new)) {
                *origin = Some(written);
            }
        }
        reshuffled(&origins, self.0.len())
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

fn and_joined(said: &[String]) -> String {
    match said.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => said.concat(),
    }
}

fn noun(lane: &Followed) -> String {
    match (lane.lfo, lane.field) {
        (true, _) => String::from("LFO lane"),
        (false, Some(field)) => format!("LFO {} curve", field.name()),
        (false, None) => String::from("curve"),
    }
}

fn param(entry: &Row, aim: &Aim) -> String {
    let (band, name) = aim.words();
    entry.knobs().iter().find(|knob| knob.band == band && knob.name == name).map_or_else(|| format!("{band} {name}"), |knob| knob.path.clone())
}

pub(super) fn went_with(followed: &[Followed], entry: &Row) -> Option<String> {
    let gone: Vec<String> = followed.iter().filter(|lane| lane.now.is_none()).map(|lane| format!("the {} on {}", noun(lane), param(entry, &lane.was))).collect();
    (!gone.is_empty()).then(|| and_joined(&gone))
}

pub(super) struct Lanes {
    owner: Vec<String>,
    held: [usize; 2],
    spelled: [Vec<bool>; 2],
    written: [Vec<Option<usize>>; 2],
}

impl Lanes {
    pub(super) fn of(document: &Json, owner: &[String], project: &Project, host: Host) -> Lanes {
        let landed = path::locate(document, owner).map(|held| lanes_landed(held, project.cores(host)));
        let rows = |row: usize| project.rack(host).get(row).copied();
        let automation = project.automation(host);
        let spelled = [automation.curves.iter().map(|curve| curve_to_json(curve, &rows).is_some()).collect::<Vec<bool>>(), automation.lfos.iter().map(|lfo| lfo_to_json(lfo, &rows).is_some()).collect()];
        let written = std::array::from_fn(|list| {
            let landed = landed.as_ref().map_or(&[][..], |landed| &landed[list][..]);
            let mut at = 0;
            spelled[list].iter().map(|spelled| {
                let place = Laned::At(at);
                at += usize::from(*spelled);
                landed.iter().position(|lane| *lane == place).filter(|_| *spelled)
            }).collect()
        });
        let held = landed.as_ref().map_or([0; 2], |landed| [landed[0].len(), landed[1].len()]);
        Lanes { owner: owner.to_vec(), held, spelled, written }
    }

    fn named(&self, lane: &Followed) -> String {
        let list = usize::from(lane.lfo);
        match self.written[list].get(lane.index).copied().flatten() {
            Some(at) => format!("the {} {}/{}/{at}", noun(lane), path::joined(&self.owner), LANES[list]),
            None => format!("a {}", noun(lane)),
        }
    }

    pub(super) fn followed(&self, followed: &[Followed], entry: &Row) -> [Option<String>; 2] {
        let gone: Vec<String> = followed.iter().filter(|lane| lane.now.is_none()).map(|lane| format!("{} on {}", self.named(lane), param(entry, &lane.was))).collect();
        let moved: Vec<String> = followed.iter().filter_map(|lane| lane.now.as_ref().map(|now| format!("{} moved from {} to {}", self.named(lane), param(entry, &lane.was), param(entry, now)))).collect();
        [(!gone.is_empty()).then(|| format!("{} went", and_joined(&gone))), (!moved.is_empty()).then(|| and_joined(&moved))]
    }

    pub(super) fn handed(&self, mut edits: Vec<Edit>, lanes: &Automation, followed: &[Followed], map: &[Option<usize>]) -> Vec<Edit> {
        let stays = |lfo: bool, index: usize, aim: &Aim| !followed.iter().any(|lane| lane.lfo == lfo && lane.index == index && lane.now.is_none()) && aim.row().is_none_or(|row| map.get(row).copied().flatten().is_some());
        let kept = [lanes.curves.iter().enumerate().map(|(index, curve)| stays(false, index, &curve.aim)).collect::<Vec<bool>>(), lanes.lfos.iter().enumerate().map(|(index, lfo)| stays(true, index, &lfo.aim)).collect()];
        let shifts = (0..LANES.len()).flat_map(|list| {
            let origins: Vec<Option<usize>> = (0..kept[list].len()).filter(|lane| kept[list][*lane] && self.spelled[list].get(*lane).copied().unwrap_or_default()).map(|lane| self.written[list].get(lane).copied().flatten()).collect();
            let at = [&self.owner[..], &[String::from(LANES[list])]].concat();
            reshuffled(&origins, self.held[list]).into_iter().map(move |shift| Shifted { list: at.clone(), shift })
        });
        if let Some(first) = edits.first_mut() {
            first.shifts.extend(shifts);
        }
        edits
    }
}

pub(super) fn lanes_moved(lanes: &Automation, map: &[Option<usize>]) -> [Option<String>; 2] {
    let gone = aimed(lanes, |row| map.get(row).is_some_and(Option::is_none));
    let moved = aimed(lanes, |row| map.get(row).copied().flatten().is_some_and(|new| new != row));
    [gone.map(|lanes| format!("{lanes} on the rows that went dropped")), moved.map(|lanes| format!("{lanes} renumbered"))]
}

pub(super) fn went(rack: &[Row], map: &[Option<usize>], list: &str, written: &Written) -> Option<String> {
    let gone: Vec<usize> = (0..map.len()).filter(|row| map[*row].is_none()).collect();
    let said: Vec<String> = gone.iter().map(|&row| format!("the {} row at {list}/{}", rack.get(row).and_then(presets::kind_of).unwrap_or_default(), written.row(row))).collect();
    match said.len() {
        0 => None,
        1..=3 => Some(said.join(", ")),
        count => Some(format!("{count} rows, {list}/{} to {list}/{}", written.row(gone[0]), written.row(gone[count - 1]))),
    }
}

pub(super) fn banding(rack: &[Row], head: usize, band: usize, place: &str) -> Result<(), String> {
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

fn kept_rows(place: &[String], band: usize, sent: usize, kept: usize, lines: &mut Vec<Placed>) {
    if sent != kept {
        let at = [place, &[String::from(BANDS), band.to_string(), String::from(ROWS)]].concat();
        lines.push((at, format!(": sent {sent}, kept {kept}; a band's rows come and go by insert or move at its band or at one of its rows, and by null at a row, or with its whole rack written")));
    }
}

fn banded_list(bands: Option<&Json>, kept: [usize; CHAINS], place: &[String], lines: &mut Vec<Placed>) -> Option<Json> {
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

pub(super) fn row_with_rows(row: &Json, kept: [usize; CHAINS], place: &[String], lines: &mut Vec<Placed>) -> Json {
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

pub(super) fn unchained(row: &Json, place: &[String], lines: &mut Vec<Placed>) -> Json {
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
    let (rack, list, place, numbered) = (project.rack(host), path::joined(list_steps), path::joined(row_at), Written::of(&project, host, entries));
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
        return Err(format!("{place} runs in {list}/{}/bands/{band}, and {IN_BANDS}; write the {kind} row at a row outside the bands, or move this row out first", numbered.row(head)));
    }
    let mut lines = Vec::new();
    let was = rack[index].chains();
    let bands = turned.parallel().map(|parallel| parallel.count());
    let kept: [usize; CHAINS] = std::array::from_fn(|band| match was {
        Some(was) if bands.is_some_and(|bands| band < bands) => was[band],
        _ => 0,
    });
    let gone: [bool; CHAINS] = std::array::from_fn(|band| was.is_some_and(|was| was[band] > 0) && kept[band] == 0);
    let shed = gone.contains(&true);
    let (held, count) = (rack[index].band_count(), turned.band_count());
    let mut shedding = project.clone();
    let lowered = match (held, count) {
        (Some(held), Some(count)) if matches!(rest.as_slice(), [] | ["kind"] | ["bandCount"]) && count < held => Some((count, held)),
        _ => None,
    };
    let followed = lowered.map_or_else(Vec::new, |(count, _)| shedding.follow_bands(host, index, &bands_below(count)));
    let relaid = shed || !followed.is_empty();
    let landing: Vec<String> = if relaid { list_steps.iter().cloned().chain([index.to_string()]).chain(steps[depth..].iter().cloned()).collect() } else { steps.to_vec() };
    let row = &landing[..depth];
    let landed = path::joined(row);
    let value = match rest.as_slice() {
        [] if bands.is_some() => row_with_rows(given, kept, row, &mut lines),
        [BANDS] if was.is_some() => banded_list(Some(given).filter(|given| **given != Json::Null), kept, row, &mut lines).unwrap_or(Json::Null),
        [BANDS, band] if was.is_some() => match band.parse::<usize>().ok().filter(|band| *band < CHAINS) {
            Some(band) if *given != Json::Null => {
                if let Some(sent) = written_rows(given) {
                    kept_rows(row, band, sent, kept[band], &mut lines);
                }
                with_rows(given, kept[band])
            }
            _ => given.clone(),
        },
        [BANDS, band, ROWS] if was.is_some() => match band.parse::<usize>().ok().filter(|band| *band < CHAINS) {
            Some(band) => {
                kept_rows(row, band, given.as_index(usize::MAX).unwrap_or_default(), kept[band], &mut lines);
                if kept[band] > 0 { Json::Number(kept[band] as f64) } else { Json::Null }
            }
            None => given.clone(),
        },
        _ => given.clone(),
    };
    let mut edits = Vec::new();
    if relaid {
        if shed {
            let mut head = shedding.rack(host)[index];
            head.set_chains(kept);
            shedding.rack_mut(host)[index] = head;
        }
        let (before, after) = (shedding.rack(host).clone(), shedding.automation(host).clone());
        let map = match was {
            Some(was) if shed => shedding.shed_bands(host, index, was, gone),
            _ => (0..before.len()).map(Some).collect(),
        };
        let kind = presets::kind_of(&turned).unwrap_or_default();
        let dropped: Vec<String> = (count.unwrap_or_default()..held.unwrap_or_default()).map(|band| format!("{place}/bands/{band}")).collect();
        let why = match count {
            None => format!("{place} turns into a {kind} row, which runs no bands"),
            Some(count) if rack[index].same_kind(&turned) => format!("bandCount {count} at {place} drops {}", dropped.join(" and ")),
            Some(count) => {
                let rowless = (was.is_some() && bands.is_none()).then_some(", whose bands run no rows");
                let drops = (!dropped.is_empty()).then(|| format!(", dropping {}", dropped.join(" and ")));
                format!("{place} turns into a {kind} row of {}{}{}", counted(count, "band"), rowless.unwrap_or_default(), drops.unwrap_or_default())
            }
        };
        let taken = match (shed, followed.is_empty()) {
            (true, true) => "the rows those bands ran went with them, as the band screen's minus takes a band's rows",
            (true, false) => "the rows those bands ran and the lanes on them went with them, as the band screen's minus takes a band's rows and lanes",
            (false, _) => "the lanes on them went with them, as the band screen's minus takes a band's lanes",
        };
        let lanes = Lanes::of(document, owner, &project, host);
        let [banded, _] = lanes.followed(&followed, &rack[index]);
        let [lanes_gone, renumbered] = lanes_moved(&after, &map);
        let now = (landed != place).then(|| format!("{place} now {landed}"));
        let said = listed([went(&before, &map, &list, &numbered), now, moved_by(&map, &[], " below"), banded, lanes_gone, renumbered], "nothing else moved");
        let did = format!("{why}, so {taken}: {said}");
        let shifts = numbered.shifts(&map, shedding.rack(host).len());
        edits.extend(owned(&shedding, owner, did, None).map(|edits| lanes.handed(renumbering(edits, list_steps, shifts), project.automation(host), &followed, &map))?);
    }
    if edits.is_empty() && value == *given && lines.is_empty() && lowered.is_none() {
        return Ok(None);
    }
    let mut last = plain(&landing, value, lines);
    last.banded.extend(lowered.map(|(count, held)| Banding { row: landing[..depth].to_vec(), moved: bands_below(count), before: held }));
    edits.push(last);
    Ok(Some(edits))
}

fn plain(steps: &[String], sent: Json, kept: Vec<Placed>) -> Edit {
    Edit { steps: steps.to_vec(), sent, did: None, arranged: false, reread: false, said: None, shifts: Vec::new(), kept, banded: Vec::new() }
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
    let (list, place, numbered) = (path::joined(list_steps), path::joined(row_at), Written::of(&project, host, entries));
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
    let (lanes, held) = (Lanes::of(document, owner, &project, host), project.automation(host).clone());
    let Some(moved) = slot.remove_band(band) else {
        return Ok(None);
    };
    project.rack_mut(host)[index] = Row::Effect(slot);
    let followed = project.follow_bands(host, index, &moved);
    let after = project.automation(host).clone();
    let map = match was {
        Some(was) => project.shed_bands(host, index, was, moved.gone()),
        None => (0..before.len()).map(Some).collect(),
    };
    let now = map.get(index).copied().flatten().map_or_else(|| place.clone(), |row| format!("{list}/{row}"));
    let above = (band + 1 < count).then(|| format!("the bands above it moved down one, now {now}/bands/{band} to {now}/bands/{}", count - 2));
    let rows = was.map(|_| match went(&before, &map, &list, &numbered) {
        Some(rows) => format!("the rows it ran went with it: {rows}"),
        None => String::from("it ran no rows"),
    });
    let [banded_gone, banded_moved] = lanes.followed(&followed, &before[index]);
    let [lanes_gone, renumbered] = lanes_moved(&after, &map);
    let said = listed([above, rows, moved_by(&map, &[], " below"), banded_gone, banded_moved, lanes_gone, renumbered], "nothing else moved");
    let did = format!("Removed {} from the {kind} row as the band screen's minus does, its crossover going with it: {said}", path::joined(steps));
    let shifts = numbered.shifts(&map, project.rack(host).len());
    let banded = Banding { row: [list_steps, &[map.get(index).copied().flatten().unwrap_or(index).to_string()]].concat(), moved, before: count };
    owned(&project, owner, did, None).map(|edits| {
        let mut edits = lanes.handed(renumbering(edits, list_steps, shifts), &held, &followed, &map);
        if let Some(edit) = edits.last_mut() {
            edit.banded.push(banded);
        }
        Some(edits)
    })
}

pub(super) fn into_band(rack: &[Row], head: usize, band: usize, at: usize, from: Option<usize>) -> usize {
    let rows = band_rows(rack, head)[band].clone();
    at.saturating_sub(rows.start) - usize::from(from.is_some_and(|from| rows.contains(&from) && from < at))
}

pub fn unheard(project: &Project, host: Host) -> Vec<Option<String>> {
    let (rack, lanes) = (project.rack(host), project.automation(host));
    let laned = |aim: &Aim| lanes.curves.iter().map(|curve| &curve.aim).chain(lanes.lfos.iter().map(|lfo| &lfo.aim)).any(|held| held == aim);
    let mut reasons = vec![None; rack.len()];
    for head in tops(rack) {
        let (Row::Effect(slot), Some(parallel)) = (&rack[head], rack[head].parallel()) else {
            continue;
        };
        let soloed: Vec<String> = (0..parallel.count()).filter(|band| parallel.bands[*band].solo).map(|band| format!("bands/{band}")).collect();
        let dry = slot.wet <= 0.0 && !laned(&Aim::Wet(head));
        for (band, rows) in band_rows(rack, head).into_iter().enumerate() {
            let settings = &parallel.bands[band];
            let reason = if slot.bypass {
                Some(String::from("its parallel row is bypassed, so it does not run"))
            } else if !settings.on {
                Some(String::from("its band is off, so it does not run"))
            } else if !soloed.is_empty() && !settings.solo {
                Some(format!("its parallel row soloes {}, so its band is silent", soloed.join(" and ")))
            } else if soloed.is_empty() && settings.mute {
                Some(String::from("its band is muted"))
            } else if dry {
                Some(String::from("its parallel row is at wet 0, so its bands play dry"))
            } else if settings.wet <= 0.0 && !laned(&band_wet(head, band)) {
                Some(String::from("its band is at wet 0, so the band plays dry"))
            } else if settings.stage.level <= 0.0 && !laned(&band_level(head, band)) {
                Some(String::from("its band is at level 0, so the band is silent"))
            } else {
                None
            };
            reasons[rows].fill(reason);
        }
    }
    reasons
}
