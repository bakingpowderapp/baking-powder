# CLAUDE.md — Baking Powder

A multi-platform DAW in Rust. Every rule here is 35 words at most.

## Work

1. Writing and pushing code is the central focus: commit and push every time you finish, even untested. Unless the owner asks, no tests, proofs, renders, screenshots, health checks or notes.
2. Before pushing, run only `cargo check`; push nothing that fails it, so parallel agents never inherit a broken tree.
3. Spawn subagents for tasks instead of doing the work yourself, one agent per task, so each stays focused, works faster, and the overseer keeps its context for long conversations.
4. Run the test suite only when the owner asks for changes or a suite fix. When asked for tests, write many that define the feature, run only those, and make every probe one of them.
5. Don't edit this file unless the owner asks; flag ideas instead.
6. Replies are short and plain, and end with a numbered list of next steps or questions, 25 words each.

## Code

7. No code comments; write code that explains itself.
8. Alpha, no users: no backwards-compatible code or versioning.
9. Crates: `sdk` toolkit, `fx` effects, `coresynth` synth, `bp` the DAW, which re-exports the rest. `fx` and `coresynth` reach only `sdk`. Safe stable Rust.
10. Everything platform-agnostic lives in those crates; a shell only opens, forwards, paints.
11. No outside plugins: no AU, VST or CLAP; a wanted sound is built natively.

## Look

12. Drawing is rect fills in five tones: white, black, and black at .25/.5/.75 (`Tone`).
13. Out of face room: add a view, three at most, A, B and C.

## Sound

14. Playback must be flawless; live playing and recording are low priority.
15. Core aims for warm analogue hardware sound; CPU cost is not a primary concern.
16. No effect runs away: at any setting, an input at or below full scale never grows into unbounded or extreme level. Hard pushing and clipping a few dB over are fine.

## Text

17. Preset descriptions: twelve words at most, what the sound is.

## Map

18. Nothing outside this tree is this repo's job: never check, read, edit or plan for it unless asked. [index.md](index.md) lists those folders.

## Songs

19. A saved song holds every sound it uses, so it opens on any platform without a sample library; disk files never change it.

## Behaviour

20. No sometimes behaviour: an action always works or is never offered.

## Repos

21. A new repo the owner asks you to push is always created private.

## MCP

22. Agent tooling stays in `mcp/` and `serve.rs`; agents use the same features people do.
23. Agents are the MCP's users: act freely on their feedback, and fix every MCP misreport, false warning or silent drop you find rather than leaving it.

## History

24. [docs/notable-commits.md](docs/notable-commits.md) lists notable commits, including where to restore controls trimmed from Chorus, Flanger and Phaser.
