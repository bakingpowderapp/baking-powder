# Removing the old effects: impact on the factory presets

A snapshot taken 2026-12-18 against commit de1c961. It asks: if the old Chorus, Flanger, Phaser, Delay and Reverb were removed and every factory row of those kinds became its N kind (`Kind::successor` in `fx/src/lib.rs`), where would the sound change, and by how much?

How far to trust it: nobody listened. Every row was rendered offline through the old effect and through its N mapping on three generic test inputs rather than music, and only the 184 factory rows were covered, not rows in saved songs. The rankings are worth medium trust; the exact scores, low.

## Headline

- Delay is where it would be felt most. All 9 rows that cannot be converted are delays, and so are the biggest changes. Every one of the 9 stock delay presets either cannot be converted or changes character.
- Reverb is affected most widely: most of its 71 rows change, but mostly a little.
- Phaser changes most for its size: 5 of its 10 rows change character.
- Chorus and Flanger mostly convert cleanly or with a small change.

| Verdict | Rows |
|---|---|
| Clean | 58 |
| Small change | 90 |
| Changes character | 27 |
| Cannot be done | 9 |
| Total | 184 |

Level, kept apart from the score: 45 rows end up 1.5 dB or more louder or quieter (delay 17, reverb 16, chorus 7, phaser 5), 18 of them by 3 dB or more. No N kind has an output trim, so a conversion cannot hold the old level where the old row used a wet trim, a forward level, an input gain or more wet than dry.

## How to read the score

Each row gets one number, roughly in dB: the change in tone balance, stereo width and tail between the old effect and its N mapping, averaged over the test inputs, plus the change in modulation depth for chorus, flanger and phaser. Level is left out and reported on its own.

| Score | To the ear |
|---|---|
| Under 1 | You would not reliably hear it |
| 1 to 3 | You would hear it side by side |
| 3 to 6 | Clearly different, but the same kind of effect |
| Over 6 | A different sound |

Verdicts follow the score: clean under 1, small 1 to 3, changes character 3 or more. "Cannot be done" means the row relies on something no N kind has: splice, follow, or a resonant filter ringing in the delay loop. Sixteen rows scored under 1 but lose a feature the preset check had flagged as major, such as early taps, more wet than dry, ensemble vibrato, tape mode or cross-feed; to be safe they are counted as small.

## Per kind

| Kind | Rows | Clean | Small | Character | Cannot | Typical score | Worst |
|---|---|---|---|---|---|---|---|
| Delay | 70 | 27 | 26 | 8 | 9 | 1.1 | 25.4 (Cross) |
| Reverb | 71 | 15 | 43 | 13 | 0 | 1.7 | 7.6 (Booth) |
| Chorus | 31 | 14 | 16 | 1 | 0 | 0.5 | 6.0 (Organ, rack 3) |
| Phaser | 10 | 1 | 4 | 5 | 0 | 3.2 | 4.8 (Plume, rack 1) |
| Flanger | 2 | 1 | 1 | 0 | 0 | 0.2 and 2.1 | 2.1 (Afterburner, rack 3) |

Typical is the median. Below, "Matters" counts the rows where turning only that feature off in the old effect scores 1 or more, and "Big" those scoring 3 or more.

### Delay

| Lost feature | Rows using | Matters | Big | Examples |
|---|---|---|---|---|
| Uneven or partial cross-feed (old ping-pong not set even) | 34 | 24 | 10 | Ibiza, Plummet, Radar Click, Wake |
| Wow shape (rate, flutter, spread) | 9 | 1 | 0 | Stargazer I, Servo |
| Feedback filter on the repeats only | 8 | 0 | 0 | Overcast, Trait, Crushed |
| Right line's own feedback | 6 | 3 | 1 | Long Dreamy, Soot |
| Diffusion | 5 | 3 | 0 | Lumen, Beacon, Plummet |
| Follow (envelope-driven feedback, wet, dry) | 4 | 4 | 4 | Soot (2 rows), Pulse I, Pulse II |
| Splice (pitch-shifted, reversed repeats) | 4 | 4 | 4 | Geode, Lattice, Facet, Veil |
| Duck | 4 | 2 | 0 | Radar Click, Arena, Facet |
| Input drive | 4 | 2 | 0 | Facet, Lattice, Veil |
| Width above 1 | 4 | 1 | 0 | Arena, Levity, Airy |
| Feedback ceiling above Delay N's | 3 | 1 | 0 | Geode, Long Dreamy |
| Resonant filter in the loop | 2 | 2 | 2 | Cross, Pulse II |
| Pans and row LFOs on pan or time | 2 | 1 | 1 | Long Dreamy, Wake |
| Cuts past Delay N's 1 kHz limits | 2 | - | - | Square (rack 4), Yellow (rack 4) |
| Tape mode | 1 | 1 | 0 | Classic |
| Centre tap | 1 | 0 | 0 | Levity |
| Even stereo and sway | 1 | 1 | 0 | Servo |
| Soft loop | 1 | 0 | 0 | Pulse II |

