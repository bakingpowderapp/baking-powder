use super::{Aim, BEATS_PER_BAR, BUSES, Bus, Ceiling, DECKS, Fade, File, Host, LaneLfo, Layer, PaletteColumn, Project, RACK_ROWS, Return, Row, SEND_COUNT, Slope, TRACKS, Track, VELOCITY};
use crate::arp::{Articulation, MidiRow};
use fx::params::Signal;
use fx::{Kind, Slot};
use sdk::json::Json;
use sdk::schema::{Fields, bounded, either, one_of};

const ABOUT: [&str; 7] = [
    "Project schema; each list opens with its description, then item shapes.",
    "Unit suffixes: Ms, S, Hz, Db, Bpm, Beats, Seconds, Semitones, Cents, Octaves, Times.",
    "Omitted keys take defaults; unknown keys are ignored; out-of-range numbers clamp; a name outside a key's one of or any of keeps what the key held, or its default where its object is written whole; names, and the app's labels for them, match in any case.",
    "References are zero-based list indices, a track's id standing in for its index; omit for none.",
    "Beats are song-relative, four per bar; note startBeat is clip-relative.",
    "Automation uses dotted paths, e.g. filter.cutoffHz; each row lists its lanes.",
    "Projects store racks whole; preset edits never change saved songs.",
];

const LANE_PARAM: &str = "dotted path, e.g. filter.cutoffHz; level/wet for row mix; gain without row for fader";
const UNKEYED: [&str; 2] = ["lanes", "phasedOut"];
const SEND_LANE: &str = "whole number 0 to 15: send index instead of row/param, a track's sendLevels/S; values 0-1";

fn lane_row() -> Json {
    Json::from(format!("whole number 0 to {}: rack row index; omit for fader", RACK_ROWS - 1))
}

pub fn document() -> Json {
    let mut fields = Fields::new();
    fields.push("about", Json::Array(ABOUT.iter().map(|line| Json::from(*line)).collect()));
    fields.push("kind", Json::from("project; presets use rack, chords or a row kind"));
    Project::document(&Project::blank(), &mut fields);
    fields.push("tracks", listed(&format!("up to {TRACKS} tracks; members follow their group with inGroup"), track()));
    fields.push("palette", listed(&format!("nondefault palette columns; 7 degrees on each of {DECKS} decks; kept one a column, in deck then degree order, the last written winning"), column()));
    fields.whole("master", |fields| return_fields(fields, "master effects after tracks/returns sum; no core rows"));
    fields.push("returns", listed(&format!("{SEND_COUNT} returns A-P, fed by sendLevels; {{}} is an empty return"), return_object()));
    fields.into_json()
}

pub fn preset() -> Json {
    let mut fields = Fields::new();
    fields.push("about", Json::from("Standalone preset; projects embed its contents."));
    fields.push("kind", Json::from("rack, chords, or a row kind; single rows may include lfos"));
    fields.push("description", Json::from("text the browser shows under the name"));
    fields.push("author", Json::from("who made it; the browser shows it beside the name"));
    fields.push("website", Json::from("the author's page; the browser shows its address after the description"));
    fields.push("rack", Json::from("the rows, as a track writes them, less sourceTrack"));
    fields.push("chain", Json::from("a parallel row's band rows, as a rack writes them, the first band's first; they land right after it"));
    fields.push("lfos", Json::from("LFO lanes by row; a single row uses row 0, and a parallel row's chain rows 1 on"));
    fields.push("palette", Json::from("a chords preset's columns, as the project's palette without deck"));
    fields.into_json()
}

pub(super) fn holds_key(host: Host, row: Option<&Row>, path: &str) -> bool {
    let keys = match row {
        Some(Row::Midi(_)) => midi_row(),
        Some(Row::Core(_)) => core_row(),
        Some(Row::Effect(slot)) => effect_row(slot.kind()),
        Some(Row::Bus(_)) => bus_row(),
        None if host.track().is_some() => track(),
        None => return_object(),
    };
    let counted = |about: &Json, item: usize| about.as_str().and_then(|line| line.split_whitespace().next()?.parse::<usize>().ok()).map(|count| item < count);
    let walked = path.split(['.', '[']).enumerate().try_fold(&keys, |at, (index, step)| match step.strip_suffix(']') {
        Some(item) => {
            let item = item.parse::<usize>().ok()?;
            match at {
                Json::Array(list) => match list.as_slice() {
                    [about, only] => (counted(about, item) != Some(false)).then_some(only),
                    _ => None,
                },
                line @ Json::String(_) => (counted(line, item) == Some(true)).then_some(line),
                _ => None,
            }
        }
        None => at.get(step).filter(|_| index > 0 || !UNKEYED.contains(&step)),
    });
    walked.is_some()
}

