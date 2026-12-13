# Notable commits

Commits worth finding again, chiefly the one to restore a removed control from.

To bring a control back, read its file at the archive, e.g. `git show d442659:fx/src/params/chorus.rs`, and port what it needs.

- d442659, 2026-12-12: the archive. Motion split into Chorus, Flanger and Phaser with the sound unchanged and every feature kept but one: a row mixing kinds across its bands, which c311d16 has. Restore any trimmed control from here.
- 26538b4, 2026-12-12: the Chorus trim. Vintage and Spatial modes and fixed filter switches went; fixed values that shaped saved rows became knobs.
- 0249c85, 2026-12-12: the Flanger trim. MODE, POLARITY, DRY, Triangle and Log went; the loop's fixed filters became FEEDBACK LOW CUT and HIGH CUT.
- 6758deb, 2026-12-12: the Phaser trim. SHAPE, Parallel routing, RIGHT OFFSET, WIDTH, DRY and VINTAGE went; the fixed ceiling became CEILING.
- 5bd54e0, 2026-12-12: the Phaser's soft cap moved from each band onto the band sum, so bands can no longer add past it.
- 78c6fc9, 2026-12-12: the Chorus resonance runaway fix. Its guards were later removed by the Chorus trim, since no filter can ring now.
- d77a8cb, 2026-12-12: CLAUDE.md rule 27, History, naming the three trims, the archive and this file.