Cross-feed cannot be switched off without changing a row's routing, so its Matters and Big count the rows whose closest N routing still scores 1 or 3 or more. Wet trim (48 rows) and dry kept full (5 rows) are folded into wet and show up only as level. The two out-of-range cuts were not tested on their own; both rows change character.

### Reverb

| Lost feature | Rows using | Matters | Big | Examples |
|---|---|---|---|---|
| Mono input (stereoInput below 1) | 48 | 36 | 0 | Snap, Aeon, Airy |
| Low damp | 33 above the 20 Hz floor, 13 above 30 Hz | 12 | 7 | Booth, Souris, Acid Spring, Hiss |
| Width below 1 | 17 | 11 | 2 | Banshee, Arena, Spire |
| Early taps | 8, all stock | 2 | 0 | Booth, Gallery, Foil |
| Input diffusion below 1 | 7 | 2 | 0 | Booth, Alcove, Gallery |
| Mod rate other than Reverb N's 0.7 Hz | 5 | 0 | 0 | Rush, Gallery, Sheet |
| Mod depth above 2 ms | 1 | 0 | 0 | Umber |

Mono input matters only on stereo sources. Width was tested on 16 of its 17 rows; the 17th sits at 0.986. No factory reverb uses shimmer, freeze or reverse.

### Chorus

| Lost feature | Rows using | Matters | Big | Examples |
|---|---|---|---|---|
| Start phase | 17 | 1 | 0 | Slipstream, Plume, Brownout (only Brownout is synced) |
| Width other than 1 | 15 | 4 | 1 | Organ, Square, Spire |
| Second tap, approximated by two voices | 13 | - | - | Organ, Plume, Amber |
| More wet than dry, beyond Chorus N's reach | 9 | - | - | Amber, Chapel, Stereo Widener 1 and 2 |
| Classic mode's log depth curve | 5 | 0 | 0 | Mural, Levity |
| Feedback | 5 | 0 | 0 | Slipstream, Banshee, Acid Spring |
| Ensemble fast vibrato | 1 | 0 | 0 | Airy |

Old chorus feedback tops out at a loop gain of about 0.23 (`feedback_max` in `fx/src/chorus.rs`), which is why losing it barely measures. The measures cannot hear more wet than dry; see Method.

### Phaser

| Lost feature | Rows using | Matters | Big | Examples |
|---|---|---|---|---|
| Stage spread (and its clamp) | 9 | 7 | 4 | Surf, Landing, Vortex, Plume |
| Filters on the feedback path only | 7 | 1 | 0 | Landing, Plume |
| Start phase, all synced | 6 | 6 | 2 | Surf, Avalanche, Turbine |
| Sweep floor | 1 | 0 | 0 | Plume |

### Flanger

| Lost feature | Rows using | Matters | Big | Examples |
|---|---|---|---|---|
| Filters on the feedback path only | 2 | 1 | 0 | Afterburner |
| Sine LFO (Flanger N sweeps the smoothed shape) | 1 | 0 | 0 | Afterburner |

## Presets that change most

1. Effects/Delay/Cross (stock), 25.4, cannot. A resonant 2 kHz low-pass (Q 3.98) in the loop rings for about 10 s. Delay N gives plain echoes, 16 dB quieter.
2. Effects/Delay/Geode 20.6, Lattice 18.7, Facet 16.0, Veil 4.9 (stock), cannot. Their repeats are pitch-shifted up an octave or detuned, most also reversed (splice).
3. Effects/Delay/Long Dreamy (stock), 8.9. A centred, mono echo becomes wide stereo, and the right line's own feedback is lost.
4. Effects/Delay/Pulse II 8.3 and Pulse I 3.3 (stock), and Instruments/Basses/Soot racks 6 and 7, cannot. The delay follows the input's loudness. Pulse II also has a resonant filter; Soot also drops 6 dB.
5. Effects/Reverb/Booth (stock), 7.6. Losing low damp at 95 Hz, input diffusion near 0 and strong early taps leaves a tail about 6 dB louder, mostly in the lows.
6. Instruments/Keys/Organ rack 3 (chorus), 6.0. A mono chorus turns stereo.
7. Instruments/Effects/Plummet rack 3 (delay), 5.5. Very short cross-fed repeats with diffusion; the tail gets louder.
8. Instruments/Leads/Banshee rack 7 (reverb), 5.5. A narrow reverb goes full width.
9. Instruments/Leads/Square rack 4 (delay), 5.3. Its 306 Hz high cut cannot go below Delay N's 1 kHz.
10. Phasers Plume rack 1 (4.8, also 3 dB louder), Vortex 3.7, Surf racks 2 and 3 (3.5 each), Landing 3.2. Phaser N puts every stage at one frequency, so notches spread over about 2.5 octaves bunch together.

