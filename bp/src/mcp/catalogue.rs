use super::{BOUNCE, DUCK, EXPORT, FLATTEN_TOOL, HEADROOM, LIBRARY, LISTEN, PURGE, SWELL, object, text};
use sdk::json::Json;

pub const INSTRUCTIONS: &str = include_str!("instructions.md");
pub const GUIDE: &str = include_str!("guide.md");
pub(super) const REVERSE_WAVE: &str = "reverse";
pub(super) const ASK: &str = "If this MCP could be improved, say how in your reply.";
const MOST_INSTRUCTION_BYTES: usize = 4096;
const _: () = assert!(INSTRUCTIONS.len() + 2 + ASK.len() <= MOST_INSTRUCTION_BYTES, "Claude Code keeps only the first 4,096 characters of a server's instructions, so the rest belongs in the guide");

pub(super) fn instructions(asking: bool) -> String {
    if asking { format!("{INSTRUCTIONS}\n\n{ASK}") } else { String::from(INSTRUCTIONS) }
}

#[derive(Clone, Copy)]
enum Shape {
    Text,
    Number,
    Whole,
    Flag,
    List,
    Pairs,
    Pair,
    Any,
}

struct Arg {
    name: &'static str,
    shape: Shape,
    about: &'static str,
    required: bool,
}

#[derive(Clone, Copy)]
enum Effect {
    Reads,
    Keeps,
    Edits,
    Moves,
}

struct Tool {
    name: &'static str,
    about: &'static str,
    args: &'static [Arg],
    effect: Effect,
}

