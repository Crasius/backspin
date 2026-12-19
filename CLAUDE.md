@AGENTS.md

# Claude Code

`AGENTS.md` above is the project contract. This file adds only Claude Code specifics.

## Generated files
- `.claude/skills` and `.claude/rules` are pointer stubs to `.agents/`. Edits go to the source in `.agents/`, never to a stub. The toolkit update („Baukasten aktualisieren“) regenerates them; `sh .agents/hooks/check-claude.sh` finds stale ones.
- Tier to model and effort: `{"small":{"model":"haiku","effort":"medium"},"mid":{"model":"sonnet","effort":"medium"},"large":{"model":"opus","effort":"medium"},"advisor":{"model":"fable","effort":"high"}}`. Every spawned agent and workflow `agent()` call sets `model` and `effort` from it.
- Give builders independent sibling worktrees to avoid nested checkouts. See `.agents/guides/workspace.md`.

## Tools
- Web fetching tier 1 is `WebFetch` and `WebSearch`.
- Nothing wakes a session after its last message. A long job (land, ship, pipeline) started with `run_in_background` re-invokes the session with its notification, so a turn may end only while such a job runs. A child agent waits for its own jobs before its final reply.
- Every build and test runs under a single resource guard (rule `execution`). Respect its limits during games.
- A new screen or a redesign: the design skills `ui-ux-pro-max` (direction), `frontend-design` (build) and `web-design-guidelines` (review), in this order. Missing plugins: name them in the report.
- The app is native egui, so browser tools do not apply to it: its behaviour is checked through kittest walkthroughs that assert state, its look on an own render next to the screens it changes (rule `ui`, Acceptance). Frames extracted from recorded game clips for detector work are data, not UI screenshots (rule `detect`).