Also notable: Instruments/Sequences/Ibiza rack 2 (delay, 4.9, cross-feed with unequal times), Effects/Delay/Wake (stock, 4.5, partial cross-feed, 5 dB quieter) and Instruments/Leads/Yellow rack 4 (delay, 4.3, a 1187 Hz low cut held at 1 kHz).

## Additions that would fix the most rows

Ranked by the rows where the feature measurably matters (its own score of 1 or more). This counts rows, not designs; adding a feature brings a row closer, not necessarily to clean.

| Rank | Addition | Rows it measurably matters on | Rows using it |
|---|---|---|---|
| 1 | Reverb N: mono input | 36 | 48 |
| 2 | Delay N: a cross-feed amount, the old uneven ping-pong | 24 | 34 |
| 3 | Reverb N: low damp | 12 | 33 (13 above 30 Hz) |
| 4 | Reverb N: width | 11 | 17 |
| 5 | Phaser N: stage spread | 7 | 9 |
| 6 | Phaser N: start phase | 6 | 6 |
| 7 | Chorus N: width | 4 | 15 |
| 8 | Delay N: splice | 4, all cannot | 4 |
| 8 | Delay N: follow | 4, all cannot | 4 |
| 10 | Delay N: right line's own feedback | 3 | 6 |
| 10 | Delay N: diffusion | 3 | 5 |
| 12 | Delay N: a resonant cut | 2 | 2 |
| 12 | Reverb N: early taps | 2, likely more (see Method) | 8 |
| 14 | Delay N: feedback filter | 0 | 8 |
| 14 | Chorus N: feedback | 0 | 5 |

Separately, an output trim on the N kinds would restore the level of the 45 rows that shift 1.5 dB or more.

## Mapping used

Each old row was turned into the closest N row by fixed rules; tuning by hand might do better, especially on the cross-fed delays.

### Chorus to Chorus N

- Rate, sync, division, shape, spread and centre carry over.
- Depth is converted to the same excursion in ms. The old excursion is depth times 5 ms (6 in Ensemble, 2.5 in Spatial), capped by the centre (`excursion_ms` in `fx/src/chorus.rs`); Chorus N's is depth times the centre less 1.5 samples. Classic mode's log curve was matched with sinh(0.7 x depth).
- A dual or far tap becomes 2 voices, centred on the geometric mean of the two taps with the spacing set to half the octave gap, level matched. Ensemble becomes 3 voices; its fast vibrato is dropped. A tap pair past 40 ms is centred at 40 ms.
- Filter 1's high-pass becomes the low cut and filter 2's low-pass the high cut, slope kept.
- Wet is folded so the wet-to-dry ratio stays the same (Chorus N adds `mix x wet` to the dry, `fx/src/chorus_n.rs:363`). The old wet trim and crossfade law become a level offset. More wet than dry cannot be reached.

### Flanger to Flanger N

- Rate, sync and centre carry over; depth is scaled to the same excursion (the old one caps at 4 ms).
- Feedback is re-fitted to the same loop gain; an old feedback of 1 becomes 0.97.
- Wet is doubled. Flanger N mixes towards `lows + 0.5 x (highs + delayed)` (`fx/src/flanger_n.rs:233,330`), so its wet path is already halved; N wet 2w equals old wet w.

### Phaser to Phaser N

- Rate, sync, division, depth, centre, spread and stages carry over one to one, with feedback matched.
- Wet carries over: the old phaser blends the swept signal half and half, and Phaser N halves its swept path the same way.
- Phaser N's low and high cuts are left off.

### Delay to Delay N

