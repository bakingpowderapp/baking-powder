# CLAUDE.md — Baking Powder

A multi-platform DAW in Rust. Every rule here is 35 words at most.

## Work

1. Write code, then commit and push it. Nothing else unless the owner asks: no tests, proofs, renders, screenshots, health checks or notes.
2. Don't write tests. Don't run tests. Don't run proofs. Don't do anything besides writing and pushing code.
3. Before pushing, run only `cargo check`; push nothing that fails it, so parallel agents never inherit a broken tree.
4. Every time you finish work, commit and push it, even if untested.
5. Spawn subagents for tasks instead of doing the work yourself, one agent per task, so each stays focused, works faster, and the overseer keeps its context for long conversations.
6. Run the test suite only when the owner asks for changes or a suite fix. When asked for tests, write many that define the feature, run only those, and make every probe one of them.
7. Don't edit this file unless the owner asks; flag ideas instead.
8. Replies are short and plain, and end with a numbered list of next steps or questions, 25 words each.

## Code

9. No code comments; write code that explains itself.
10. Alpha, no users: no backwards-compatible code or versioning.
11. Crates: `sdk` toolkit, `fx` effects, `coresynth` synth, `bp` the DAW; safe stable Rust, no `unsafe`.
12. Everything platform-agnostic lives in those crates; a shell only opens, forwards, paints.
13. Agent tooling stays in `mcp/` and `serve.rs`; agents use the same features people do.
14. No outside plugins: no AU, VST or CLAP; a wanted sound is built natively.

## Look

15. Drawing is rect fills in five tones: white, black, and black at .25/.5/.75 (`Tone`).
16. Out of face room: add a view, three at most, A, B and C.

## Sound

17. Playback must be flawless; live playing and recording are low priority.
18. Core aims for warm analogue hardware sound; CPU cost is not a primary concern.
19. No effect runs away: at any setting, an input at or below full scale never grows into unbounded or extreme level. Hard pushing and clipping a few dB over are fine.

## Text

20. Preset descriptions: twelve words at most, what the sound is.

## Map

21. `fx` and `coresynth` reach only `sdk`; `bp` re-exports all three.
22. Nothing outside this tree is this repo's job: never check, read, edit or plan for it unless asked. [index.md](index.md) lists those folders.

## Songs

23. A saved song holds every sound it uses, so it opens on any platform without a sample library; disk files never change it.

## Behaviour

24. No sometimes behaviour: an action always works or is never offered; never refuse it in some cases and allow it in others.

## Repos

25. A new repo the owner asks you to push is always created private.

## MCP

26. Agents are the MCP's users: act freely on their feedback, and fix every MCP misreport, false warning or silent drop you find rather than leaving it.

## History

27. Chorus, Flanger and Phaser were trimmed in 26538b4, 0249c85 and 6758deb; every removed control lives in archive d442659. docs/notable-commits.md lists notable commits.