const PATH: Arg = Arg { name: "path", shape: Shape::Text, about: "Zero-based document path, e.g. tracks/2/clips/0; a track's id stands in for its index, as tracks/mq7k/clips/0. Omit for the whole project.", required: false };
const NOTES: Arg = Arg { name: "notes", shape: Shape::Flag, about: "Expand notes; otherwise return folded references.", required: false };
const OUTLINE: Arg = Arg { name: "outline", shape: Shape::Flag, about: "Also fold clips, racks, curves, LFOs and palette beneath path; notes true keeps clips and notes.", required: false };
const SINCE: Arg = Arg { name: "since", shape: Shape::Whole, about: "Return changes since this revision, optionally under path; the reply's now is the current revision. Tracks, and rack rows within each, pair by id: one that moved shows at its path now, was its path then, now moved, and its own changes under that path; one removed shows at tracks/ID or tracks/N/rack/ID, now removed.", required: false };
const READ_REVISION: Arg = Arg { name: "revision", shape: Shape::Whole, about: "Read path as it stood at this revision, among the last 32 kept; write the value back to restore it.", required: false };
const READ_FROM: Arg = Arg { name: "fromBeat", shape: Shape::Number, about: "With untilBeat, sample the knob, gain or send at path across these beats: curves and LFOs combined.", required: false };
const READ_UNTIL: Arg = Arg { name: "untilBeat", shape: Shape::Number, about: "End beat for sampling, after fromBeat.", required: false };
const WRITE_PATH: Arg = Arg { name: "path", shape: Shape::Text, about: "Destination; end appends; omit for the whole project. Beat operations take tracks/N, or every track, return and master.", required: false };
const VALUE: Arg = Arg { name: "value", shape: Shape::Any, about: "Replacement JSON; null removes. Whole projects require kind: project. A rack row sent with the id its rack held stays that row wherever it lands; one without an id is that rack's first row of its kind not otherwise held, a Core first by its seed; any other row is new. A track in a whole project or tracks list likewise stays the track of its id, and one without an id is the song's first track of its kind not otherwise held, one of its own name first; any other track is new.", required: false };
const EDITS: Arg = Arg { name: "edits", shape: Shape::List, about: "Ordered writes as one undo step. Each has one operation: value, scale, transpose, fit, insert, remove, copy, cut, join, duplicate, move, match, flatten, quantize, double, halve, reverse or chords, with its arguments. A later path, sourceTrack or follows uses the numbering earlier edits left, an operation first settling earlier edits where it acts as the app keeps them, a track's id naming that track wherever it moved; the reply warns where that changed which track, clip or list item it meant.", required: false };
const WRITE_DETAILS: Arg = Arg { name: "details", shape: Shape::Flag, about: "Include paths, project totals and individual import/preset/pattern confirmations.", required: false };
const SCALE: Arg = Arg { name: "scale", shape: Shape::Number, about: "Multiply curve values, or clip/track velocities and wave levels (factor above 0, clamped to 1–127 and ±24 dB).", required: false };
const TRANSPOSE: Arg = Arg { name: "transpose", shape: Shape::Whole, about: "Semitones for a clip, a track or, with no path, the whole song's notes, root moving too and waves left alone. A note that would pass pitch 0–127 keeps its pitch, as the app's octave buttons keep it, and a wave clamps at ±24, the reply saying so; the whole song is refused then, as the app's transpose is.", required: false };
const FIT: Arg = Arg { name: "fit", shape: Shape::Pair, about: "[lowest, highest] pitches spanning twelve or more, for a clip, a track or, with no path, the whole song: notes outside move by octaves to the nearest pitch inside, pitch classes kept, doubles dropped.", required: false };
const INSERT: Arg = Arg { name: "insert", shape: Shape::Any, about: "Beats of silence at fromBeat, splitting clips, shifting later content; or a track object at tracks/N, renumbering references; or a row object at a rack row, the rows below moving down with their lanes, or at a parallel row's band, as tracks/0/rack/1/bands/0, last in that band; a row keeps the id sent with it unless another row holds it.", required: false };
const REMOVE: Arg = Arg { name: "remove", shape: Shape::Number, about: "Beats to delete at fromBeat, splitting clips and shifting later content earlier.", required: false };
const COPY: Arg = Arg { name: "copy", shape: Shape::Any, about: "Beats from fromBeat to paste at toBeat, overwriting; curves, those on LFO settings too, repeat with each copy unless automationLock. Or, at a rack, as tracks/1/rack, a row of another rack, as tracks/0/rack/2, or a list of rows of one rack: their effect rows, a parallel row with its chain, copy there together in rack order, last, each with a fresh id and its lanes unless automationLock, as dragging a row's grip, or one of several picked rows, onto a track does in the app; the rows copied stay as they were.", required: false };
const CUT: Arg = Arg { name: "cut", shape: Shape::Any, about: "A song beat, or a list of them: the clip under each splits in two at tracks/N, or on every track, as holding a clip does in the app.", required: false };
const JOIN: Arg = Arg { name: "join", shape: Shape::Any, about: "Beats from fromBeat to merge into one clip per track, notes shifted; audio not playing on from one wave bounces into a new one, as ⌘J does. Or, with no path, a list of clip paths, as ⌘J on clips picked in the app: two or more on a track join along it, a lone audio clip bounces unless it plays its whole wave, and lone MIDI clips on two tracks or more stack onto the topmost.", required: false };
const DUPLICATE: Arg = Arg { name: "duplicate", shape: Shape::Flag, about: "At tracks/N, insert a copy after the track, a group with its members, renumbering references; at tracks/N/clips/K, lay the clip again right after itself.", required: false };
const MOVE: Arg = Arg { name: "move", shape: Shape::Any, about: "At tracks/N or a rack row, the index it moves to, at tracks/N a track's id standing in for its index: a group takes its members, a parallel row its bands' rows, track references renumber, and a row's lanes follow it. At a rack row, a band of the same rack instead, as tracks/0/rack/1/bands/0, puts it last in that band, and another rack, as tracks/1/rack or tracks/mq7k/rack, moves an effect row there, last, its lanes and id with it.", required: false };
const MATCH: Arg = Arg { name: "match", shape: Shape::Flag, about: "At an audio clip, give its fadeIn, fadeOut, level spans, ceilings, semitones and cents to every clip on its track that sounds like it; at a sidechain row, give its settings to every sidechain row taking the signal from the same track.", required: false };
const FLATTEN: Arg = Arg { name: "flatten", shape: Shape::Flag, about: "At a midi row with its arp on, print the notes the row sends, as they play, into the track's clips and switch the arp off, as FLATTEN on the row's face, always on the row's own track; refused, with the words the row's FLATTEN cell shows, on any track holding more than one Core, which the flatten tool still turns into audio whole, at a row that does not play the track's Core or that sits in bus 1, below row 0, while bus 2 holds a midi row, and at a row bypassed or with its arp off, as manual path guide find flatten tells.", required: false };
const QUANTIZE: Arg = Arg { name: "quantize", shape: Shape::Number, about: "A grid in beats, as 0.25 for sixteenths: snap the start and end of each note of a MIDI clip, a track or, with no path, the whole song to it, as quantize in the piano roll.", required: false };
const DOUBLE: Arg = Arg { name: "double", shape: Shape::Flag, about: "At a MIDI clip, double its length, its notes stretching with it; with the next clip in the way it ends there, notes cut at that end.", required: false };
const HALVE: Arg = Arg { name: "halve", shape: Shape::Flag, about: "At a MIDI clip, halve its length, its notes shrinking with it; lengths and positions stop at one tick.", required: false };
const REVERSE: Arg = Arg { name: "reverse", shape: Shape::Flag, about: "At a MIDI clip, turn its notes back to front in time, the last heard first.", required: false };
const CHORDS: Arg = Arg { name: "chords", shape: Shape::Flag, about: "At a MIDI clip, replace its notes with chords, the notes each bar strikes gathered into one chord held until the next.", required: false };
const WRITE_FROM: Arg = Arg { name: "fromBeat", shape: Shape::Number, about: "Source beat for insert, remove, copy or join; with transpose, scale, fit or quantize, only notes or nodes from this song beat.", required: false };
const WRITE_UNTIL: Arg = Arg { name: "untilBeat", shape: Shape::Number, about: "With transpose, scale, fit or quantize, only notes or nodes before this song beat.", required: false };
const ABOVE: Arg = Arg { name: "above", shape: Shape::Number, about: "With transpose, scale, fit or quantize, only notes above this pitch; keeps a bass below it.", required: false };
const BELOW: Arg = Arg { name: "below", shape: Shape::Number, about: "With transpose, scale, fit or quantize, only notes below this pitch.", required: false };
const PICKED: Arg = Arg { name: "picked", shape: Shape::Flag, about: "With transpose, scale, fit or quantize at the open clip, only the notes picked in the app.", required: false };
const WRITE_TO: Arg = Arg { name: "toBeat", shape: Shape::Number, about: "Destination beat for copy.", required: false };
const COPIES: Arg = Arg { name: "copies", shape: Shape::Whole, about: "Copies laid after the source passage: 1–1024, default 1.", required: false };
const UNCHANGED: Arg = Arg { name: "unchangedSince", shape: Shape::Whole, about: "Refuse if the written paths, those a folded line or a copy of rows copies from, or what a preset loaded or a rack, row or kind written there replaces, changed since this revision, each track compared with itself by id wherever it now sits, or if a track a written path, follows, sourceTrack, move, join clip, copied row or folded line names by index, or a rack row a written path, a copy or a written curve's or LFO's row names by index, sat at another index then or was added since, rows paired by id; a track named by id is judged wherever it moved, and changes elsewhere are counted in the reply. A revision not kept, as one from before the app reopened, refuses too.", required: false };
const PREVIEW: Arg = Arg { name: "preview", shape: Shape::Flag, about: "Report what the write would do, up to 40 changed paths with their values before and after, what would land elsewhere, be dropped or be kept differently, and the revision to guard it, without writing.", required: false };
const REVISION: Arg = Arg { name: "revision", shape: Shape::Whole, about: "Undo only this write, on its own tracks and rack rows wherever they now sit, followed by id: a track or row it moved goes back beside those it sat by, one it added goes and one it removed returns; omit to undo the last edit by anyone.", required: false };
const ROW: Arg = Arg { name: "row", shape: Shape::Text, about: "Rack kind, e.g. midi, core, compressor or eq; path then addresses keys within that kind.", required: false };
const MANUAL_PATH: Arg = Arg { name: "path", shape: Shape::Text, about: "Document path, path within row, or guide for conventions. Omit for all keys.", required: false };
const SIFT: Arg = Arg { name: "find", shape: Shape::Text, about: "Match every word against keys or lines, case-insensitively; a rack row's keys are searched with row or a row's path.", required: false };
const BEAT: Arg = Arg { name: "beat", shape: Shape::Number, about: "Start beat; defaults to the start mark. At or past firmEndBeat, the song end, it goes to the last grid line before it, and with untilBeat it is refused.", required: false };
const UNTIL: Arg = Arg { name: "untilBeat", shape: Shape::Number, about: "Set loop from beat to this beat, pulled back to firmEndBeat past it. Omit to retain the loop.", required: false };
const FOLDER: Arg = Arg { name: "path", shape: Shape::Text, about: "Browser folder or file, absolute or folder-prefixed, e.g. Instruments/Sequences. Omit to list roots or search all.", required: false };
const DEEP: Arg = Arg { name: "deep", shape: Shape::Flag, about: "Include subfolders' entries at every level, shallowest first.", required: false };
const DEPTH: Arg = Arg { name: "depth", shape: Shape::Whole, about: "Levels to list or search below path, or below each browser folder: 1 is the top level alone. Default 1, or every level with deep, find or kind. The reply's deeper counts last-level folders with more inside.", required: false };
const FIND: Arg = Arg { name: "find", shape: Shape::Text, about: "Match every word in names/descriptions at every level, case-insensitively, shallowest first; folder names are matched however many files there are.", required: false };
const KIND: Arg = Arg { name: "kind", shape: Shape::Text, about: "Filter at every level: wave, midi, preset, project or folder; folder walks folders alone and reads no file.", required: false };
const HEARTED: Arg = Arg { name: "hearted", shape: Shape::Flag, about: "List only the hearted files, everywhere or under path; find and kind narrow them.", required: false };
const HEART: Arg = Arg { name: "hearted", shape: Shape::Flag, about: "False takes the heart away; default true.", required: false };
const ADD: Arg = Arg { name: "add", shape: Shape::Flag, about: "Open a folder prompt in the app asking the user to allow the folder at path, a file's own folder when path is a file, or to pick one, which joins the browser folders; replies at once while the prompt waits for the user. One shows at a time, later asks waiting behind it; a folder already added, or asked and unanswered, opens none. read at folderPrompt lists each ask's state: waiting, open, picked or cancelled.", required: false };
const WITHIN: Arg = Arg { name: "at", shape: Shape::Text, about: "A path inside the .json or MIDI file at path, as read's path takes it, e.g. tracks/3/clips, tracks/mq7k/rack/2 or master/curves: that part alone, folding only beneath it. A folded line's path goes here.", required: false };
const SHELF_OUTLINE: Arg = Arg { name: "outline", shape: Shape::Flag, about: "Also fold clips, racks, curves, LFOs and palette beneath at; notes true keeps clips and notes.", required: false };
const FILE: Arg = Arg { name: "path", shape: Shape::Text, about: "File or subfolder path from library.", required: true };
const LOVED: Arg = Arg { name: "path", shape: Shape::Text, about: "File path from library; folders take no heart.", required: true };
const WAVE: Arg = Arg { name: "path", shape: Shape::Text, about: ".wav path from library; or pass upload.", required: false };
const UPLOADED: Arg = Arg { name: "upload", shape: Shape::Text, about: "In place of path, for a .wav outside the browser's folders, with no folder prompt: the handle a POST of the file's bytes replies with as upload, as curl --data-binary @vocals.wav 'http://127.0.0.1:9393/upload?name=vocals.wav' on the default port. The sound takes the uploaded name, folders before it dropped, and a tempo in it warps the clip as a file's does. An upload is 1 GB at most; the app holds 8 in memory, 1 GB in all, dropping the oldest, and releases each once imported.", required: false };
const NAME: Arg = Arg { name: "name", shape: Shape::Text, about: "New name without a folder, a file's ending in its own extension, as the browser's rename keeps it.", required: true };
const TO: Arg = Arg { name: "to", shape: Shape::Text, about: "Destination within a browser folder; created if missing.", required: true };
const SAVE_TO: Arg = Arg { name: "path", shape: Shape::Text, about: "New .json in a browser folder; omit to save the current file wherever it lives. With fetch true, the file's name alone, as song.json, folders before it dropped.", required: false };
const PRESET: Arg = Arg { name: "preset", shape: Shape::Text, about: "A path in the song to save as a preset at path, leaving the song as it is: a rack row like tracks/0/rack/2 for that row with its LFO lanes, a parallel row with its bands' rows too, or tracks/0, returns/0 or master for the whole rack with them.", required: false };
const EFFECTS: Arg = Arg { name: "effects", shape: Shape::Flag, about: "With preset at a track, save its effects alone, the midi and Core rows left out.", required: false };
const DESCRIPTION: Arg = Arg { name: "description", shape: Shape::Text, about: "Needed with preset: twelve words at most saying what the sound is, never naming gear, a brand or how it was made.", required: false };
const OVERWRITE: Arg = Arg { name: "overwrite", shape: Shape::Flag, about: "With preset, replace a preset already at path; any other file there still refuses.", required: false };
const COPY_SAVE: Arg = Arg { name: "copy", shape: Shape::Flag, about: "Write a copy at path; the open project keeps its own file. A save with fetch true is always one.", required: false };
const SAVE_FETCH: Arg = Arg { name: "fetch", shape: Shape::Flag, about: "Hold the .json in the app instead of writing it to disk, as export's fetch does, so it needs no browser folder and no folder prompt; needs path, its name. It is always a standalone copy of the project as it stands, every sound in it, with or without copy: the open project keeps its own file and name, and nothing on disk is written. With preset, the preset is held instead. The reply gives the size and a curl command, a plain GET of its URL on this server, which saves it anywhere, as curl -o ~/Desktop/song.json 'http://127.0.0.1:9393/fetch/5d0c93ab17e2/song.json'. The last 8 held files stay, 1 GB in all with the newest always kept, so only about two copies of a song heavy with audio: fetch each before holding more, as the reply names any held file it displaced.", required: false };
const EXPORT_TO: Arg = Arg { name: "path", shape: Shape::Text, about: "New .wav or .mid in a browser folder; with fetch true, the file's name alone, as loop.wav, folders before it dropped.", required: true };
const FETCH: Arg = Arg { name: "fetch", shape: Shape::Flag, about: "Hold the file in the app instead of writing it to disk, so it needs no browser folder and no folder prompt: the reply gives its size and a curl command saving it under its name, a plain GET of its URL on this server, which saves it anywhere, as curl -o ~/Desktop/loop.wav 'http://127.0.0.1:9393/fetch/5d0c93ab17e2/loop.wav'. The last 8 held files stay in memory, 1 GB in all with the newest always kept, fetched as often as wanted until newer ones displace them; a reply names the held files its own displaced, so GET each before holding more than fits.", required: false };
const RENDER_FROM: Arg = Arg { name: "fromBeat", shape: Shape::Number, about: "Start beat; needs untilBeat. WAV: omit both for the loop, else the whole song; 0 to endBeat is the whole song, loop or not. MIDI, or a WAV of one clip: crops to them; omit both for the whole.", required: false };
const RENDER_UNTIL: Arg = Arg { name: "untilBeat", shape: Shape::Number, about: "End beat, after fromBeat; endBeat is the song end.", required: false };
const CLIP: Arg = Arg { name: "clip", shape: Shape::Any, about: "For MIDI: a clip path like tracks/0/clips/2, a track path like tracks/0, a clip object with notes, or a list of these, one MIDI track each. Omit for every track. For WAV: one audio clip's path, written alone as heard, without its track's rack.", required: false };
const BPM: Arg = Arg { name: "bpm", shape: Shape::Number, about: "Tempo written into the .mid; defaults to the song's.", required: false };
const KEEP: Arg = Arg { name: "track", shape: Shape::Any, about: "For a WAV of the song: the tracks to keep, an index, an id, a path like tracks/3 or tracks/mq7k, or a list of them, exactly as soloing them in the app: a group keeps its members, a member is heard through its group's rack and fader with the group's other members silent, and a track muted in the song stays silent. Every other track is left out as exclude leaves one out, still keying any gate, sidechain or space row that takes its signal; the reply names each that does. The song stays as it is.", required: false };
const EXCLUDE: Arg = Arg { name: "exclude", shape: Shape::Any, about: "Tracks to leave out of this render, an index, an id, a path like tracks/3 or tracks/mq7k, or a list of them, exactly as muting them in the app: leaving out a group leaves out its members, and a member left out is gone from its group's sound. A track left out reaches neither the master, its group nor its sends, yet a gate, sidechain or space row taking its signal still hears all of it, so a pump it drives stays; the reply names each that does. The song's own solos stay, and the reply names any that thin the render. The song stays as it is. Never with track.", required: false };
const REPEAT: Arg = Arg { name: "repeat", shape: Shape::Whole, about: "For a WAV of the song: play the span this many times end to end in one file, as the app loops it, tails ringing over each join, the export's own ending once after the last. Without fromBeat and untilBeat it repeats the loop, else the whole song. Default 1; a long render nears the 600 s reply limit.", required: false };
const PCM: Arg = Arg { name: "pcm", shape: Shape::Flag, about: "For a .wav: the same 24-bit samples under a plain PCM header, for readers that refuse WAVE_FORMAT_EXTENSIBLE, as Python's wave does.", required: false };
const SWELL_CLIP: Arg = Arg { name: "clip", shape: Shape::Text, about: "The clip to swell, a path like tracks/0/clips/2; omit for the app's one selected clip.", required: false };
const REVERSE_CLIP: Arg = Arg { name: "clip", shape: Shape::Text, about: "The audio clip to turn back to front, a path like tracks/0/clips/2.", required: true };
const FLATTEN_TRACK: Arg = Arg { name: "track", shape: Shape::Any, about: "The tracks to turn into audio: an index, an id, a path like tracks/3 or tracks/mq7k, or a list of them; omit for the tracks picked in the app, as the button takes them, groups and tracks with nothing to render passed over.", required: false };
const DUCK_ROW: Arg = Arg { name: "row", shape: Shape::Text, about: "The sidechain row, a path like tracks/2/rack/3, returns/0/rack/1 or master/rack/0; omit for the row read gives as openRow.", required: false };
const LISTEN_FROM: Arg = Arg { name: "fromBeat", shape: Shape::Number, about: "Start beat; requires untilBeat. Omit both for the whole song.", required: false };
const LISTEN_UNTIL: Arg = Arg { name: "untilBeat", shape: Shape::Number, about: "End beat, greater than fromBeat.", required: false };
const ALONE: Arg = Arg { name: "track", shape: Shape::Any, about: "Tracks to solo, exactly as in the app: an index, an id, a path like tracks/3 or tracks/mq7k, or a list of them; a group keeps its members, a member is heard through its group's rack and fader with the group's other members silent, and a track muted in the song stays silent unless unmute names it too. Every other track is left out as exclude leaves one out, still keying any gate, sidechain or space row that takes its signal; flags names each that does. Omit for the mix and per-track measurements.", required: false };
const UNMUTE: Arg = Arg { name: "unmute", shape: Shape::Any, about: "Tracks to hear though they are muted in the song, an index, an id, a path like tracks/3 or tracks/mq7k, or a list of them, exactly as unmuting them in the app, for this listen alone: named with track too, a muted track is heard alone; on a mix it joins the mix and the tracks measured, and with return it feeds its sends; against renders that revision unmuted alike. A group named is unmuted itself, its own muted members staying silent, and a member whose group is muted stays silent unless the group is named too; flags names each such mute, and each track named that is not muted or that track or the song's solos leave out. The song, its mute and its revisions stay as they are. Never a track exclude leaves out.", required: false };
const CORE: Arg = Arg { name: "row", shape: Shape::Whole, about: "With track naming one track, hear one Core row of that track alone, as soloing a Core in the rack: its number in the track's rack, the track's effects passed over.", required: false };
const CORE_EFFECTS: Arg = Arg { name: "effects", shape: Shape::Flag, about: "With row, keep the track's effects after the Core heard alone.", required: false };
const RETURN: Arg = Arg { name: "return", shape: Shape::Whole, about: "Solo one return, 0–15, fed by every send; nothing else sounds. A track muted in the song feeds it nothing unless unmute names it, nor does one the song's solos silence; flags says which. Omit for the mix.", required: false };
const SPANS: Arg = Arg { name: "spans", shape: Shape::Pairs, about: "Up to 64 [fromBeat, untilBeat] pairs, e.g. [[0,8],[8,16]], inside the render, reported in this order; edges fall on 10 ms hops, so a slice or a gap measures alone, but for dynamics, gathered per render block, which can take in up to about 85 ms beyond each edge.", required: false };
const AGAINST: Arg = Arg { name: "against", shape: Shape::Whole, about: "Also render this revision, among the last 32 kept, and subtract it sample by sample; null reports the difference, peakDb -120 a full null.", required: false };
const LISTEN_DETAILS: Arg = Arg { name: "details", shape: Shape::Flag, about: "Include bars even with spans, and dynamics with no reduction.", required: false };
const LISTEN_TO: Arg = Arg { name: "path", shape: Shape::Text, about: "Also keep the render as a new .wav in a browser folder, for the user to hear; with fetch true, its name alone.", required: false };
const LISTEN_FETCH: Arg = Arg { name: "fetch", shape: Shape::Flag, about: "Hold the .wav that path or difference names in the app instead of writing it to disk, as export's fetch does: the reply's wav is then its URL on this server, wavBytes its size, wavHeld how long it stays, and displaced the URLs of older held files it pushed out, which then fail; a plain GET saves it anywhere, as curl -o ~/Desktop/mix.wav 'http://127.0.0.1:9393/fetch/5d0c93ab17e2/mix.wav'.", required: false };
const LISTEN_PREVIEW: Arg = Arg { name: "preview", shape: Shape::Flag, about: "Also return the render as audio in the reply, for a client that can hear it.", required: false };
const DIFFERENCE: Arg = Arg { name: "difference", shape: Shape::Text, about: "With against, a new .wav in a browser folder that keeps this render less that revision's: everything that changed, for the user to hear; with fetch true, its name alone.", required: false };
const CEILING: Arg = Arg { name: "ceilingDb", shape: Shape::Number, about: "The true peak the master may reach before its clamp, -60 to 0 dB; default 0, full scale; -1 before uploading a song.", required: false };