- Times and sync carry over. A sync scale of about 1 is dropped. Otherwise the nearest division within 1% is used, or a fixed time in ms at 120 BPM.
- Even ping-pong at 1 becomes PINGPONG, which is exact.
- Uneven cross-feed, full or partial, became whichever of two choices measured closer: PINGPONG, with feedback lowered so one round trip decays as much as two old crossings, or STEREO. That was 19 PINGPONG and 15 STEREO. Delay N's ping-pong crosses at unity (`fx/src/delay_n.rs:259`), so it cannot copy the old cross-feed amounts.
- Filters 1 and 2 become the low and high cut. A band-pass is approximated by both cuts. Cuts beyond Delay N's 1 kHz limits are held at 1 kHz.
- Mod depth becomes wow. Width is capped at 1.
- Dry, trim and forward level are folded into wet: with old dry `a = 1 - m + keep x m` and old wet `b = m x trim x forward` (`fx/src/delay.rs:1214-1218`), N wet is `b / (a + b)` and the level shifts by `-20 x log10(a + b)` dB.

### Reverb to Reverb N

- Tank, pre-delay, size, decay, damping, diffusion and mod depth carry over one to one; every factory value is inside Reverb N's ranges except Umber's 8 ms mod depth, held at 2 ms.
- Filters 1 and 2 become the low and high cut at 12 dB.
- Wet is folded with the forward level and input gain so the wet-to-dry ratio stays the same (old `fx/src/reverb.rs:1272-1276`, new `fx/src/reverb_n.rs:630`).
- Mod rate is fixed at 0.7 Hz in Reverb N.

## Method

- Rendered at 48 kHz in 256-frame blocks at 120 BPM with no song position, so a synced LFO starts from its start phase. Preset and row LFOs were not running; Cross and Long Dreamy have row LFOs that sweep what they lose.
- Inputs:
  - Plucks, mono: six notes on eighth notes, 16 harmonics each, decaying in about 0.12 s, then silence.
  - Chord, stereo: C3, E3, G3 and B3 with 20 harmonics, the left 4 cents flat and the right 4 cents sharp, held for 2 s.
  - Drums, stereo: one bar with two kicks, two snares and eight hats.
  - Pink noise, stereo, 6 s, used only to measure chorus, flanger and phaser modulation.
- Each render ran for the input plus enough time for the row's tail.
- Measured per render:
  - Overall level.
  - Balance across eight bands with edges at 20, 80, 200, 500, 1200, 3000, 6000, 12000 and 20000 Hz, relative to the overall level.
  - Width as side-to-mid energy in dB, floored at -30.
  - Tail level after the input ends, relative to the overall level and floored at -45 dB.
  - Tail length, estimated from how fast the remaining energy falls.
  - Modulation depth, the average spread of 12 band levels from 150 Hz to 10 kHz over time on the noise.
- The score for each input is the square root of tone squared plus half the width change squared plus the tail term squared. The tail term is the larger of the tail level change and 3 x log2 of the tail length ratio, so a doubled tail adds 3. The row score is the root mean square over the three musical inputs, with the modulation change added for the modulated kinds.
- Start phase: for unsynced chorus rows the old effect was compared with its start phase set to 0, since an unsynced LFO's phase has no musical anchor. Synced rows kept it.
- Feature checks: each lost feature was turned off on its own in the old effect, and that render scored against the full old effect. This gives the Matters and Big counts.
- What the measures cannot hear:
  - Early reflections, so reverb taps and input diffusion are under-scored.
  - Pitch wobble, so a chorus with more wet than dry and Ensemble vibrato are under-scored.
  - Where a synced sweep sits in the bar within a song.
  - Tempo other than 120 BPM.
  - Mono versus stereo sources: mono input on a reverb only changes stereo sources.
- Noise floor: delays that lose nothing still score up to about 1.5 (Banshee rack 6 at 1.5, Rocket rack 3 at 1.4), because the old and N filters are not identical even when every setting carries over. Others in that group scored 0.0 to 0.8.
- Not covered: how often each preset is used in songs, and any row in a saved song.

## Open questions

1. Should Reverb N gain mono input, low damp and width together? Between them they cover most of the reverb changes.
2. Should Delay N gain a cross-feed amount, so the 34 rows using the old uneven ping-pong convert closely?
3. What should happen to the eight rows that need splice or follow, six stock delays (Geode, Lattice, Facet, Veil, Pulse I, Pulse II) and Soot's racks 6 and 7, and to Cross, which needs a resonant filter? Add those features to Delay N, or accept the loss?
4. Should the N kinds gain an output trim, so the 45 rows that shift 1.5 dB or more keep their level?
5. Should someone listen to the presets above before deciding, since the measures cannot settle early taps, chorus wobble or bar position?

## Appendix: every row

