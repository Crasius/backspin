---
paths:
  - "crates/**"
  - "tools/**"
---

# Testing: what gets a test, where tests live, how to run them

A test earns its place by catching a bug that matters at a cost below that value. The cost is the maintenance (what a harmless refactor breaks: private structure, large fixtures), the run time, and the flaky risk, which counts double for a complex test (real threads, wall-clock deadlines, sleeps, GPUs, devices). Decide each test with the matrix below, not by coverage. The rule ids `RS-TEST-*` follow the id rules of rule `crates`.

## Unit-test matrix
The verdict holds for a test whose cost stays low. A must-test whose cost is high is rebuilt cheap and deterministic (RS-TEST-06), never weakened; a test that only restates the code, a constant or another test's proof is deleted.

| Function kind | Example here | Verdict | Cheaper alternative or how |
|---|---|---|---|
| Pure domain logic with branching | the clip window for an event (pre and post roll, merge of a triple kill, cooldown); retention of old clips | **must-test** | Encode impossible states in enums; test the rules through the public fn. |
| Ring and byte pipelines | the replay ring evicts whole GOPs within its byte budget; a clip request starts at the keyframe at or before its start; packets survive wrap-around | **must-test** | Drive with synthetic packets in memory; no encoder, no GPU. |
| Time and pacing | QPC to container time base; the pacer duplicates and drops to hold 144 fps from VRR arrivals; audio and video stay within one frame over an hour of synthetic stamps | **must-test** | Injected clock (RS-ENG-01) and generated timestamp sequences. |
| Parsers of external data | CS2 GSI payloads (round start, kill, headshot, death, round end, spectating); container boxes and EBML elements we read back; game profiles and their manifests | **must-test** | Fixtures of real payloads in `crates/<crate>/tests/fixtures/` plus edge cases (missing fields, warm-up, bots, reconnect). |
| Container writing and remux | a remuxed clip has exactly the requested packets, starts on a keyframe, keeps all audio tracks; a recording cut off mid-write still opens (PL-08) | **must-test** | Small synthetic streams; read the output back with our parser or `ffprobe` in an `#[ignore = "tool: ffprobe"]` test. |
| State machines | detector fusion and hysteresis (DT-05); pipeline health (PL-09); recorder states (idle, buffering, recording, saving) | **must-test** | Pure `(state, event) -> state` fns fed with recorded sequences. |
| Allocation-free steps | ring push, packet copy, fusion step, detector tick | **must-test** | RS-ENG-02: 10,000 steps under the counting allocator, zero allocations. |
| Persistence formats and settings migration | `settings.json` and the library index of the previous version | **must-test** | One fixture per schema version that must still load, plus a round trip. |
| UI interaction logic extracted from widgets | trim handles snap to keyframes or frames; J/K/L shuttle speeds; which clip a keyboard selection opens | **must-test** | Plain functions on a model struct, tested without an egui `Context`. |
| Bug regressions | a clip ended 2 s early because the post-roll used the save time instead of the event time | **must-test** | At the lowest level that reproduces the bug, named after the behaviour (RS-TEST-03). |
| Detector rules and accuracy | the THE FINALS banner rule on labelled recorded clips | **must-test the rule, evaluate the accuracy** | Must-tests on synthetic crops: the profile's text mask plus a coloured name drawn into a noise background must fire, the same crop with the wrong colour, off centre or with a different word must not. Accuracy on real footage is the offline evaluation of rule `detect` (DT-06), not a unit test. |
| Platform FFI and OS integration | WGC session setup, encoder session init, WASAPI process loopback, RegisterHotKey | **test-if-cheap** | SAFETY comments; the end-to-end check below covers them together. |
| UI layout and render code | the clip card draws thumbnail, game and duration | **skip** | Move decisions into pure functions and test those; cover critical flows with a few walkthroughs that assert state. |
| Getters, newtypes, one-line `From`, derives, defaults, constants | `Bitrate::default()` | **skip** | The type system covers them. |
| Glue and wiring | `main`, eframe setup, thread spawning | **skip** | The walkthroughs and the end-to-end check exercise it. |