const TOOLS: &[Tool] = &[
    Tool { name: "read", about: "Read project state, selection and transport; whole reads include revision, path reads give it after the value, and projectPath and projectName tell which file is open; fuse tells what tripped the fuse and stopped playback, until play starts again. Notes fold unless requested or path enters clips; default large reads auto-outline; folding stays beneath path, so a folded line's path reads it whole. Absent keys report defaults, as do the items of a left-out list of set length, as a row's bands/0, and write takes them as stored keys. fromBeat and untilBeat sample a modulated key.", args: &[PATH, NOTES, OUTLINE, SINCE, READ_REVISION, READ_FROM, READ_UNTIL], effect: Effect::Reads },
    Tool { name: "write", about: "Replace JSON or apply an operation as one undo step. For presets, wave paths and uploads, and note patterns, see manual path guide.", args: &[VALUE, WRITE_PATH, EDITS, SCALE, TRANSPOSE, FIT, INSERT, REMOVE, COPY, CUT, JOIN, DUPLICATE, MOVE, MATCH, FLATTEN, QUANTIZE, DOUBLE, HALVE, REVERSE, CHORDS, WRITE_FROM, WRITE_UNTIL, WRITE_TO, COPIES, ABOVE, BELOW, PICKED, UNCHANGED, PREVIEW, WRITE_DETAILS], effect: Effect::Edits },
    Tool { name: "manual", about: "Key types, ranges and defaults; narrow with path, row or find. Large sections fold.", args: &[MANUAL_PATH, ROW, SIFT], effect: Effect::Reads },
    Tool { name: "play", about: "Start playback from beat or the start mark, restarting if playing; untilBeat sets a repeating loop. The master passing +12 dB, or a row putting out a broken number, trips the fuse: the sound fades, playback stops and read's fuse names the cause; see manual path guide find fuse trips.", args: &[BEAT, UNTIL], effect: Effect::Edits },
    Tool { name: "stop", about: "Stop playback.", args: &[], effect: Effect::Edits },
    Tool { name: "undo", about: "Undo an edit; a revision undo keeps later edits and refuses conflicts.", args: &[REVISION], effect: Effect::Edits },
    Tool { name: "redo", about: "Redo the last undone edit.", args: &[], effect: Effect::Edits },
    Tool { name: LIBRARY, about: "Browse, search or read files. MIDI parts are writable clips. A project .json reads whatever its size, as its document: each wave told by seconds and sampleFormat in place of its samples, saved versions left out, leftOut saying so; a large document outlines as read's does, so start there, then give a folded line's path as at for that part whole; notes true gives all of it whole. Entries are relative to their folder. Listings go level by level, capped at 200 entries and 100,000 files or folders walked; narrow path, find or depth. A walk or file read still running after 120 s is refused; path, depth or kind walks less.", args: &[FOLDER, WITHIN, DEEP, DEPTH, FIND, KIND, HEARTED, NOTES, SHELF_OUTLINE, ADD], effect: Effect::Reads },
    Tool { name: "import", about: "Import a WAV, by path from a browser folder or, from anywhere else, by upload with no folder prompt; returns metadata and a ready clip, warped to the song when the file's name or length gives its tempo. write also imports a clip's wave.path or wave.upload.", args: &[WAVE, UPLOADED], effect: Effect::Edits },
    Tool { name: "heart", about: "Heart a file under a browser folder, as the browser's heart does. Hearts outlive the session; library marks them.", args: &[LOVED, HEART], effect: Effect::Edits },
    Tool { name: "rename", about: "Rename a file or subfolder within a browser folder.", args: &[FILE, NAME], effect: Effect::Moves },
    Tool { name: "move", about: "Move a file or subfolder within browser folders.", args: &[FILE, TO], effect: Effect::Moves },
    Tool { name: "trash", about: "Trash a file or subfolder within a browser folder; replies once it is in the trash.", args: &[FILE], effect: Effect::Moves },
    Tool { name: "save", about: "Save project, waves and versions; copy true leaves the project on its own file, and fetch true holds such a copy in the app for a GET, needing no browser folder. New paths make missing folders and never touch Factory or overwrite a file, but a preset with overwrite true. preset saves a rack row or a rack as a preset instead, with a description. Replies once the file is written or held.", args: &[SAVE_TO, COPY_SAVE, SAVE_FETCH, PRESET, EFFECTS, DESCRIPTION, OVERWRITE], effect: Effect::Edits },
    Tool { name: EXPORT, about: "Export WAV, of the song or one audio clip, or MIDI from clips, tracks or the whole song, one MIDI track each; returns once written. A WAV of the song stops playback; its reply tells the tracks kept or left out, any solo in the song that thins it without track, the repeats and the seconds written. A WAV render that trips the fuse writes nothing and is refused, naming the bar and the cause; see manual path guide find fuse trips. Makes missing folders; cannot overwrite files or target Factory.", args: &[EXPORT_TO, FETCH, CLIP, BPM, RENDER_FROM, RENDER_UNTIL, KEEP, EXCLUDE, REPEAT, PCM], effect: Effect::Edits },
    Tool { name: SWELL, about: "As SWELL in the app: render one clip alone through its track's instrument and rack from its start until 30 s after its end, drop the clip's body, keep the tail that rang after it, trailing silence under -60 dB dropped, reversed, as one audio clip ending exactly where the clip started. The clip is gone; the track turns audio with its rack cleared, keeping its name, mix and other clips. The swell opens with a 5 ms fade-in, starting no earlier than beat 0 or the end of the clip before it. Needs room before the clip, and on a MIDI track the clip alone. One undo step; returns once it lands. A render that trips the fuse is refused, naming the bar and the cause; see manual path guide find fuse trips.", args: &[SWELL_CLIP], effect: Effect::Edits },
    Tool { name: FLATTEN_TOOL, about: "As FLATTEN in the app's header, turn tracks into audio; write's flatten is another, printing a midi row's arp into notes. Each track renders alone, with the notes of the tracks it follows, through its instrument and rack, from its first clip to its last and on through its tail, and that one audio clip takes the place of its clips: the track turns audio with its rack, follows and lanes cleared, keeping its name, mix, gain and send lanes and group, so it plays as before. Refused for a group named, or a track named with no clips on it or on a track it follows. One undo step a track; returns once the last lands, naming each track turned audio and the clip it holds, and apart, each whose render failed or tripped the fuse, with the bar and the cause, left as it was while the rest flatten. See manual path guide find flatten.", args: &[FLATTEN_TRACK], effect: Effect::Edits },
    Tool { name: PURGE, about: "As PURGE in the app's header: remove every audio and MIDI track with no clips that follows none with clips, then every group left without members; a track stays while a staying track, return or master takes its signal. See manual path guide. One undo step.", args: &[], effect: Effect::Edits },
    Tool { name: BOUNCE, about: "As BOUNCE in the app's header: render the song over the time selection, read's selectionStartBeat to selectionEndBeat, or else the loop, as heard with its solos and mutes but without master's rack, fader and lanes, cut at the span's end, into one clip on a new audio track named Master Bounce, numbered when taken, its sound kept in the song. The track lands right after the one soloed track, joining its group, whose processing the render then leaves out; after a soloed group's members; else last. Refused, as the app hides BOUNCE, with neither a selection nor a loop, or with 64 tracks. Stops playback; one undo step; returns once it lands, naming any track soloed in the song and counting the tracks it leaves out. A render that trips the fuse is refused, naming the bar and the cause; see manual path guide find fuse trips.", args: &[], effect: Effect::Edits },
    Tool { name: REVERSE_WAVE, about: "As REV in the wave view: turn one audio clip's sound, as heard, back to front onto a new wave of its own. A MIDI clip's notes take write reverse. See manual path guide. One undo step.", args: &[REVERSE_CLIP], effect: Effect::Edits },
    Tool { name: DUCK, about: "As FLATTEN in a sidechain row's DUCK section: print the duck the row makes over the song as one curve into its track's, return's or master's gain lane, or, for a row in a parallel row's band, into that band's level lane alone, then bypass the row. One undo step; returns once it lands, naming the lane, the band, its nodes and what became of the row. A render that trips the fuse is refused, naming the bar and the cause. See manual path guide find Sidechain flatten.", args: &[DUCK_ROW], effect: Effect::Edits },
    Tool { name: LISTEN, about: "Render and measure loudness, peaks, stereo, bands, dynamics and flags, per track, return and bar or span; spans add peakBeat and hits, each where its attack starts, its peak and its brightness; against nulls the render with a revision's; path or difference keeps a .wav, in a browser folder or, with fetch true, held for a GET; preview returns up to 30 s of the render as audio. A mix listen also meters each track and return, taken before the master; a mix, exclude or return keeps the song's own solos, flags naming them. A render that trips the fuse is refused, naming the bar and the cause. Playback keeps running. See manual path guide.", args: &[LISTEN_FROM, LISTEN_UNTIL, ALONE, EXCLUDE, UNMUTE, CORE,CORE_EFFECTS, RETURN, SPANS, AGAINST, LISTEN_DETAILS, LISTEN_TO, DIFFERENCE, LISTEN_FETCH, LISTEN_PREVIEW], effect: Effect::Keeps },
    Tool { name: HEADROOM, about: "Lower the faders evenly until the master's true peak, the peak between samples, is at or under ceilingDb: render the beats, measure the master before its clamp, and take what is over off every fader feeding the master, each track outside a group and each group, so the mix keeps its balance and only its level drops; a group member's sends drop alike. A song at or under ceilingDb is left as it is. Renders again and corrects, 5 renders at most. One undo step, as a write of those gains; returns once it lands, with the dB taken off, the renders taken, the master's sample peak and true peak before and after, each gain, and each row that answers to level after a moved fader, where the balance may have shifted, or that the balance is unchanged; a track soloed in the song thins the measure, as the app plays it, and the reply names it. A render that trips the fuse, a master past +12 dB, is refused, naming the bar and the cause, and moves no fader. See manual path guide.", args: &[LISTEN_FROM, LISTEN_UNTIL, CEILING], effect: Effect::Edits },
];

