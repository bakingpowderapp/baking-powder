# CLAUDE.md — Baking Powder

A multi-platform DAW in Rust. Every rule here is 35 words at most.

## Work

1. Writing and pushing code is the central focus: commit and push every time you finish, even untested. Unless the owner asks, no tests, proofs, renders, screenshots, health checks or notes.
2. Before pushing, run only `cargo check`; push nothing that fails it, so parallel agents never inherit a broken tree.
3. Spawn subagents instead of doing the work yourself, one agent per task, on the latest Opus at xhigh effort, so each stays focused, works faster, and the overseer keeps its context for long conversations.
4. Run the test suite only when the owner asks for changes or a suite fix. When asked for tests, write tests that define the feature, run only those.
5. Don't edit this file unless the owner asks; flag ideas instead.
6. This repo is public. Before committing, check the diff and message for anything sensitive: the owner's song names, personal names, emails, keys, home folder paths. If found, don't commit; flag it to the owner.
7. Replies are short and plain, and end with a numbered list of next steps or questions, 25 words each.
8. When a segment of work is done and pushed, remove the worktrees, branches, stashes and scratch folders it made. Basically clean up after yourself. 

## Code

9. No code comments; write code that explains itself.
10. Alpha, no users: no backwards-compatible code or versioning.
11. Crates: `sdk` toolkit, `fx` effects, `coresynth` synth, `bp` the DAW, which re-exports the rest. `fx` and `coresynth` reach only `sdk`. Safe stable Rust.
12. Everything platform-agnostic lives in those crates; a shell only opens, forwards, paints.
13. No outside plugins: no AU, VST or CLAP; a wanted sound is built natively.

## Look

14. The Face is the 16 by 16 area that `coresynth` and each `fx` effect take.
15. Drawing is rect fills in seven tones: white, black, and black at .25/.375/.5/.625/.75 (`Tone`); .375 is hover's wash.
16. Out of Face room: add a view, three at most, A, B and C.
17. List text is left-aligned: options and names in a list start at one left edge, never centred.

## Sound

18. Playback must be flawless; live playing and recording are low priority.
19. Audio quality is more important than CPU cost.
20. Sound targets 48 kHz, 24-bit: playback, stored sounds and export. Keep full depth everywhere; higher sample rates aren't a goal.
21. A change made during playback, to a param, switch or bypass, crossfades or glides to its new sound, so it never clicks or pops.

## Text

22. Preset descriptions: twelve words at most, what the sound is.

## Map

23. Nothing outside this tree is this repo's job: never check, read, edit or plan for it unless asked. [index.md](index.md) lists those folders.

## Songs

24. A saved song holds every sound it uses, so it opens on any platform without a sample library; disk files never change it.

## Behaviour

25. No sometimes behaviour: an action always works or is never offered.
26. Controls never wrap: stepping past the first or last value stops there, by arrow, key, wheel or drag. A step that cannot move is not offered.
27. This app is keyboard and mouse only: there are no touch gestures, so never design, mention or plan for touch.

## Repos

28. A new repo the owner asks you to push is always created private.

## MCP

29. Agent tooling stays in `mcp/` and `serve.rs`; agents use the same features people do.
30. Agents are the MCP's users: act freely on their feedback, and fix every MCP misreport, false warning or silent drop you find rather than leaving it.
31. Agents make the MCP's rules, since they are the ones using it: change it liberally on your own judgment, and bring the owner only an important crossroads.

## History

32. [docs/notable-commits.md](docs/notable-commits.md) lists notable commits if we need to "bring back" anything. 