fn listed(about: &str, shape: Json) -> Json {
    Json::Array(vec![Json::from(about), shape])
}

fn track() -> Json {
    let blank = Track::blank();
    let mut fields = Fields::new();
    fields.push("id", Json::from("read only: the track's own id, four lowercase letters and digits, a letter first, as mq7k, which the app's + menu copies with COPY ID as tracks/mq7k; it stands in for the track's index in any path, as tracks/mq7k/clips/0, and in track, clip, move, sourceTrack and follows, naming the track wherever it moves; written with its id a track is that track wherever it lands, and written without one it is the track at its path, or, in a whole song or tracks list, the first track of its kind the song held that no other track written names or takes, one of its own name first, the reply listing each so paired; any other new, duplicated or copied track takes a fresh one, the reply naming it, and a write that changes a track's id or gives two tracks one is refused"));
    fields.push("name", Json::from("the track's name, any text; written without one, or empty, it is named as the app names a new track, as MIDI 3"));
    Track::words_document(&blank, &mut fields);
    fields.manual("kind", one_of(&["midi", "audio", "group"], "midi"), "midi plays notes through Cores; audio plays waves; group sums its members");
    fields.push("follows", Json::from(format!("whole number 0 to {}: also plays the notes leaving that MIDI track's last midi row, its arp's included, through this track's own rows; omit for none", TRACKS - 1)));
    fields.manual("inGroup", either(false), "joins the group above");
    fields.manual("folded", either(false), "a group hides its members");
    Track::mixer_document(&blank, &mut fields);
    fields.push("sendLevels", Json::from(format!("{SEND_COUNT} numbers 0 to 1, default 0: post-fader sends A-P")));
    fields.push("rack", rack(&format!("up to {RACK_ROWS} serial rows; a MIDI track's row 0 is a midi row, fixed, and a core follows; a rack without one first takes there its first midi row with no core below it in its bus, or a default; a midi row further down plays the midi row above into the cores below it; a parallel row runs the rows right after it inside its bands, bands/B/rows counting each band's, the first band's first; audio/group take effects alone")));
    fields.push("clips", listed("clips written in any order, kept in startBeat order, one a start, the first written", clip()));
    fields.push("curves", listed("automation curves, one per lane", curve()));
    fields.push("lfos", listed("one LFO per lane; it replaces the lane's curve, while lfoParam curves move it", lfo()));
    fields.into_json()
}

fn rack(about: &str) -> Json {
    let phased: Vec<String> = Kind::ALL.iter().filter_map(|kind| Some(format!("{} for {}", kind.name(), kind.successor()?.name()))).collect();
    let about = format!("{about}; being phased out, each for its N kind: {}; the app no longer offers them for a new row, so add the N kind; rows of them a song or preset holds still load, play and edit by their keys, and write takes them as before", phased.join(", "));
    let mut rows = vec![Json::from(about), midi_row(), core_row(), bus_row()];
    rows.extend(Kind::ALL.iter().map(|kind| effect_row(*kind)));
    Json::Array(rows)
}

const ROW_ID: &str = "the row's own id, four lowercase letters and digits, a letter first, as k3vz, one no other row in the song holds; it moves with the row. Written with the id a row of its rack held before the write, a row is that row wherever it lands; written without one, it is the first row of its kind there that no other row written or kept holds, a Core first the one holding its seed; inserted, it keeps the id sent with it unless another row holds it; any other row, one of another kind than its id named included, takes a fresh one";

fn bus_row() -> Json {
    let mut fields = Fields::new();
    fields.push("id", Json::from(ROW_ID));
    fields.push("kind", Json::from(Bus::KIND));
    fields.push("levels", Json::from(format!("{BUSES} numbers 0 to 1, default 1: the level of bus 1, the rows above this one, and of bus 2, the rows below; each bus runs its own Cores and effects and the two are summed; one bus row a MIDI track's rack at most")));
    fields.into_json()
}

fn midi_row() -> Json {
    let mut fields = Fields::new();
    fields.push("id", Json::from(ROW_ID));
    MidiRow::manual(&mut fields);
    fields.into_json()
}

fn core_row() -> Json {
    let mut fields = Fields::new();
    fields.push("id", Json::from(ROW_ID));
    fields.push("kind", Json::from("core"));
    Layer::document(&Layer::DEFAULT, &mut fields);
    fields.push("seed", Json::from("whole number 1 or more: the run of random draws its drift and scatter take, moving with the Core; left out, one no Core holds; one another Core held before the write stays with that Core, else with the first in the song"));
    coresynth::manual(&mut fields);
    fields.into_json()
}