pub(super) fn known(name: &str) -> bool {
    TOOLS.iter().any(|tool| tool.name == name)
}

pub(super) fn edits(name: &str) -> bool {
    TOOLS.iter().any(|tool| tool.name == name && matches!(tool.effect, Effect::Edits | Effect::Moves))
}

pub(super) fn listed() -> Json {
    Json::Array(TOOLS.iter().map(|tool| object(vec![("name", text(tool.name)), ("description", text(tool.about)), ("inputSchema", schema(tool)), ("annotations", annotations(tool.effect))])).collect())
}

fn annotations(effect: Effect) -> Json {
    object(vec![("readOnlyHint", Json::Bool(matches!(effect, Effect::Reads))), ("destructiveHint", Json::Bool(matches!(effect, Effect::Moves))), ("openWorldHint", Json::Bool(false))])
}

fn schema(tool: &Tool) -> Json {
    let properties = tool.args.iter().map(|arg| (String::from(arg.name), shape(arg))).collect();
    let required = tool.args.iter().filter(|arg| arg.required).map(|arg| text(arg.name)).collect();
    object(vec![("type", text("object")), ("properties", Json::Object(properties)), ("required", Json::Array(required))])
}

fn shape(arg: &Arg) -> Json {
    let mut fields = match arg.shape {
        Shape::Text => vec![("type", text("string"))],
        Shape::Number => vec![("type", text("number"))],
        Shape::Whole => vec![("type", text("integer"))],
        Shape::Flag => vec![("type", text("boolean"))],
        Shape::List => vec![("type", text("array")), ("items", object(vec![("type", text("object"))]))],
        Shape::Pairs => vec![("type", text("array")), ("items", object(vec![("type", text("array")), ("items", object(vec![("type", text("number"))])), ("minItems", Json::Number(2.0)), ("maxItems", Json::Number(2.0))]))],
        Shape::Pair => vec![("type", text("array")), ("items", object(vec![("type", text("number"))])), ("minItems", Json::Number(2.0)), ("maxItems", Json::Number(2.0))],
        Shape::Any => Vec::new(),
    };
    fields.push(("description", text(arg.about)));
    object(fields)
}
