---
paths:
  - "crates/bsp-detect/**"
  - "crates/bsp-events/**"
  - "crates/bsp-integration/**"
  - "crates/bsp-games/**"
  - "crates/game-*/**"
  - "tools/detect-eval/**"
  - "docs/games.md"
---

# Detection: game events without machine learning

Automatic clips come from two kinds of source. Games with an official local API (CS2 through Game State Integration) report events directly. Games without one (such as THE FINALS) get hand-written detectors that read the HUD and the sound in the frames and audio the recorder already holds: colour classes, layout rules and text masks on fixed HUD regions, and matched filters on the game's audio. A third kind states the events after the match: a match report of the game's publisher. No learned model runs, ships or is trained. The design is in `docs/architecture.md` (Detection). Rule ids are `DT-<nn>`.

## Sources and policy

**DT-01 A source that is not the HUD beats a detector, also when it delivers after the match.** Take a game's events, in this order, from: what the game or its publisher states (an official local API, the game's own files, a publisher's own service under AC-04), then a detector. A source that reads no picture and no sound does not depend on the HUD's language, the resolution, the HUD scale, skins or colour-blind modes. Build no detector for events such a source delivers, also when it delivers them only after the match (a match report): the clips are then cut after the match from the replay buffer. A detector is the last resort: for a game without such a source, or for events wanted live that no such source carries, decided per game.
- Why: a stated event is exact, costs no GPU time and survives a language, a resolution and a HUD patch; a detector is approximate and is redone for each of them.
- Enforced by: review against `docs/games.md`, where each game's section names its sources in this order and, for a detector, why no other source carries its events.

**DT-02 Events, not clips.** Sources emit timestamped events, each of a kind its game declares (`kill`, `assist`, `revive`, `round_win`, a game's own id), with confidence and source. One game moment is one event: a headshot is one `headshot` event, never a `kill` beside it, and no source sends a streak's count. The trigger policy in `bsp-policy` alone turns events into clips, reading a game's rule table and never a kind by name: pre-roll and post-roll per kind, what a kind counts as, streaks counted from the moments, grouping of a fight's or a CS2 round's events into one clip, cooldown, per-game settings. Detectors never save clips.
- Why: one policy keeps clip behaviour identical across CS2, THE FINALS and every later game, and lets the policy be tested as a pure function.
- Enforced by: RL005 (`bsp-detect` cannot reach `bsp-media` or `bsp-ring`), must-tests of the policy (rule `testing`).

**DT-03 A game profile is data.** A profile is a versioned file in its game's crate, one folder per HUD language: `crates/game-<id>/hud/<code>/`: the HUD regions in normalised coordinates per aspect ratio, the colour ranges per class, the text masks, the layout parameters, the audio cues and the thresholds, made for one game and one language. A game declares its event kinds in its crate (`crates/game-<id>/src/events.rs`, `Game::events`), and its profiles name them by id (a banner action's `event`, the kill marker's `event`, the manifest's evaluation kinds); the loader refuses an id the game does not declare. Adding a game adds a game crate with its kinds, its profiles and one line in `bsp_games::GAMES`; adding a language adds a profile folder and one `hud_language!` line; neither adds a code path keyed on a game's name, a language or a kind.
- Why: no `if game == "THE FINALS"` branches and no list of kinds outside the games; the next game reuses the machinery.
- Enforced by: the profile loader (an undeclared id fails the load), the `bsp-games` tests (every shipped profile's ids are its game's declared kinds), review.

## Live budget

**DT-04 Detectors ride on the conversion pass.** The per-pixel work (a colour class per pixel, per-row counts per class, a 1-bit mask of the text band) runs inside the GPU conversion pass on the frame that is converted anyway, at most 10 times per second. Its result, a few KB, goes through a staging ring that the CPU maps two frames later, so neither side ever waits. The CPU rules (layout, text-mask correlation) run on the second CCD and only when the counts show a candidate. Our own budgets: added GPU time at most 0.1 ms per detector tick, CPU time at most 0.2 ms per tick, no allocation per tick (RS-ENG-02). A detector that needs more is redesigned, not given more budget.
- Why: the game's performance comes first; a kill banner stays readable for about 2.5 s, so 10 Hz loses nothing, and a reduction inside a pass that already reads every pixel costs almost nothing more.
- Enforced by: the detector's GPU timestamp queries and tick timers in the engine statistics, the allocation-free test, the game-impact check (rule `pipeline`).

