# Plan: move the MCP out of Baking Powder into its own repo and app

## Decision
- Baking Powder becomes a pure DAW: no MCP, no server, no port, no robot, no bridge.
- A second private repo, "Baking Powder MCP" (name to confirm), builds the app that ships: the DAW compiled in from an export, plus the MCP, with live edits as today.
- The MCP follows the DAW. The DAW never changes for the MCP.

## Why
- The MCP is about 15,000 lines, a quarter of `bp`, and the DAW itself uses none of it.
- It has leaked: reply hooks in export, flatten, bounce, duck and swell code, listen-only meters in the engine, a Settings band, a header button.
- In the last 100 DAW commits, 6 were changes the MCP drove into the DAW's song code.

## Shape
- DAW repo: `sdk`, `fx`, `coresynth`, `bp`, `mac`, `export.sh`. Deletions only; nothing added for the MCP.
- MCP repo: `flagship/` (untouched export), `mcp/` (the tools as a crate), `integration/` (host access and the outer app), `update.sh`, its own tests.
- Nobody edits `flagship/`. The integration is applied to a build copy.
- The integration is small, about 110 lines: read the open song and its sounds, replace the song as one undo step, undo, redo, save, a per-tick call, menu items.

## Tools
- Keep: read, write, manual, undo, redo, import, library, save.
- Cut: export, flatten, bounce, swell, duck, reverse, play, stop, heart, rename, move, trash.
- Listen and headroom: leave out at first; they can return later inside the MCP repo on the engine's plain offline render.
- The manual stays in the DAW for Export Manual, reworded so it reads right with no MCP. The LLM guide moves out.

## Steps
1. Settle the open layering failure from `f5ac9c0` and run the full suite for a green baseline.
2. Create the private MCP repo beside the other downstream folders and list it in `index.md`.
3. Export the DAW while the MCP is still inside it. Move `bp/src/mcp/` and `serve.rs` into the new `mcp` crate and reshape them to the thin tool set over the small integration.
4. Move the MCP's tests to the new repo. Prove a round trip in the MCP-enabled app: read, write, undo, save, reopen.
5. Owner uses the MCP-enabled app for a while. The old MCP is still in the DAW, so nothing is lost if something is off.
6. Delete the MCP from the DAW in one segment: `mcp/`, `serve.rs`, the reply hooks, the SERVER band, the robot, the folder-prompt queue, the listen-only meters, MCP wording in the manual. About 15,800 lines.
7. Rework the suite tests that drove the app through the MCP, and drop the MCP layer from the suite's layering check. Run the full suite.
8. Export the pure DAW, run the MCP repo's update, fix the MCP side only, ship.
9. Owner rewords CLAUDE.md rules 11 and 27; `docs/notable-commits.md` records the last commit with the MCP inside.

## Updating from then on
- Run the export, open the MCP repo, say "update the app".
- `update.sh` replaces `flagship/`, applies the integration to a build copy, builds, and runs the MCP repo's tests.
- A failure is fixed on the MCP side only. If a fix seems to need a DAW change, it is flagged to the owner, never made.
- Estimate from the last 100 DAW commits: 76 would have been plain rebuilds, 2 broke MCP code.

## Open decisions for the owner
- Integration as a downstream patch (zero lines in the DAW, my pick) or as about 110 generic lines kept in the DAW (sturdier, but they exist only for an embedder).
- MCP controls in the shipped app: native menu items (smaller, my pick) or the drawn SERVER band and robot as today.
- The six song-code changes the MCP drove: review one by one and keep only what makes sense for the DAW alone.
- Repo name.

## Risks
- A downstream patch can drift as the DAW changes; keeping it small is what keeps updates to a rebuild.
- About 89 suite files reach the MCP through the app; reworking them is the largest hidden cost.
- Bugs that exist only in the shipped build will not show in the pure dev build; the MCP repo's tests are the guard.
- Nothing here has been built or run yet; sizes outside `mcp/` and `serve.rs` are estimates from reading.