fn effect_row(kind: Kind) -> Json {
    let mut fields = Fields::new();
    fields.push("id", Json::from(ROW_ID));
    Slot::manual(kind, &mut fields);
    if kind.takes_signal() {
        let source = if kind == Kind::Gate { "sidechain source track, not the gate's own, which opens the gate instead of its own input, muted or not" } else { "sidechain source track, muted or not" };
        fields.push(Signal::SOURCE_TRACK, Json::from(format!("whole number 0 to {}: {source}; omit for none", TRACKS - 1)));
        fields.manual(Signal::PRE_EFFECTS, either(false), "the signal is taken before that track's effects");
    }
    fields.into_json()
}

fn clip() -> Json {
    let mut fields = Fields::new();
    fields.push("startBeat", Json::from("number 0 or more: song-relative start beat"));
    fields.push("lengthBeats", Json::from(format!("number above 0, default {BEATS_PER_BAR}: clip length; a clip written with wave.path, wave.upload or a wave.name the song holds, and no lengthBeats, spans the whole sound as it will play, warped as import's ready clip is unless warp or warpBpm is written")));
    fields.push("name", Json::from("the clip's name, default empty"));
    fields.push("notes", listed("MIDI notes, or a pattern object on write (see guide); not with wave", note()));
    fields.push("chords", Json::from("read only: the notes' key, the song's root and scale when the notes fit it nearly as well, any outside it counted, then chords by clip beat; with the track's arp, transposeSemitones or forceKey on, what it plays over the clip follows the same way; left out when nothing sounds"));
    fields.whole("wave", wave);
    fields.into_json()
}

fn note() -> Json {
    let mut fields = Fields::new();
    fields.push("pitch", Json::from("whole number 0 to 127: MIDI note number, 60 is C4"));
    fields.push("startBeat", Json::from("number 0 or more: beats from the clip's start"));
    fields.push("lengthBeats", Json::from("number above 0: note length"));
    fields.manual("velocity", bounded(f64::from(VELOCITY), 1.0..=127.0, true), "how hard the note is struck");
    fields.manual("cents", bounded(0.0, -f64::from(Articulation::MAX_CENTS)..=f64::from(Articulation::MAX_CENTS), false), "fine tune of the note");
    fields.push("mod", Json::from("number -1 to 1: the note's mod value, which a Core's mod keys turn into oscillator levels, pitch offsets, filter cutoff, pan and pulse width; a Core with mod/sampled true takes it as a share of its mod/sample; left out, 0, or the whole of mod/sample"));
    fields.manual("shift", bounded(0.0, -f64::from(Articulation::MAX_SHIFT)..=f64::from(Articulation::MAX_SHIFT), true), "arp shift in semitones, scaled by each oscillator's stepShare; flatten true at a midi row writes it");
    fields.manual("tie", either(false), "continue the preceding note without retriggering");
    fields.manual("slide", either(false), "as tie, gliding over the Core's mono/glideMs");
    fields.into_json()
}

fn wave(fields: &mut Fields) {
    fields.push("name", Json::from("wave-pool filename; saved projects embed the audio"));
    fields.push("path", Json::from("WAV path imported on write; replaced by name"));
    fields.push("upload", Json::from("in place of path, the handle of a .wav sent to /upload, imported on write and released; replaced by name"));
    File::document(&File::new(String::new()), fields);
    let mut span = Fields::new();
    span.push("fromSeconds", Json::from("number 0 or more: span start in the file"));
    span.push("toSeconds", Json::from("number above fromSeconds: span end"));
    span.manual("levelDb", bounded(0.0, -File::DECIBELS..=File::DECIBELS, false), "the span's level");
    fields.push("spans", listed("nonoverlapping file-time spans with independent levels, kept in fromSeconds order; a later one replaces an earlier one where they overlap", span.into_json()));
    let mut ceiling = Fields::new();
    ceiling.push("fromSeconds", Json::from("number 0 or more: where in the file the box starts"));
    ceiling.push("toSeconds", Json::from("number at least 0.01 above fromSeconds: where the box ends"));
    ceiling.manual("levelDb", bounded(0.0, Ceiling::FLOOR..=0.0, false), "the box's top edge: nothing inside it plays louder, both channels and both swings, as the wave view draws the wave after levelDb, spans and fades; a limiter turns just the loudest moments down to touch it, ramping 3 ms in and 12 ms out, spilling at most one ramp past the box");
    fields.push("ceilings", listed("file-time boxes that may overlap, the lowest holding where they do; kept in fromSeconds then toSeconds order", ceiling.into_json()));
    let mut rise = Fields::new();
    rise.push("fromSeconds", Json::from("number 0 to toSeconds: where in the file the level starts to rise from floorDb, at floorDb before; omit fadeIn for none"));
    rise.push("toSeconds", Json::from("number above 0: where it reaches full level, full after; never past fadeOut's fromSeconds"));
    rise.manual("bend", bounded(0.0, -1.0..=1.0, false), "bows the rise, lifting the level sooner above 0, holding it down longer below; 1 is steepest");
    rise.push("floorDb", floor("the level before fromSeconds, where the rise starts"));
    fields.push(Slope::Rise.key(), rise.into_json());
    let mut fall = Fields::new();
    fall.push("fromSeconds", Json::from("number 0 or more: where in the file the level starts to fall, full before; never before fadeIn's toSeconds; omit fadeOut for none"));
    fall.push("toSeconds", Json::from("number fromSeconds or more: where it reaches floorDb, at floorDb after"));
    fall.manual("bend", bounded(0.0, -1.0..=1.0, false), "bows the fall, holding the level longer above 0, dropping sooner below; 1 is steepest");
    fall.push("floorDb", floor("the level the fall reaches at toSeconds and holds after"));
    fields.push(Slope::Fall.key(), fall.into_json());
}