**DT-05 Hysteresis and confirmation.** A live event fires only after its rule holds for a minimum number of ticks and re-arms only after the region clears or the coloured word changes; an event a second source confirms (banner plus kill feed or kill sound) gets the higher confidence.
- Why: a banner fades in over several frames; without hysteresis one kill becomes three events, and without the word-change check two kills in a row become one.
- Enforced by: must-tests of the fusion state machine with recorded tick sequences.

## Rules, not models

**DT-06 Measured precision and recall.** Every detector has an offline evaluation on labelled recorded clips: precision and recall per event kind at the shipped thresholds (a kind scored together with the kinds that count as it), and the clip-level result (each labelled event inside exactly one clip). A rule or threshold change lands with before and after numbers in `docs/games.md`. Our own targets: recall at least 95 % and precision at least 90 % per clip-triggering event kind before a profile auto-clips by default, unless the maintainer decides otherwise.
- Why: a missed kill is a lost clip; a false one is clutter; both are invisible without numbers.
- Enforced by: `tools/detect-eval`, which runs the `bsp-detect` code itself on decoded clips, so the numbers belong to the shipped code; review. Lowering a target needs the maintainer (RS-AGENT-03).

**DT-07 No learned model.** Live detection uses no neural network or other trained model, links no inference runtime and loads no weights. When a game's HUD cannot reach the DT-06 targets with rules, say so with the numbers; whether a model comes back is the maintainer's decision.
- Why: a fixed 2D HUD needs no model; rules cost less, explain every hit and miss, test with synthetic fixtures and need no training data.
- Enforced by: review of dependencies and of the game crates' `hud/` folders.

**DT-08 Profiles are small and described.** A profile is a text file plus its text masks: 1-bit PNGs of HUD words or icons, never whole frames, each under 16 KB. Its manifest records, per mask, the source clip and time it was cut from, the resolution and HUD scale, the game version the profile was verified on, the sha256 of every file and the evaluation numbers. The loader refuses a profile whose files do not match the manifest.
- Why: a mask without its source and numbers cannot be checked or redone after a game patch.
- Enforced by: the loader's hash check, review.

## Data

**DT-09 Recorded footage stays out of the repository.** Clips, extracted frames, labels and evaluation output live in the dataset folder named in `docs/architecture.md` (Detection; outside the repository), never in git. The repository holds only the text masks of DT-08 and small synthetic fixtures (rule `testing`). Agents may extract and view frames of recorded clips in `tmp/` to define regions, cut masks and check labels; those frames are data, not UI screenshots.
- Why: the footage is private and large; the repo stays small and shareable.
- Enforced by: `.gitignore`, `repo-check.sh` (tracked video and files over 20 MB).

**DT-10 Feedback is a label, kept local.** The editor records the user's actions on auto clips (kept, trimmed, deleted) as labels in the local library, opt-in and never sent to anyone: they live in the clip's sidecar, which leaves the PC only with its clip, to the user's own bucket, when the cloud module is on (rule `desktop`, Network); `tools/detect-eval` reads them to measure the detectors and to tune thresholds.
- Why: the user's choices are the best label source we have, and they belong to the user.
- Enforced by: rule `desktop` (Network), review.

**DT-11 Evaluation stays off the game's path.** `tools/detect-eval` runs under the resource guard, decodes with the GPU's video decoder only: the frames stay in GPU memory (`-hwaccel_output_format`) and the filter graph starts with `hwdownload`, so a stream ffmpeg would decode on the CPU fails instead (`tools/detect-eval/src/clip.rs`, module doc). Only on recorded clips, never inside the recorder process.
- Why: decoding hours of 1440p footage is heavy; the player's game comes first.
- Enforced by: the resource guard's game mode, review.

**DT-12 Labels are timed on frames.** A label's time is the first frame that shows the event (VALORANT: the frame the player's own feed line first shows), measured on frames, not read off a review sheet's tile. Before a sheet's tile number names a time, check the sheet's time base on a test clip whose frames carry their own time: ffmpeg's `fps=1` tile `i` shows the picture at about `i + 0.5` s, not at `i`. Spot-check the label times on frames of one test clip before a set is scored. A review brief shows every look-alike that is no event with a picture (VALORANT: the player's assist icon).
- Why: a label timed 0.5 s off sits 1 s from its detection, and two events a second apart then pair with the wrong neighbours, leaving a miss and a false alarm behind.
- Enforced by: the dataset's `SPLIT.md`, which names the label rule and the spot-check before the held-out run; review.