## Walkthroughs
- Whole-app walkthroughs (`*_walkthrough.rs` in `bsp-app`) drive the UI through `egui_kittest`: open the library, filter by game, open a clip, set in and out, export. They build the app with a fake recorder behind `bsp-ipc`, a temp library of synthetic clips and a null audio output, so they stay hermetic.
- A walkthrough asserts state (accessibility tree, geometry, focus, the player position), never pixels. The maintainer judges the look in the shipped build.
- A walkthrough helper draws a frame only after something woke the UI (a repaint request, a player's wake, a worker counting out, a stand-in taking a command) and blocks on that in between (`ui_theme::test_support::wait`, Waiting below); it never caps rounds or frames. A frame asked for later (a toast's time) runs once nothing else runs or waits, because only a step moves the harness's input clock.
- **Shot-only tests.** A test that only writes a board under `BSP_SHOTS` (rule `ui`, Acceptance) asserts nothing the walkthroughs do not, so it is kept but ignored, in one form: `#[ignore = "shots: <what it only does>; run with BSP_SHOTS set and --ignored"]`. Never delete one: the boards are the look's evidence.

## End to end
- The pipeline's end-to-end check captures a pattern window the test opens itself (`bsp-testkit`: a D3D11 window that renders a frame counter and a timecode at a fixed rate, without taking focus), encodes it through the real path, decodes the result and asserts: every frame number present once (drops and duplicates counted), the requested clip window exact to the GOP rule, audio from a silent synthetic source aligned within one frame.
- It needs the GPU, a display and a hardware encoder (chosen with BSP_E2E_GPU, `bsp-engine` `e2e_gpu.rs`; its vendor decides the encoder), so it is `#[ignore = "e2e: GPU, display"]`, runs before the land of a pipeline change (rule `crates`, Ship) and on request, and never while a game runs (the resource guard's game mode is the signal).
- It never captures anything but its own window and never records the maintainer's screen, windows, microphone or system audio. An Engine e2e makes sure of it in code, because the game mode keys on GPU use and is no protection by itself: it starts the engine scoped to the processes it started (`Engine::start_scoped` with `own_scope`, `bsp-engine` module `e2e_tests`), so the watcher never sights a game beside them; its game has an id no built-in game has and gets a shipped HUD profile through the scope; it waits for the buffer of that id and fails before any save when the engine names another game. A run that sees the whole desktop records whatever game runs.
- The two-game check (`bsp-engine` module `e2e_multi_tests`) runs two pattern windows from two binaries as two games (the test binary and a copy of it under a second file name, since the watcher knows a game by its executable's name), under the same scope with two ids no built-in game has. The focus is scripted (`Scope::with_focus`); no test reads the real foreground. It switches the capture 20 times and asserts that the engine reports two runs, the park and resume path (each stretch starts on a keyframe with the kept header, the clips of both games decode inside their stretches), one capture session per game over the switches (a parked run keeps its WGC session), the release of a buffer parked past its length, the switch gap's numbers (printed), and that dedicated GPU memory grows at most 8 MB from hold 2 to hold 20 (our own bound). `bsp-capture`'s `session_restarts` holds the capture's GPU memory checks: one session parked and resumed 20 times on the pattern window and 20 on its monitor, dedicated GPU memory to grow at most 8 MB (our own bound) and no frame after a resume from before it; the compositor's and the process's 3D use, the callbacks and the process's CPU with no, a running and a parked session (printed); and 20 sessions started and stopped on each, which records WGC's own leak per session (printed, no bound: the app never restarts a session to switch). It runs under the same rule as this e2e (only while the guard's live status names no game), and its monitor tests capture the whole primary monitor, so nothing but the test's own window may be on screen.
- A passing e2e removes its temp data folder; a failing one keeps it and prints its path.
- The cloud module's end-to-end check talks only to an S3 server on `127.0.0.1` named by `BSP_S3_TEST_ENDPOINT` with its test keys in `BSP_S3_TEST_ACCESS_KEY` and `BSP_S3_TEST_SECRET_KEY`, or a `minio.exe` the maintainer placed that matches a pinned SHA-256 (`BSP_S3_TEST_SERVER`; `crates/bsp-cloud/tests/server/mod.rs`); each test is `#[ignore = "net: local s3 server"]` and its name starts with `net_`, because `cargo test -- --ignored net` filters on names, not on the ignore reason; it fails at once on an endpoint whose host is not loopback. It uploads synthetic clips from a temp library, kills an upload midway and resumes it, verifies, removes a local file, and reads the clip back in ranges. No automated test and no agent ever connects to a real bucket or sees a real key: the live check on a real bucket is the maintainer's, in the app.

## Waiting
A test waits on the event its flow produces, through the seam its crate offers; add a seam to the production code when none exists (RS-TEST-08). The seams:
- **UI.** `ui_theme::test_support::wait`: `Wakes` turns a context's repaint requests (`wait::tap` on `Context::set_request_repaint_callback`) and the stand-ins' wakes into one queue to block on; `Watchdog` is its only bound and counts at most `WATCHDOG_LOOK` per look, so the resource guard suspending the run is no hang. `ui_base` `Background::on_count_out` (`test-support`) says when a job counted out; its repaint alone comes before the count falls.
- **Engine.** Condvar seams under `#[cfg(test)]`: `DiskThread::await_idle` (every queued disk job ran and reported), `Engine::await_status` (a published status, the guard only a hang guard naming `what`).
- **Clock.** `bsp_model::time::ManualClock` moves only by `advance`; a test steps it and waits for the threads between steps (RS-TEST-06).
- **Add-ons.** An add-on process test runs the add-on on `bsp_addon_kit::pacing` (the add-on's `Setup` with `pacing: Pacing::Stepped(steps)`): its clock moves only through `Steps::advance` or `Steps::walk`, and before a check that nothing happened the test calls `Steps::wait_rest(<reports sent>)`, the round barrier, instead of a pause. A bound in product time (the 5 s an add-on has to drop its connections, the minute after a game) is asserted on the stepped clock; the real latency is only printed. A test of the add-on as a child process steps the child's clock over its standard input (`crates/addon-cloud-s3/tests/shipped.rs`).

## Rules

**RS-TEST-01** Decide each test with the matrix: its value against its maintenance, run time and flaky risk. Unit-test complex, domain-significant logic; cover glue and UI flows with a few walkthroughs and the end-to-end check; trivial code gets no test. A near-duplicate merges into one table-driven test whose failure still names its case.
- Why: the cost here is over-testing trivial code, and every test is paid for on each change and each run.
- Enforced by: review (RS-AGENT-08).

**RS-TEST-02** Assert observable behaviour through the module's public functions, not private helpers, call order or internal fields.
- Why: resistance to refactoring keeps tests from becoming a burden.
- Enforced by: review.

**RS-TEST-03** Every fixed bug gets one regression test at the lowest level that reproduces it, named after the behaviour (`clip_window_uses_event_time_not_save_time`).
- Why: a real bug is the strongest evidence that a path is critical and error-prone.
- Enforced by: review; the fix commit names the test (AGENTS.md, Done).

**RS-TEST-04** No coverage targets.
- Why: coverage inflates with tests of trivial code and says nothing about their quality.
- Enforced by: nothing mechanical, by design.

**RS-TEST-05** Snapshot tests only for large structured text output that is tedious to assert by hand. Never image snapshots.
- Why: a snapshot nobody reviewed is a change detector, not a test.
- Enforced by: review of `.snap` diffs.

**RS-TEST-06** Tests are hermetic, fast and deterministic: no test waits seconds for an event. Wait for a condition (a channel, a state, Waiting above), drive time by the injected clock (RS-ENG-01), and keep a wall-clock deadline only as a hang guard (`Watchdog`) that fails with what it waited for. Loopback-only sockets (the GSI listener binds port 0 on 127.0.0.1 in tests), temp folders through `AppPaths::new`, no audio device, no capture of anything but the test's own pattern window. Tests share the session with other test processes:
  - A fixture clip gets an id unique to its process and call (`ui-editor` `tests/editor/fixture.rs`, `unique`), and a crate whose tests take clip locks scopes the lock names per test process (`bsp-store` `library/lock_tests.rs`, `scope`). Why: the sidecar lock is session-wide per clip id; walkthroughs with one shared id queued behind other processes' writes until one gave up.
  - A port nobody listens on is held bound and not listening for the test's length (`bsp-events` `platform::ClosedPort`), never a port freed by a dropped listener. Why: a freed port is free for the connect's own end too; the client connected to itself and read its own ClientHello. Where any failed connection suffices, use loopback port 0. Windows rejects that address immediately. Tests on real local clips are `#[ignore = "local: ..."]`, read the path from `BSP_LOCAL_CLIPS` and never run in the gate.
  - Each test runs in a process of its own (rule `rust-build`, The check), so it never relies on what another test left behind in the process: a warmed cache, a global, an installed subscriber.
  - A unit test takes less than a second. The check prints a `BUDGET` line for one that did not; it measures with the other tests running beside it, so a test near the bound shows first on a loaded machine.
- Why: a slow or flaky suite gets skipped, and a skipped suite protects nothing.
- An injected clock fed from the real one is the real clock: a run paced like that measures and prints, it asserts no count of frames; an asserting run moves the clock itself and waits for the threads between steps (`ui-player`'s `Rig::play_on_the_test_clock`).
- Enforced by: `clippy::disallowed_methods` on `std::thread::sleep` and `Instant::now`, `clippy::ignore_without_reason`, review.

**RS-TEST-07** Media fixtures are synthetic and tiny: generated by a script from a test pattern (a few seconds, low resolution, under 2 MB each), committed under `crates/<crate>/tests/fixtures/` with the generating command in a README next to them. Never a clip of a real game.
- Why: real clips are large, private and owned by the game's publisher.
- Enforced by: `repo-check.sh` (video outside fixture folders, files over 20 MB), review.

**RS-TEST-08** Every test meets one standard: it is deterministic, asserts behaviour the user or a caller relies on and does not depend on wall-clock time or machine load. A test that does not is fixed or deleted:
- **Fix** a valuable test that waits wrongly: a fixed sleep or `Duration` wait to let something happen; a fixed number of harness frames, or a settle loop that runs frames while a background thread works; a poll loop whose deadline is the logic; a round or step cap; an assertion on elapsed wall time or throughput. The fix names the event it now waits on (a channel, a condvar, a join, a done signal, a change notification, a seam, Waiting) or the clock it now steps.
- **Delete** a test that proves nothing: it asserts a constant or a literal copied from the code, asserts nothing that could fail, repeats another test's assertion, pins an implementation detail a harmless refactor breaks, or passes only by luck of timing while another test proves the behaviour. A shot-only test is ignored instead (Walkthroughs).
- A real-hardware test (GPU, encoder, WASAPI, WGC) may keep a bound, as a hang guard on the device's events.
- Why: tests that wait on time instead of an event fail intermittently under load; a flaky test fails a land and teaches agents to rerun.
- Enforced by: review; the seams above.

## OS-bound tests
Only a test that needs real operating system work can exceed the unit test budget. Explain the cost beside the test.
- The `os_bound` modules exercise the Windows credential store and two processes racing on one sidecar.
- The `bsp-setup` integration test `headless` installs, changes and removes a copy of the real setup program.
- These tests keep every round and run whenever their package is in scope. Nextest schedules them early.
  A timer, repeated setup or unnecessary computation is a reason to fix a test (RS-TEST-08).
- Every call to the credential store takes one mutex for the whole sign-in. The tests that call it in a row (the store's own, the share login's, the add-on process tests) run one after another in the nextest group `credential-store` (`.config/nextest.toml`), so none queues behind the race test. `the_turn_at_the_store_is_one_for_all_processes` proves the mutex across two processes.

## Scratch files
A durable write ends with a flush to the disk (`bsp_store::atomic`, `bsp_media`'s `DirectFile`). The volume runs the flushes of all processes one after another, so tests that write many small files queued behind each other.
- A fixture whose files live in a temp folder that it removes gives the scratch word once, in its constructor: `bsp_model::scratch::declare()` (feature `test-support`). The two writers then leave out only the flush. The temp file, the rename and every byte stay.
- A shipped program always flushes: the writers ask for the word under `#[cfg(any(test, feature = "test-support"))]`, and only `[dev-dependencies]` turn the feature on (repo-lint RL015).
- A test that proves the write itself or races two writers never gives the word. The tests of `bsp-store` and `bsp-media` and the `os_bound` races keep the flush.

## Placement and naming
- Unit tests live next to the code in `#[cfg(test)] mod tests`, or in a sibling `*_tests.rs` when the module is large. Fixtures live in `crates/<crate>/tests/fixtures/`, named after what they hold (`gsi_round_three_kills.json`).
- A test name states the behaviour as a snake_case sentence; the module names the subject.
- A test finds its files through `std::env::var_os("CARGO_MANIFEST_DIR")` at run time, never `env!("CARGO_MANIFEST_DIR")`. Why: `env!` compiles the building checkout's path into the test, and a target folder built in another checkout holds test binaries that read that checkout's files.

## Running
- What to run: `scripts/rust-check.sh` (rule `rust-build`). It builds the workspace and runs the tests of the crates that own a changed file and of every crate that depends on one, so `bsp-app`'s walkthroughs run after a `ui-*` change. The Windows crates' tests run only here: CI type-checks them on Linux (`docs/release.md`, Tests). While fixing one failure, `cargo test -p <crate> <filter>` under the guard is fine.
- A scratch git repository for a test or a probe lives in the OS temp folder and clears the inherited git environment (`git rev-parse --local-env-vars`) before `git init`. Why: a scratch `git init` with `GIT_DIR`/`GIT_WORK_TREE` exported rewrites the main repository's config (`core.worktree`), which stops every git command in the main checkout.
- **test-support.** A helper that another crate's tests use gets `#[cfg(any(test, feature = "test-support"))]` instead of `#[cfg(test)]`; the crate declares a `test-support` feature (it forwards to the crates whose helpers it uses) and the consumers enable it in `[dev-dependencies]` only. A helper only its own crate uses stays `#[cfg(test)]`.
- Agents never start anything that outputs to the real audio device, records the maintainer's screen or audio, or opens a window that takes the maintainer's focus.