fn floor(about: &str) -> Json {
    Json::from(format!("number {} to {}: {about}; omit for silence", sdk::json::number(*Fade::FLOOR_DB.start()), sdk::json::number(*Fade::FLOOR_DB.end())))
}

fn curve() -> Json {
    let mut fields = Fields::new();
    fields.push("row", lane_row());
    fields.push("param", Json::from(LANE_PARAM));
    fields.push("lfoParam", Json::from("one of amount, startPhase, center: moves that LFO setting instead; omit for param"));
    fields.push("send", Json::from(SEND_LANE));
    let mut node = Fields::new();
    node.push("beat", Json::from("number 0 or more: beats from the song's start"));
    node.push("bar", Json::from("number 1 or more in place of beat: bars from the song's start, 16.5 halfway through bar 16"));
    node.push("value", Json::from("parameter value, overriding the written one; LFO amount/startPhase use 0-1; a stepped key takes the step counted from 0, as the row's lanes list its steps, the nearest one"));
    node.push("valueDb", Json::from("decibels in place of value on a gain lane or a parallel row's band level lane, param bands[B].level, 0 unity; reads give value"));
    node.push("travel", Json::from("number 0 to 1: exact control position for value; a stepped key needs none"));
    node.manual("bend", bounded(0.0, -1.0..=1.0, false), "bows the segment to the next node toward the higher value above 0, the lower below; 1 is steepest; a stepped key takes none");
    fields.push("nodes", listed("beat order; holds first/last values outside the nodes; a stepped key holds each node's step until the next node, then jumps", node.into_json()));
    fields.into_json()
}

fn lfo() -> Json {
    let mut fields = Fields::new();
    fields.push("row", lane_row());
    fields.push("param", Json::from(LANE_PARAM));
    fields.push("send", Json::from(SEND_LANE));
    fields.push("amount", Json::from("number 0 to 1: swing, peak to peak, as a share of the key's range around center: pan 0.35 swings ±0.35, a 0–1 key ±0.175; 0 removes the lane; read with fromBeat and untilBeat samples it"));
    fields.push("center", Json::from("swing centre, in the key's units; on a stepped key 0 to 1 across its steps"));
    fields.push("centerTravel", Json::from("number 0 to 1: exact control position for center"));
    LaneLfo::document(&LaneLfo::blank(Aim::Gain), &mut fields);
    fields.into_json()
}

fn column() -> Json {
    let mut fields = Fields::new();
    fields.manual("deck", bounded(0.0, 0.0..=(DECKS - 1) as f64, true), "which deck the column sits on");
    fields.push("degree", Json::from("whole number 1 to 7: scale degree"));
    PaletteColumn::document(&PaletteColumn::DEFAULT, &mut fields);
    fields.into_json()
}

fn return_object() -> Json {
    let mut fields = Fields::new();
    return_fields(&mut fields, "effect rack; no core rows");
    fields.into_json()
}

fn return_fields(fields: &mut Fields, about: &str) {
    Return::document(&Return::DEFAULT, fields);
    fields.push("rack", rack(about));
    fields.push("curves", listed("automation curves on the rack's rows and gain, one per lane", curve()));
    fields.push("lfos", listed("LFO lanes on the rack's rows and gain, one per lane; it replaces the lane's curve, while lfoParam curves move it", lfo()));
}
