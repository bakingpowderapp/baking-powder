# Feature requests

Ideas for later. Nothing here is scheduled.

## Chord palette: voice leading mode

- A LEAD switch. When on, each chord's upper notes are inverted until the lowest sits in one fixed octave window (for example E3–D#4), so moving between chords only shifts a few notes.
- Bass becomes one note in its own one-octave window, instead of today's doubled bass across MIDI 24–47.
- Inversion still picks the bass note; octave shift moves the window.
- The window is fixed rather than "nearest to the previous chord", so a column always sounds the same in playback and in dragged clips.
- Saved with the song and with chord presets.
- Where: the voicing template in `bp/src/theory.rs` and `PaletteColumn::voice` in `bp/src/project/harmony.rs`; one LEAD pill beside CHORD and HOLD.
- Source: an Ableton MIDI rack ("Ben's Chord Player") that picks each voicing by register band, giving smooth voice leading in every key.
- Open question: one switch for the whole palette, or one per deck.
