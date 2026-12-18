# Notable commits

Commits worth finding again, chiefly the one to restore a removed control from.

To bring a control back, read its file at the archive, e.g. `git show d442659:fx/src/params/chorus.rs`, and port what it needs.

- d442659, 2026-12-12: the archive. Motion split into Chorus, Flanger and Phaser with the sound unchanged and every feature kept but one: a row mixing kinds across its bands, which c311d16 has. Restore any trimmed control from here.
- 26538b4, 2026-12-12: the Chorus trim. Vintage and Spatial modes and fixed filter switches went; fixed values that shaped saved rows became knobs. a1230fc restored most of it; see Still trimmed.
- 0249c85, 2026-12-12: the Flanger trim. MODE, POLARITY, DRY, Triangle and Log went; the loop's fixed filters became FEEDBACK LOW CUT and HIGH CUT. 46912b1 restored all of it, keeping those two knobs.
- 6758deb, 2026-12-12: the Phaser trim. SHAPE, Parallel routing, RIGHT OFFSET, WIDTH, DRY and VINTAGE went; the fixed ceiling became CEILING. 0a04bd5 and a34b6d1 restored all but Parallel routing.
- 5bd54e0, 2026-12-12: the Phaser's soft cap moved from each band onto the band sum, so bands can no longer add past it.
- 78c6fc9, 2026-12-12: the Chorus resonance runaway fix. The Chorus trim removed its guards, as no 24 dB or line filter could ring; a1230fc keeps it so. Restore them from here with any filter that rings again.
- d77a8cb, 2026-12-12: CLAUDE.md's History rule, now rule 28, naming the three trims, the archive and this file.
- 0a04bd5, 2026-12-13: the Phaser's DRY restored, with the bands' shared kept-dry mix.
- a34b6d1, 2026-12-13: the Phaser's eight SHAPEs, VINTAGE with DRIVE, RIGHT OFFSET and WIDTH restored.
- 46912b1, 2026-12-13: the Flanger's MODE, with Standard, Thru-zero, Vintage and Tape, POLARITY, DRY, Triangle and Log restored; LOW CUT and HIGH CUT now also shape the Vintage and Tape loops.
- b693b8b, 2026-12-13: the Flanger's Tape feedback held under its filters' peak gain, so its loop can no longer self-oscillate.
- a1230fc, 2026-12-13: the Chorus's Vintage and Spatial modes restored, with FILTER 1 TYPE, SLOPE and RES, and FILTER 2 ON, TYPE and SLOPE.

## Still trimmed

- Chorus FILTER 2 RES and Q, and FILTER 1 resonance at 24 dB, where RES now acts at 12 dB only: restore from 78c6fc9, guards included, as the archive's unguarded filters run away.
- Chorus values the archive's modes set, Classic and DUAL forcing a sine, Ensemble at 120% level and CROSSFADE at 100%: 26538b4 made them the SHAPE and LEVEL knobs. Restore from d442659.
- Chorus fast LFO at 1.37 x RATE outside Ensemble, computed and never heard: in d442659.
- Phaser ROUTING Parallel, the half-and-half average of two phasers: restore from d442659.
- Phaser per-band soft cap: 5bd54e0 moved it onto the band sum as a runaway fix, so it stays there.
- A band set to None or to another kind, Motion's per-band mode: in c311d16, before the split.