Verdicts and scores come from the run described above. "small*" means scored under 1 but counted small because it loses a feature the preset check had flagged as major.

What is missing:
- For 53 of the 71 reverb rows only the verdict totals were kept, not the per-row numbers; those rows read "not kept". Between them they are 14 clean, 37 small and 2 changes character. Their lost features are listed from the preset values.
- For 35 rows of the other kinds the score was under 1 but its value was not kept.
- Level changes were kept only for rows scoring 1 or more, so many rows show "-".

The rack row number is the row's zero-based index in the preset's rack. Level is the N render's overall level against the old one, averaged over the three inputs.

| Old kind | Preset | Row | Verdict | Score | Level dB | Main reason |
|---|---|---|---|---|---|---|
| Chorus | Effects/Chorus/Stereo Widener 1 | stock | small* | 0.59 | - | wet 1.34:1 over dry, beyond Chorus N |
| Chorus | Effects/Chorus/Stereo Widener 2 | stock | small* | 0.54 | - | wet 1.33:1 over dry, beyond Chorus N |
| Chorus | Instruments/Basses/Growl | rack 2 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Basses/Moss | rack 2 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Chords/Airy | rack 3 | small* | 0.79 | - | ensemble fast vibrato |
| Chorus | Instruments/Chords/Haze | rack 1 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Chords/Summit | rack 3 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Effects/Approach | rack 4 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Effects/Brownout | rack 4 | small | 1.2 | +3.2 | synced start phase, width; level |
| Chorus | Instruments/Effects/Escalator | rack 2 | small | 1.2 | +0.6 | width; second tap approximated |
| Chorus | Instruments/Effects/Plume | rack 2 | small | 2.0 | +3.0 | width; trim folded into level |
| Chorus | Instruments/Effects/Rocket | rack 1 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Effects/Skyward | rack 2 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Effects/Slipstream | rack 1 | small | 1.6 | +3.6 | feedback 1; trim folded into level |
| Chorus | Instruments/Effects/Turbine | rack 3 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Keys/Chapel | rack 1 | small* | 0.83 | - | wet 2.8:1 over dry, beyond Chorus N |
| Chorus | Instruments/Keys/Lumen | rack 1 | small | 1.6 | +0.6 | width |
| Chorus | Instruments/Keys/Organ | rack 3 | character | 6.0 | +1.2 | width 0: a mono chorus turns stereo |
| Chorus | Instruments/Leads/Banshee | rack 4 | small* | 0.17 | - | feedback 0.9 |
| Chorus | Instruments/Leads/Mural | rack 1 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Leads/Mural | rack 2 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Leads/Siren | rack 4 | small | 1.2 | +0.4 | width |
| Chorus | Instruments/Leads/Spire | rack 2 | small | 1.6 | +0.1 | width 0.53 |
| Chorus | Instruments/Leads/Square | rack 2 | small | 1.9 | +0.0 | width 0.48 |
| Chorus | Instruments/Plucks/Amber | rack 4 | small | 1.4 | +7.0 | wet 2:1 over dry, beyond Chorus N; level |
| Chorus | Instruments/Sequences/Acid Spring | rack 3 | small* | 0.43 | - | feedback 0.9 |
| Chorus | Instruments/Sequences/Levity | rack 4 | small | 1.4 | -0.5 | width 1.5 |
| Chorus | Instruments/Sequences/Orbit | rack 3 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Sequences/Orbit | rack 4 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Sequences/Summer Fun | rack 2 | clean | under 1 | - | nothing measurable |
| Chorus | Instruments/Sequences/Wonky Town | rack 5 | clean | under 1 | - | nothing measurable |
| Flanger | Instruments/Basses/Churn | rack 3 | clean | 0.20 | - | nothing measurable |
| Flanger | Instruments/Effects/Afterburner | rack 3 | small | 2.1 | +1.1 | sine LFO; loop-only filters at feedback 1 |
| Phaser | Instruments/Basses/Churn | rack 2 | clean | under 1 | - | nothing measurable |
| Phaser | Instruments/Effects/Avalanche | rack 2 | small | 1.9 | +2.4 | synced start phase; stage spread |
| Phaser | Instruments/Effects/Avalanche | rack 3 | small | 1.9 | +2.4 | synced start phase; stage spread |
| Phaser | Instruments/Effects/Landing | rack 1 | character | 3.2 | -0.6 | stage spread; loop-only filters |
| Phaser | Instruments/Effects/Plume | rack 1 | character | 4.8 | +3.0 | stage spread 2.5 octaves |
| Phaser | Instruments/Effects/Surf | rack 2 | character | 3.5 | +0.3 | stage spread; synced start phase on a 24 s sweep |
| Phaser | Instruments/Effects/Surf | rack 3 | character | 3.5 | +0.3 | stage spread; synced start phase on a 24 s sweep |
| Phaser | Instruments/Effects/Turbine | rack 1 | small | 1.7 | +2.1 | synced start phase; stage spread |
| Phaser | Instruments/Effects/Turbine | rack 2 | small | 1.7 | +2.1 | synced start phase; stage spread |
| Phaser | Instruments/Effects/Vortex | rack 1 | character | 3.7 | +1.0 | stage spread 2.5 octaves |
| Delay | Effects/Delay/Cross | stock | cannot | 25.4 | -16.2 | resonant low-pass rings in the loop |
| Delay | Effects/Delay/Facet | stock | cannot | 16.0 | -2.2 | splice: octave-up repeats |
| Delay | Effects/Delay/Geode | stock | cannot | 20.6 | -3.1 | splice: octave-up reversed repeats |
| Delay | Effects/Delay/Lattice | stock | cannot | 18.7 | -2.3 | splice: octave-up reversed repeats |
| Delay | Effects/Delay/Long Dreamy | stock | character | 8.9 | -4.7 | right-line feedback, centred pans, cross-feed |
| Delay | Effects/Delay/Pulse I | stock | cannot | 3.3 | -4.3 | follow |
| Delay | Effects/Delay/Pulse II | stock | cannot | 8.3 | -10.4 | follow; resonant filter |
| Delay | Effects/Delay/Veil | stock | cannot | 4.9 | -3.3 | splice: detuned reversed repeats |
| Delay | Effects/Delay/Wake | stock | character | 4.5 | -4.9 | partial cross-feed |
| Delay | Instruments/Basses/Soot | rack 6 | cannot | 2.2 | -6.4 | follow; right-line feedback |
| Delay | Instruments/Basses/Soot | rack 7 | cannot | 2.3 | -6.4 | follow; right-line feedback |
| Delay | Instruments/Chords/Airy | rack 2 | small | 1.4 | +0.0 | width 1.2 above Delay N's 1 |
| Delay | Instruments/Chords/Beacon | rack 2 | small | 1.9 | +1.2 | diffusion; cross-feed |
| Delay | Instruments/Chords/Rush | rack 2 | small | 2.0 | +0.7 | cross-feed |
| Delay | Instruments/Drums/Clap/Arena | rack 5 | small | 1.0 | +0.1 | duck; width 1.5; diffusion |
| Delay | Instruments/Effects/Afterburner | rack 5 | clean | 0.01 | - | nothing lost |
| Delay | Instruments/Effects/Approach | rack 6 | small | 1.4 | +1.0 | cross-feed |
| Delay | Instruments/Effects/Avalanche | rack 5 | small | 1.3 | +0.5 | cross-feed |
| Delay | Instruments/Effects/Brownout | rack 6 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Effects/Downdraft | rack 2 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Effects/Escalator | rack 4 | small | 1.1 | +0.1 | cross-feed |
| Delay | Instruments/Effects/Geiger | rack 2 | small | 1.1 | -0.2 | cross-feed |
| Delay | Instruments/Effects/Gust | rack 3 | small* | 0.55 | - | cross-feed |
| Delay | Instruments/Effects/Landing | rack 3 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Effects/Plummet | rack 3 | character | 5.5 | +0.8 | short cross-fed repeats with diffusion |
| Delay | Instruments/Effects/Rocket | rack 3 | small | 1.4 | +0.0 | nothing lost; harness noise floor |
| Delay | Instruments/Effects/Slipstream | rack 3 | small | 1.4 | +0.6 | cross-feed |
| Delay | Instruments/Effects/Surf | rack 4 | small | 1.4 | +0.6 | cross-feed |
| Delay | Instruments/Effects/Turbine | rack 5 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Effects/Updraft | rack 2 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Effects/Vortex | rack 3 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Keys/Chapel | rack 3 | small | 2.3 | +1.1 | cross-feed |
| Delay | Instruments/Keys/Lumen | rack 3 | character | 3.5 | +2.1 | diffusion; cross-feed |
| Delay | Instruments/Keys/Organ | rack 4 | small | 1.2 | +0.3 | cross-feed |
| Delay | Instruments/Leads/Banshee | rack 6 | small | 1.5 | -0.8 | nothing lost; harness noise floor |
| Delay | Instruments/Leads/Mural | rack 4 | small | 1.8 | +0.7 | cross-feed |
| Delay | Instruments/Leads/Relay | rack 2 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Leads/Square | rack 4 | character | 5.3 | +1.1 | high cut 306 Hz held at 1 kHz; cross-feed |
| Delay | Instruments/Leads/Yellow | rack 4 | character | 4.3 | +1.7 | low cut 1187 Hz held at 1 kHz |
| Delay | Instruments/Plucks/Amber | rack 5 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Plucks/Classic | rack 2 | small* | 0.93 | - | tape mode |
| Delay | Instruments/Plucks/Ripple | rack 2 | small | 1.1 | +0.3 | cross-feed |
| Delay | Instruments/Plucks/Skate | rack 2 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Plucks/Souris | rack 2 | clean | 0.48 | - | nothing lost |
| Delay | Instruments/Plucks/Souris II | rack 2 | clean | 0.26 | - | nothing lost |
| Delay | Instruments/Plucks/Static | rack 2 | clean | 0.82 | - | nothing lost |
| Delay | Instruments/Plucks/Vista | rack 5 | clean | 0.30 | - | nothing lost |
| Delay | Instruments/Sequences/Aeon | rack 4 | clean | 0.01 | - | nothing lost |
| Delay | Instruments/Sequences/Blood | rack 6 | clean | 0.01 | - | nothing lost |
| Delay | Instruments/Sequences/Crushed | rack 3 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Dance Floor | rack 3 | small | 1.3 | +0.4 | cross-feed |
| Delay | Instruments/Sequences/Floating | rack 5 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Folder | rack 6 | small | 1.5 | -0.2 | partial cross-feed |
| Delay | Instruments/Sequences/Glisten | rack 3 | small* | 0.75 | - | diffusion 1 |
| Delay | Instruments/Sequences/Ibiza | rack 2 | character | 4.9 | -0.1 | cross-feed with unequal times |
| Delay | Instruments/Sequences/Levity | rack 3 | small* | 0.71 | - | centre tap; width 1.3 |
| Delay | Instruments/Sequences/Locked | rack 6 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Mint | rack 4 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Never Sleep | rack 3 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Orbit | rack 5 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Overcast | rack 2 | small | 1.2 | +0.0 | feedback filter |
| Delay | Instruments/Sequences/Radar Click | rack 5 | character | 4.7 | -0.5 | partial cross-feed; duck |
| Delay | Instruments/Sequences/Release | rack 3 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Seq Riser | rack 3 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Servo | rack 2 | small | 1.3 | -1.5 | even stereo and sway; wow shape |
| Delay | Instruments/Sequences/Stargazer I | rack 4 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Summer Fun | rack 3 | small* | 0.06 | - | partial cross-feed |
| Delay | Instruments/Sequences/They Know | rack 3 | clean | under 1 | - | nothing measurable |
| Delay | Instruments/Sequences/Trait | rack 4 | small | 1.4 | +0.0 | feedback filter |
| Delay | Instruments/Sequences/Zero Thru | rack 3 | clean | under 1 | - | nothing measurable |
| Reverb | Effects/Reverb/Alcove | stock | character | 3.5 | +2.8 | low damp, input diffusion, early taps |
| Reverb | Effects/Reverb/Atrium | stock | clean | 0.00 | - | nothing lost |
| Reverb | Effects/Reverb/Booth | stock | character | 7.6 | +2.1 | low damp 95 Hz, input diffusion 0.01, early taps |
| Reverb | Effects/Reverb/Foil | stock | small* | 0.94 | - | early taps |
| Reverb | Effects/Reverb/Gallery | stock | small | 2.5 | - | early taps, input diffusion 0.03, mod rate |
| Reverb | Effects/Reverb/Sheet | stock | small* | 0.60 | - | early taps |
| Reverb | Effects/Reverb/Slab | stock | small* | 0.46 | - | early taps |
| Reverb | Effects/Reverb/Tin | stock | small* | 0.86 | - | early taps |
| Reverb | Effects/Reverb/Vault | stock | character | 3.4 | - | low damp; early taps |
| Reverb | Instruments/Basses/Churn | rack 5 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Basses/Moss | rack 3 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Chords/Airy | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Chords/Beacon | rack 3 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Chords/Rush | rack 3 | not kept | - | - | loses mono input, mod rate (not scored here) |
| Reverb | Instruments/Drums/Clap/Arena | rack 3 | character | 4.0 | +0.2 | narrow width goes full |
| Reverb | Instruments/Drums/Clap/Arena | rack 4 | character | 3.8 | +0.1 | width; mono input |
| Reverb | Instruments/Drums/Clap/Snap | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Drums/Hats/Open/Glint | rack 5 | small* | 0.05 | - | low damp 64 Hz, under a quiet tail |
| Reverb | Instruments/Drums/Hats/Open/Sizzle | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Drums/Snare/Neon | rack 4 | not kept | - | - | loses mono input, width 0.43 (not scored here) |
| Reverb | Instruments/Effects/Afterburner | rack 6 | not kept | - | - | loses width 0.55 (not scored here) |
| Reverb | Instruments/Effects/Approach | rack 7 | not kept | - | - | loses mono input, width 0.6 (not scored here) |
| Reverb | Instruments/Effects/Aurora | rack 3 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Bellows | rack 2 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Escalator | rack 5 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Gust | rack 4 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Hiss | rack 2 | character | 3.8 | +0.7 | low damp; input diffusion |
| Reverb | Instruments/Effects/Hiss | rack 3 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Landing | rack 4 | not kept | - | - | loses width 0.9 (not scored here) |
| Reverb | Instruments/Effects/Plume | rack 4 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Rocket | rack 4 | not kept | - | - | loses width 0.99 (not scored here) |
| Reverb | Instruments/Effects/Surf | rack 5 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Turbine | rack 6 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Effects/Vortex | rack 4 | not kept | - | - | loses low damp 30.9 Hz (not scored here) |
| Reverb | Instruments/Keys/Chapel | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Keys/Lumen | rack 4 | character | 4.2 | +1.2 | low damp |
| Reverb | Instruments/Keys/Organ | rack 5 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Leads/Banshee | rack 7 | character | 5.5 | +0.1 | narrow width goes full |
| Reverb | Instruments/Leads/Relay | rack 3 | not kept | - | - | nothing past the feature check's thresholds (not scored here) |
| Reverb | Instruments/Leads/Siren | rack 3 | not kept | - | - | loses mono input, width 0.96 (not scored here) |
| Reverb | Instruments/Leads/Spire | rack 4 | not kept | - | - | loses mono input, width 0.6 (not scored here) |
| Reverb | Instruments/Leads/Square | rack 5 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Leads/Yellow | rack 5 | not kept | - | - | loses mono input, low damp 42.4 Hz (not scored here) |
| Reverb | Instruments/Plucks/Amber | rack 6 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Plucks/Classic | rack 3 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Plucks/Skate | rack 4 | not kept | - | - | loses mono input, width 0.73 (not scored here) |
| Reverb | Instruments/Plucks/Souris | rack 3 | character | 4.1 | +0.2 | low damp 212 Hz |
| Reverb | Instruments/Plucks/Souris II | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Plucks/Static | rack 1 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Plucks/Umber | rack 1 | not kept | - | - | loses mono input, mod rate, mod depth over 2 ms (not scored here) |
| Reverb | Instruments/Plucks/Vista | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Acid Spring | rack 4 | character | 4.1 | +0.0 | low damp 153 Hz |
| Reverb | Instruments/Sequences/Aeon | rack 2 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Blood | rack 3 | not kept | - | - | loses mono input, width 0 (not scored here) |
| Reverb | Instruments/Sequences/Crushed | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Dance Floor | rack 5 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Folder | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Glisten | rack 4 | not kept | - | - | loses mono input, width 0.85 (not scored here) |
| Reverb | Instruments/Sequences/Ibiza | rack 3 | not kept | - | - | loses mono input, width 0.8 (not scored here) |
| Reverb | Instruments/Sequences/Iris | rack 4 | not kept | - | - | loses mono input, width 0.92 (not scored here) |
| Reverb | Instruments/Sequences/Locked | rack 5 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Never Sleep | rack 4 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Orbit | rack 6 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Overcast | rack 3 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Radar Click | rack 3 | not kept | - | - | loses mono input, width 0.67 (not scored here) |
| Reverb | Instruments/Sequences/Release | rack 2 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Servo | rack 4 | character | 3.7 | +1.2 | low damp; mono input |
| Reverb | Instruments/Sequences/Stargazer I | rack 2 | not kept | - | - | loses mono input, low damp 37.2 Hz (not scored here) |
| Reverb | Instruments/Sequences/They Know | rack 2 | not kept | - | - | loses mono input, width 0.9 (not scored here) |
| Reverb | Instruments/Sequences/Trait | rack 3 | not kept | - | - | loses mono input (not scored here) |
| Reverb | Instruments/Sequences/Wonky Town | rack 3 | not kept | - | - | loses mono input, low damp 35.1 Hz (not scored here) |
