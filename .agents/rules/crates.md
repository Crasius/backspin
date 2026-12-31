---
paths:
  - "crates/**"
  - "tools/**"
  - "Cargo.toml"
  - "Cargo.lock"
  - "clippy.toml"
---

# Crates: the layer table, Backspin's Rust rules, shipping

Rule `rust-build` holds the workspace, lint, toolchain and check contract; rule `rust` the code rules every Rust project shares. This rule holds Backspin's own: the layer table, the RS-* rules with their stable ids (an id never changes meaning and is never reused), the analyzer and the ship. Tests and the unit-test matrix are in rule `testing`; the real-time recording path adds rule `pipeline`. Code comments cite these ids and sections as rule `rust`; they mean this rule.

## Workspace
The layer table. A crate depends only on the crates its row allows (normal, optional, dev or build dependency). The direction table in `tools/repo-lint/src/manifest.rs` holds the same table; change both together. A new crate gets its row before its first commit, so repo-lint checks it from the start. The design behind the table is `docs/architecture.md`.

| Layer | Crate | Holds | May depend on |
|---|---|---|---|
| 0 | `bsp-i18n` | The app's languages: the catalog of ICU messages a crate brings in `locales/<tag>.json`, the language in use, numbers in it, the check of the files. Every crate may depend on it, so no other row names it | backspin-words |
| 0 | `backspin-words` | The messages of a language file: read, checked against each other and the code, written with their values; the app, the SDK, its macros and the tool share it | none |
| 0 | `backspin-contract` | The add-on contract as plain data: what crosses between Backspin and an add-on (clips, views, places, operations, messages), the permissions and their check, a package's manifest, the limits; the whole of it on one page in `contract.txt`, which a test holds | none |
| 0 | `bsp-model` | Time base (QPC ticks, the injectable clock), ids, clip, bookmark and event types (the event definitions games declare), the game catalog's types and match modes (`ModeDef`), settings schema, the add-on ids and switches, a clip's copies | none |
| 0 | `bsp-process` | How a program behaves beside a game: priority, the processors its threads run on by the L3 caches, `EcoQoS`; the recorder, its workers and the add-on host go by this one rule | none |
| 1 | `bsp-testkit` | Test support: `assert_hermetic`, the counting allocator, the pattern-window source, a program killed at its work, synthetic media fixtures | model |
| 1 | `bsp-ring` | The replay buffer: GOP-aligned packet ring with a byte budget | model |
| 0 | `bsp-sqlite` | The SQLite of Windows (`winsqlite3.dll`) behind safe calls: a database, its statements, their rows | none |
| 1 | `bsp-store` | Data folders (`AppPaths`), settings, the clip library and its catalogue, the clip's lock, the packages of add-ons, retention | model, integration, signed, sqlite, backspin-contract |
| 1 | `bsp-signed` | What Backspin signs and whether a signature counts: the proof of an add-on's package, the list of the versions there are, the public keys. Runs on the pipeline's Linux runner too | backspin-contract |
| 1 | `bsp-input` | The recorded mouse and key input: the log, the typing guard, the companion file, the track add-ons get | model, backspin-contract |
| 1 | `bsp-ipc` | Recorder and UI protocol over a named pipe; the host's pipe, the storages' pipes and messages and the data pipe's framing | model, backspin-contract |
| 1 | `bsp-integration` | The contract of a game integration: `Game` as data with its declared event kinds and its sources' definitions, the tracker traits and their erased forms, the check of a game's description, what a game makes Backspin open (`Description::opens`), and the questions the recorder asks a game's code (`GameAsk`, `GameAnswer`) | model, backspin-contract (`Opening`) |
| 1 | `bsp-groups` | What several add-ons put into one place, merged by the groups they name: pure, for every menu of the app and the recorder's tray; the words and icons of the groups Backspin knows itself | backspin-contract |
| 1 | `backspin-macros` | The SDK's macros: settings, facts, events, interfaces and words from plain Rust types, with their faults at the line | backspin-words |
| 2 | `backspin` | The SDK: one struct, plain methods, every place of the app, and the test host (`TestApp`). An add-on knows this crate and nothing else of the repository, so it may use no crate of the app | backspin-contract, backspin-macros, backspin-words |
| 1 | `bsp-view` | An add-on's view whatever paints it: how large each part is, where it stands, what a hand does to it, behind one trait a painter implements (`Stage`); no UI crate | backspin-contract; backspin and view-walks only as dev-dependencies |
| 2 | `bsp-view-walks` | What every painter of a view has to hold: walks of a hand through a real add-on on the painter's own screen, one test each with `walks!`. No program links it | backspin, backspin-contract, view |
| 2 | `bsp-draw` | An add-on's view as a picture without a window, a painter on `bsp-view`: covers, title cards, the layers in an export | backspin-contract, view; input and model only as dev-dependencies |
| 1 | `bsp-wasm` | The door to an add-on's module: the engine's one configuration, the wall's two calls, the few system functions Rust's library needs, the end of a call that never ends | backspin-contract |
| 2 | `bsp-addon-compile` | The `backspin-addon-compile` binary, shipped as `Backspin Add-on Compiler.exe`: makes machine code of a module and asks it what it adds; it runs for a moment and ends, so the compiler is in no program that stays | backspin-contract, wasm |
| 2 | `game-<id>` | One game's facts and code: its event kinds (`events.rs`), payloads, trackers and match modes; its add-on `addons/<id>` carries both, with the HUD profiles and pictures in `game/`; one row for every game crate | model, integration |
| 2 | `bsp-games` | The registry: the games of the packages on this PC in the catalog's order, what the recorder needs the add-on host for (`Needs`) and the games known by name only; the only crate that may depend on a game crate, and only behind the feature `from-crates` (tests, `detect-eval`) | model, integration, store, backspin-contract (what a package says of itself), every `game-*` crate; detect only as a dev-dependency |
| 3 | `bsp-gpu` | The D3D11 device on the chosen adapter, texture pool, colour conversion and ROI shaders | model |
| 3 | `bsp-audio` | WASAPI loopback, process loopback and microphone capture, QPC stamps, resampling | model |
| 3 | `bsp-media` | Containers: MP4 and fragmented MP4 writing and reading, clip remux with edit lists, probing, the codec configurations, the decoded picture in memory and the still recipe (which frames, scaling, RGBA), AAC decode; no video decoder | model |
| 2 | `bsp-policy` | The clip trigger policy, generic over the games: pre and post roll, one clip per fight or round, streaks, cooldown, the replay buffer's limit; the split of a long recording by the same rules | model |
| 3 | `bsp-events` | Event sources, generic over the games: the GSI listener and config install, the poll threads and the loopback client, the stats-files watch, the match report's fetch and replay through the policy | model, integration, policy, sqlite; games only as a dev-dependency |
| 3 | `bsp-detect` | Frame and audio detectors without machine learning: colour, layout and text-mask rules on the class masks of `bsp-gpu`'s region pass, audio cue matching, fusion, the profile loader | model, integration; games only as a dev-dependency |
| 3 | `bsp-sdk` | The vendor runtimes the hardware encoder records through on AMD and Intel: AMF's and oneVPL's loaders, FFI declarations, objects and status names; NVENC's loader is in `bsp-encode` | model |
| 4 | `bsp-capture` | Windows.Graphics.Capture sessions, frame pacing, game window discovery | model, gpu; games only as a dev-dependency |
| 4 | `bsp-encode` | Hardware video encoders (NVENC first), packet output | model, gpu, sdk |
| 4 | `bsp-decode` | The graphics card's video decoder through Windows' D3D11 video interface, one way for every vendor: streams, what a card plays, stills, the pattern backend for tests; never a CPU decoder | model, gpu, media |
| 4 | `bsp-cloud` | What a storage is made of: the target contract, the S3 target and the network folder, the upload journal, the schedule and its gates, pacing, the ranged byte source with its cache, credentials. Only the host links it | model, store, media |
| 5 | `bsp-engine` | The recording pipeline: wiring, health, statistics, clip saves | backspin-contract, draw, every `bsp-*` crate of the recording path in layers 0 to 4 |
| 6 | `bsp-recorder` | The `backspin-recorder` binary, shipped as `Backspin Recorder.exe`: tray, hotkey thread and its input capture, IPC server, process priority and CPU sets, the line to the add-on host | backspin-contract, groups, model, store, ipc, integration, games, engine, input, process; cloud, host, media, studio and wasm only as dev-dependencies |
| 7 | `ui-shell` | The app's window: its loop, its graphics device's life, the painter that draws egui with Direct3D 11 and the videos below or within the page (`film`), behind what the app sees of it (`App`, `Frame`); for the walkthroughs the app opened without a window and its frames as pictures, drawn by that painter on Windows' software renderer (`test_support`) | model, gpu |
| 7 | `ui-theme` | What egui code needs without a window: theme (palette, tokens, style, fonts, icons, motion), text, zoom, keys, the pointer rules, the toasts' model, the caption facts, the UI test support; no `eframe`, no Windows call | model; ui-shell only for the test support |
| 7 | `ui-base` | The window and platform FFI, background work, caches, frame metrics; the `#[global_allocator]` | model, store, ui-theme |
| 8 | `ui-widgets` | The atom widgets | model, store, ui-theme |
| 5 | `bsp-storage` | The engine of an add-on that keeps clips elsewhere: the loop over `bsp-cloud`, the streams, a clip's actions, the addresses somebody else signs, the files of public links; behind one door (`bsp_storage::storage`). Only the host links it | backspin-contract, model, store, ipc, cloud, media, decode, process |
| 5 | `bsp-studio` | What add-ons make of clips: joined videos, copies to share, changed sound, drawn pictures; asks the recorder's export worker and puts the result into the library | backspin-contract, draw, ipc, media, model, store |
| 6 | `bsp-host` | The `backspin-host` binary, shipped as `Backspin Host.exe`: runs the add-ons, a thread for each awake one, does what they ask within their permissions, serves the app and the recorder over a pipe | backspin-contract, cloud, events, games, input, ipc, model, process, signed, storage, store, studio, wasm; media only as a dev-dependency |
| 9 | `bsp-setup` | The setup (`backspin-setup`, shipped as `Backspin Setup.exe`): installs, updates and removes the programs and the add-ons from the payload appended to its own file; its own window, links no program it installs | backspin-contract, model, store, ui-theme, ui-widgets; signed only as a dev-dependency |
| 9 | `ui-view` | What add-ons show, drawn by the app: the places, their switches and order, and the app's painter on `bsp-view` with the widgets behind a view | backspin-contract, draw, groups, view, ui-theme, ui-widgets; backspin, model and view-walks only as dev-dependencies |
| 9 | `bsp-addon-stage` | Add-ons at work inside a test of the app: the add-on as native code, the host's own hand on clips and files, an answer with the next frame. No program links it | backspin, backspin-contract, cloud (the keys the host keeps, in memory), host, store, ui-view; ipc, media, model, storage, wasm and, for the tests that click through the storages' pages, ui-theme and ui-widgets only as dev-dependencies |
| 8 | `ui-player` | Decode thread, the thread that shows the pictures, audio clock | model, gpu, media, decode, ui-shell, ui-theme, ui-base |
| 9 | `ui-library` | Library grid, the add-ons' headings and groups, filters, thumbnails | backspin-contract, groups, ui-view, model, store, ipc, media, decode, ui-theme, ui-base, ui-widgets, ui-player; backspin (what drawing a shipped add-on costs) and addon-stage only as dev-dependencies |
| 9 | `ui-overlay` | How the user moves, sizes and styles the layers of add-ons on a picture: the canvas, the pieces of a layer, the tray, the inspector | backspin-contract, ui-view, model, input, ui-theme, ui-base, ui-widgets; store, draw and addon-stage only as dev-dependencies |
| 9 | `ui-editor` | Trim timeline, export, the lane of the recorded input, the layers of add-ons over the picture | backspin-contract, ui-view, model, store, input, media, ui-theme, ui-base, ui-widgets, ui-player, ui-overlay; addon-stage only as a dev-dependency |
| 9 | `ui-settings` | Settings, game profiles, onboarding | backspin-contract, model, store, ipc, integration, games, input, ui-view, ui-theme, ui-base, ui-widgets, ui-overlay; addon-stage only as a dev-dependency |
| 10 | `bsp-app` | The `backspin` binary, shipped as `Backspin.exe`: `main`, app shell, the line to the add-on host and the storages, the walkthrough tests | model, games, policy, store, ipc, media, decode, input, backspin-contract, draw, groups, every `ui-*` crate; addon-stage only as a dev-dependency |
| tool | `tools/repo-lint` | The repository rules clippy cannot check (Analyzer, below) | none |
| tool | `tools/detect-eval` | Detector evaluation on recorded clips and profile maintenance (rule `detect`, DT-06, DT-08); never shipped | model, detect, games, integration |
| tool | `tools/render-icon` | Renders the app icon from its SVG master into the committed `.ico` and window PNG; never shipped | none |
| tool | `tools/ac-proof` | The anti-cheat proof (rule `anticheat`, AC-02, AC-03): runs the product's own reads against a process and fails when one opens it, holds a handle to it or sends a message to its windows; its ignored test runs it against the pattern window; never shipped | capture; model and testkit only as dev-dependencies |
| tool | `tools/backspin` | The add-on author's command `cargo backspin` (new, dev, test, preview, shot, pack); never shipped with the app | backspin, backspin-contract, backspin-words, groups, integration, ipc, model, store, view, wasm, ui-theme, ui-view, ui-widgets |
| tool | `tools/addon-release` | Brings one of our add-ons out alone, in the job of its tag: proves and seals its package, writes the list of the versions there are (`docs/release.md`, An add-on alone); never shipped | backspin-contract, signed |
| tool | `tools/demo-library` | Fills the library of another profile with invented clips and matches; never shipped | backspin, backspin-contract, input, model, store |
| tool | `tools/sample-clips` | Draws those clips' videos, no footage of anybody; never shipped | engine, model |

`bsp-testkit` is a dev-dependency of every crate except `bsp-model` (a cycle), `ui-shell`, `ui-theme`, `ui-base`, `ui-widgets`, `ui-overlay`, `ui-view` and the crates an add-on or its module is made with (`backspin*`, `bsp-view`, `bsp-view-walks`, `bsp-draw`, `bsp-wasm`, `bsp-addon-compile`); the direction table in `manifest.rs` lists it per crate.

- Game integrations plug in: a game is a crate `crates/game-<id>` that depends on `bsp-model` and `bsp-integration` only, opens nothing and builds for `wasm32-wasip1`, and a package `addons/<id>` that brings it (`docs/architecture.md`, Game integrations, Adding a game). Outside module `crates` of `bsp-games` (tests and `detect-eval`), nothing in `crates/` names a game crate or keys on a game's id; the machinery in `bsp-events`, `bsp-detect` and `bsp-engine` takes a `&Game`. The direction table's `game-*` row covers every game crate, so a new game adds no row.
- The base and the add-ons (the picture is `docs/architecture.md`, Add-ons). `bsp-recorder`, `bsp-app` and everything they link hold no add-on code: they link `backspin-contract` as data and never `bsp-host`, `bsp-wasm`, `bsp-storage`, `bsp-cloud`, a web view or a script engine, and load no library but a driver's from System32 (RL019, RL018, on the graph `cargo tree` prints for the two, external crates included). A network client is allowed anywhere. An add-on (`addons/*`) knows the SDK `backspin` alone. No `ui-*` crate depends on `bsp-cloud`: the player reads a clip through `bsp-media`'s byte source, the pages get a storage's state as `bsp_ipc::storage` data from `bsp-app`.
- Keep this direction. The engine never depends on a UI crate; a UI crate never depends on capture, encode, detect or the engine: the app talks to the recorder only through `bsp-ipc`, so nothing the UI does can stall a recording. repo-lint RL005/RL006 check it (RS-DO-03).
- `bsp-testkit` exports the counting allocator as a type; a test binary that needs it installs it with `#[global_allocator]` (RS-ENG-02). Test binaries that link `ui-base` never do: `ui-base` owns the app's global allocator, and two in one binary fail to link.
- Workspace members: the root `Cargo.toml` lists `crates/*` and `tools/*`, so a new crate or tool is a member from its first commit. repo-lint RL005 reports any `crates/<name>/Cargo.toml` that is not a member, so no crate escapes the checks.
- Test helpers that another crate's tests need sit under `#[cfg(any(test, feature = "test-support"))]`. The feature only adds items; it never removes one that shipped code calls. Only `[dev-dependencies]`, `[features]` and `bsp-addon-stage`, which no program links, turn it on (RL015, rule `testing`).
- Windows 11 x64 is the only target. Platform-neutral crates (`bsp-model`, `bsp-ring`, `bsp-store`, `bsp-ipc` types, `bsp-policy`, the fusion part of `bsp-detect`) hold no Windows types, so their logic stays testable without a GPU, a display or a game.

## Dependencies
Rule `rust`, Dependencies, holds the workspace table and `cargo add`. Backspin adds:
- Write one comment above a dependency when its reason or its feature choice is not obvious.
- HTTP goes through the workspace's client, `ureq` (rule `desktop`, Network): any crate may use it. A second HTTP stack beside it costs binary size and a second TLS setup, so it needs a reason no `ureq` feature covers (Footprint, below).
- No native library ships: the vendors' encoder runtimes (NVENC, AMF, oneVPL), Media Foundation's AAC encoder, D3D11 and WASAPI are system or driver DLLs. No video decoder crate is linked at all (repo-lint RL020). A native library that joins later is linked dynamically, pinned to one version, fetched by a script into a git-ignored folder and shipped next to the binaries in `dist/` with its licence text; an FFmpeg build would be LGPL, without `--enable-gpl` or `--enable-nonfree`.
- `windows` and `windows-sys` get only the feature modules the code calls. A feature module that holds a banned API (rule `anticheat`) is no reason to call it.
- Vendor a crate only when no release does what the app needs and the fix is not released upstream. The copy lives in a `vendor/<crate>` folder of the crate that needs it, wired in through `[patch.crates-io]` in the root `Cargo.toml`; repo-lint and the format step of `scripts/rust-check.sh` skip every `vendor/` folder. Its `README.md` names the upstream, the base version, each local patch and when to drop the copy.
- Footprint is a feature. The recorder idles in the tray for hours next to a game: weigh binary size, memory and startup cost before you add a crate; prefer a few lines of our own over a large crate for a small need (RS-AGENT-07). Budgets: rule `pipeline`, PL-07.

## Lints
**RS-LINT-01** Declare lint levels once in `[workspace.lints]`, group entries at `priority = -1` so single lints override them; thresholds go in `clippy.toml`.
- Why: one place makes the contract visible and diffable instead of living in command-line flags.
- Enforced by: Cargo `[lints]`, the gate and ship command `-D warnings`.

**RS-LINT-02** Keep clippy's default groups and add `pedantic` as a warn group. A pedantic lint the team rejects on principle is allowed once in `[workspace.lints.clippy]`, with its reason and its finding count in the comment above it. Never enable `restriction` or `nursery` as groups.
- Why: pedantic carries most readability lints; restriction and nursery hold contradictory and unstable lints that must be picked one by one.
- Enforced by: `[workspace.lints.clippy]`.

**RS-LINT-03** Take restriction and nursery lints one by one, each in `[workspace.lints.clippy]` under a comment that names the RS rule it serves. `expect_used` stays off: an `expect` that names its invariant is allowed. Tests may unwrap, panic, print, `dbg!` and index (`allow-*-in-tests` in `clippy.toml`).
- Why: each blocks a pattern agents produce or a rule here states.
- Enforced by: `[workspace.lints.clippy]`, `clippy.toml`.

**RS-LINT-04** Suppress a lint only with `#[expect(<lint>, reason = "...")]` on the narrowest item, the reason naming the real cause. Never `#[allow]`.
- Why: `#[expect]` warns when the lint stops firing, so suppression debt can only shrink, and the reason is checked instead of being a free comment.
- Enforced by: `clippy::allow_attributes`, `clippy::allow_attributes_without_reason`.

## Rules for agents

**RS-AGENT-01** A build alone cannot prove delivery. Verify affected crates, any relevant `pipeline` or `detect` checks, integration and shipping (AGENTS.md, Done).
- Why: LLM-written Rust has the most compile and runtime failures of four measured languages (arXiv 2608.00661); runtime failures survive compilation, and a recorder's failures (dropped frames, desynced audio) are runtime failures.
- Evidence comes from scoped Rust checks and the installed build.

**RS-AGENT-02** Never end a borrow or lifetime error with `.clone()`, `Rc<RefCell<_>>`, `Arc<Mutex<_>>`, a `'static` bound, `Box::leak`, `mem::forget` or `ManuallyDrop`. Restructure: borrow the field instead of `self`, return owned data from the background task, end the borrow before the mutation. When a clone is the right answer, say why in the commit message.
- Why: these compile but move the bug to runtime (RefCell panics), leak memory or allocate every frame.
- Enforced by: `clippy::mem_forget`, `clippy::redundant_clone`, RS-DONT-01/02, review.

**RS-AGENT-03** Never silence to get green: no `#[allow]`, no `#[expect]` without a reason naming the cause, no `#[ignore]` on a failing test, no weakened assertion, no deleted failing test, no loosened level in `Cargo.toml`, `clippy.toml`, `rustfmt.toml`, `tools/repo-lint/file-lengths.allow`, a perf budget or a detector threshold unless the maintainer asked.
- Why: an agent that optimizes for a passing gate lowers the gate; every loosening must be a visible maintainer decision.
- Enforced by: `clippy::allow_attributes(_without_reason)`, `clippy::ignore_without_reason`, repo-lint RL002, review of any diff to those files.

**RS-AGENT-04** Format only what you touch, with rustfmt (rule `rust`, Check). No PostToolUse formatter hook and no workspace-wide `cargo fmt` in a parallel worktree.
- Why: a hook that rewrites files behind the agent makes its file state stale; a workspace run in one worktree touches files another agent edits.
- Enforced by rustfmt and review.

**RS-AGENT-05** Never rely on memory of a fast-moving API: egui and eframe, `windows` (windows-rs) and the vendors' encoder interfaces change between versions. Read docs.rs for the pinned version, the source in `~/.cargo/registry` or the vendor header before you use a method or a struct field. Run clippy on the touched crate after each logical edit, not only at the end.
- Why: a short edit-compile loop catches invented methods early; a wrong field in an FFI struct compiles and corrupts memory.
- Enforced by: review of every FFI struct against its header.

**RS-AGENT-06** Leave no `todo!()`, `unimplemented!()`, `dbg!()`, `println!`/`eprintln!`, `TODO`/`FIXME` comment, commented-out code or parallel old and new code path in a commit.
- Why: these are agent-loop leftovers; in a tray app they ship as panics or console noise nobody sees.
- Enforced by: `clippy::todo`, `unimplemented`, `dbg_macro`, `print_stdout`, `print_stderr`, repo-lint RL012, review for dead code.

**RS-AGENT-07** Never add a crate, a feature flag or async to solve a small problem. A new dependency follows Dependencies. Pure logic (ring arithmetic, clip windows, trigger policy, fusion) stays synchronous, without tokio types in its signatures.
- Why: footprint is a feature, and synchronous pure functions test without a runtime.
- Enforced by: Dependencies, repo-lint RL011, review.

**RS-AGENT-08** Never write tests to show coverage, and never accept a snapshot change without reading its diff. The unit-test matrix in rule `testing` decides what gets a test.
- Why: tests of trivial code are pure maintenance cost and fail on harmless refactors.
- Enforced by: review against rule `testing`.

## Don'ts

**RS-DONT-01** Never clone to make a borrow error go away. A `.clone()` of a `String`, `Vec` or state struct in a loop, on the `update` path or on a pipeline thread is a review trigger; `Rc`/`Arc` clones and `Copy` types are exempt.
- Why: it hides the ownership design and allocates every frame.
- Enforced by: `clippy::redundant_clone`, `implicit_clone`, `unnecessary_to_owned`, `clone_on_copy`, review.

**RS-DONT-02** Never use `RefCell` or `Rc<RefCell<T>>` as the default for shared app state. Pass `&mut State` or the needed `&mut` field down the widget calls. Where interior mutability is unavoidable, keep each borrow inside one statement, never across a callback or an egui closure.
- Why: RefCell moves the borrow rules to runtime; with `panic = "abort"` in release the process dies, and for the recorder that loses the replay buffer.
- Enforced by: review; `clippy::await_holding_refcell_ref` and `await_holding_lock` for the async case.

**RS-DONT-03** Write `unsafe` only in `platform/` modules. There each block carries a `// SAFETY:` comment with its preconditions, holds one unsafe operation and sits in a safe function; the module carries `#![expect(unsafe_code, reason = "...")]`. COM and D3D11 objects are held in owning wrappers that release them on drop; raw pointers never leave the `platform/` module. Some `windows` types carry a hand-written `Drop` in the crate's `src/extensions/` (`PROPVARIANT` runs `PropVariantClear`); read it before you build one by hand, and keep a value that only borrows memory in `ManuallyDrop`.
- Why: a small, auditable blast radius. Capture, encode and audio need FFI; the rest of the code never does. A `VT_BLOB` `PROPVARIANT` that pointed at stack memory was freed by its `Drop` and ended the process with `STATUS_HEAP_CORRUPTION` (bsp-audio's process-loopback activation).
- Enforced by: `unsafe_code`, `clippy::undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block`, repo-lint RL007. Edition 2024 adds `unsafe_op_in_unsafe_fn`.

**RS-DONT-04** Never panic on data from outside the process. GSI JSON, container bytes, NVENC status codes, HRESULTs, settings files, game profiles and IPC messages use `get()`, checked arithmetic and `?`, not indexing, `unwrap` or `as` narrowing.
- Why: release builds abort on panic, so one malformed payload kills the recorder and its replay buffer.
- Enforced by: `clippy::unwrap_used`, `panic`, `get_unwrap`, `unwrap_in_result`; every module that parses external data adds `#![warn(clippy::string_slice, clippy::indexing_slicing)]`.

**RS-DONT-05** Never drop a `Result` or `#[must_use]` value with `let _ =` or a bare call. Handle it, log it, or bind it to a named `_reason` with a comment that says why it may fail silently. An `HRESULT` is a `Result`.
- Why: a dropped error in a pipeline thread is a silent dead end: the recording stops and nobody knows.
- Enforced by: rustc `unused_must_use`, `clippy::let_underscore_must_use`.

**RS-DONT-06** Never block the egui update path: no `block_on`, `std::thread::sleep`, `Command::output`/`status`, unbounded synchronous file reads, or a `Mutex::lock` that another thread holds for long. Disk, decode and IPC work runs on background threads; a finished task wakes the UI with one repaint, nothing polls. The pipeline threads have the stricter rule PL-01.
- Why: `update` runs on the UI thread every repainted frame; a block freezes input and rendering.
- Enforced by: `disallowed-methods` in `clippy.toml` (`#[expect(clippy::disallowed_methods, reason)]` where a worker thread, a test driver or a CLI probe owns the thread), repo-lint RL013 for `block_on`.

**RS-DONT-07** Never put `#![deny(warnings)]` in source. Warnings become errors only through `-D warnings` on the command line.
- Why: in-source deny turns every new compiler or clippy release into a build break.
- Enforced by: repo-lint RL009.

**RS-DONT-08** Never name a type `*Manager`, `*Service`, `*Helper` or `*Handler`, or a module `utils`, `helpers`, `common` or `misc`. Name the work (`ReplayRing`, `GsiListener`, `ClipWindow`, `KillBannerDetector`).
- Why: a role suffix names no responsibility, so the type grows without a boundary.
- Enforced by: repo-lint RL003, RL004.

## Dos

**RS-DO-01** Name per the Rust API Guidelines: no `get_` prefix on getters; `as_` (free view), `to_` (expensive or borrowed to owned), `into_` (consumes self). The guidelines are defaults with a written exception, not law.
- Why: the name tells the reader cost and ownership at the call site.
- Enforced by: `clippy::wrong_self_convention`; the `get_` prefix is review.

**RS-DO-02** Pin the toolchain (Toolchain).
- Why: each release adds and moves clippy lints; an unpinned toolchain turns `-D warnings` into a random break.
- Enforced by: `rust-toolchain.toml`.

**RS-DO-03** Keep the crate dependency direction (above).
- Why: a UI crate that links the engine can stall a recording; an engine crate that pulls in egui needs a window to test.
- Enforced by: repo-lint RL005, RL006.

**RS-DO-04** Units in types: media time is a `bsp_model` type in QPC ticks or a rational time base, never a bare `f64` of seconds or an `i64` without a unit; byte budgets, bitrates and frame rates are newtypes. Convert at the boundary (FFmpeg time bases, WASAPI positions) with checked arithmetic.
- Why: a mixed-up time base desyncs audio and video by a constant factor and passes every test that uses one stream.
- Enforced by: review; `clippy::cast_possible_truncation`, `cast_precision_loss` in time code.

## Engine

**RS-ENG-01 Injectable clock.** Code reads time only through the clock in `bsp-model` (QPC in production, a manual clock in tests). `Instant::now` and `SystemTime::now` are disallowed elsewhere.
- Why: capture, audio and events must share one time base (PL-06), and pipeline tests must drive time without waiting on it (RS-TEST-08).
- Enforced by: `disallowed-methods` in `clippy.toml`; the clock implementation carries the one `#[expect]`.

**RS-ENG-02 Allocation-free steady state.** Each pipeline step that runs per frame, per packet or per audio buffer (ring push and evict, packet copy, timestamp mapping, detector tick, fusion step) has a test that warms it up, runs 10,000 steps under the `bsp-testkit` counting allocator and asserts zero allocations. The allocator never ships.
- Why: an allocation on a 144 Hz path is a latency spike and heap churn next to the game; the test proves the absence, review cannot.
- Enforced by: the tests, review of new steps (rule `pipeline`, PL-03).

**RS-ENG-03 Bounded everything.** Every queue, buffer, cache and channel on the recording path has a stated capacity and a stated overflow policy (drop oldest, drop newest, or back-pressure) in its module doc, and counts what it drops.
- Why: an unbounded queue turns a slow encoder into growing memory and seconds of latency instead of a visible drop.
- Enforced by: review; `bsp-engine` statistics expose every counter (PL-02).

## Errors and platform code
- Libraries return typed errors (`thiserror`) or `io::Error` with context. `expect` only for true invariants, naming the invariant.
- Platform code lives in `platform/` modules. Shared code never calls Win32, COM or D3D directly.
- Comments say why, not what. Module docs (`//!`) explain the design and its trade-offs; keep them true when you change the behaviour.

## Readability

**RS-READ-01** Guard clauses with `let ... else` and `?` instead of `if let` or `match` pyramids; let-chains merge nested `if let` with conditions.
- Why: the success path stays at one indentation level, each condition next to its exit.
- Enforced by: `clippy::manual_let_else`, `question_mark`, `collapsible_if`, `collapsible_match`.

**RS-READ-02** Option and Result combinators for one-step transforms; `match` when two or more arms carry logic. No chain of more than about four adapters with nested closures: name the intermediate with a `let`.
- Why: combinators are compact for simple transforms; nested `map_or_else` reads worse than a match.
- Enforced by: `clippy::manual_map`, `manual_unwrap_or`, `map_unwrap_or`, `manual_ok_or`; chain length is review.

**RS-READ-03** At most four levels of control flow inside a method and about 80 lines per function. A growing egui panel function splits into widget functions that take only the data they draw.
- Why: small functions are the boundary that keeps a reader oriented.
- Enforced by: `clippy::too_many_lines` (80) and `clippy::excessive_nesting` (threshold 6: clippy counts the impl, the fn body and every closure as blocks).

**RS-READ-04** File length in shipped lines: no file over 700 unless it has an entry in the allowlist, and an allowlisted file never grows past its entry. Above 400, split by topic. Large test modules move to a sibling `*_tests.rs`, which does not count.
- Why: a file is the module boundary a reader scans; a long one hides its parts.
- Enforced by: repo-lint RL001/RL002 with the shrink-only allowlist `tools/repo-lint/file-lengths.allow`.

**RS-READ-05** Bind a compound condition to a named bool before an `if` that produces a value; no nested if-else in value position; a two-variant enum instead of a bool parameter.
- Why: the name says what the test means; `start(true, false)` is unreadable at the call site.
- Enforced by: `clippy::nonminimal_bool`, `fn_params_excessive_bools`, `struct_excessive_bools`; naming is review.

**RS-READ-06** One inherent `impl` block per type, in the module that defines it. Trait impls are exempt.
- Why: scattered inherent impls are a partial class without a boundary between topics.
- Enforced by: `clippy::multiple_inherent_impl`.

**RS-READ-07** At most seven parameters; group the rest into a struct and name complex types with an alias or newtype.
- Why: long parameter lists and nested generics are the main noise in signatures.
- Enforced by: `clippy::too_many_arguments` (7), `type_complexity`.

**RS-READ-08** Explicit imports; no glob imports except crate preludes and `use super::*` in test modules.
- Why: reader and agent see where each name comes from without an IDE.
- Enforced by: `clippy::wildcard_imports`, `enum_glob_use`.

**RS-READ-09** A module folder holds at most 12 shipped files; above that it splits into sub-modules or carries a `.module-budget` whose first line gives the reason.
- Why: a flat folder of many files hides its sub-topics.
- Enforced by: repo-lint RL008.

## Performance

**RS-PERF-01** Treat `update()` as a hot loop: nothing per frame proportional to library size or clip length except drawing the visible items. Cache derived data (thumbnails, waveform peaks, timeline strips, galleys) keyed by a content id, with a size limit and an eviction rule stated in the module doc.
- Why: egui reruns the UI code on every repaint; idle costs nothing only while each repaint is cheap.
- Enforced by: review, profiling (RS-PERF-04).

**RS-PERF-02** Virtualize long lists and grids (the clip library, timeline thumbnails) with `ScrollArea::show_rows` or `show_viewport`.
- Why: laying out thousands of clip cards each frame costs milliseconds for cards nobody sees.
- Enforced by: review; frame times on a large fixture library.

**RS-PERF-03** Never call `ctx.request_repaint()` unconditionally in `update()`. Use `request_repaint_after` for timers and playback; background tasks wake the UI once when data arrives.
- Why: an unconditional repaint turns zero idle CPU into a 60 to 240 Hz busy loop.
- Enforced by: review; idle check of `dist/Backspin.exe` (frame stats show no frames while idle).

**RS-PERF-04** Measure before optimizing: build with `--profile profiling` (release with line tables, not stripped) and profile with samply or Windows Performance Analyzer; GPU work with PresentMon and the GPU timing queries of `bsp-gpu`. A perf change lands with a before and after number or a named per-frame cost. Where no sampling profiler runs without elevation (ETW CPU sampling needs it), the end-to-end check's CPU meter and stage timers (`bsp_testkit::cpu`, `BSP_E2E_STAGES=1`) give the recorder's CPU per thread and per stage.
- Why: release strips symbols; without a profile the effort goes to guessed hotspots.
- Enforced by: `[profile.profiling]` in the root `Cargo.toml`, review.

**RS-PERF-05** All `[profile.*]` settings live in the root `Cargo.toml`. Change release `lto` or `codegen-units` only with measured build time, binary size and the recorder's CPU in the end-to-end check.
- Why: Cargo ignores profiles in member manifests.
- Enforced by: repo-lint RL010, root `Cargo.toml` review.

**RS-PERF-06** Share immutable data with `Arc<str>`, `Arc<[T]>`, pooled buffers or ids into a store instead of cloning `String` or `Vec`. Encoded packets move by ownership or live in the ring's arena; they are never copied per consumer.
- Why: per-frame allocation and copying is the common hidden cost of both immediate-mode UIs and media pipelines.
- Enforced by: clippy perf group, `needless_pass_by_value`, `large_types_passed_by_value`, `redundant_clone`, RS-ENG-02.

**RS-PERF-07** Run expensive work (remux, smart-cut re-encode, thumbnail strips, offline detection) on background threads with a size or time budget, at below-normal priority on the second CCD while a game runs (rule `pipeline`, PL-05), and show progress until the result arrives.
- Why: frame time stays bounded whatever a clip holds, and a clip export never costs the game a frame.
- Enforced by: review; RS-DONT-06 bans the blocking forms.

**RS-PERF-08** Build for the x86-64 baseline. Use SIMD only behind a run-time check: `is_x86_feature_detected!` and a `#[target_feature(enable = "...")]` function, a scalar fallback, and a test that both paths agree. Never set `target-cpu` or `-C target-feature` in a config, a profile or `RUSTFLAGS`. A loop gets SIMD only when it still costs more than 2 % of its process's CPU after a scalar attempt (our own threshold).
- Why: the shipped binary runs on every x86-64 CPU, and the recorder's CPU goes to driver and OS calls that no instruction set reaches.
- Enforced by: review.

## Analyzer
`tools/repo-lint` checks the rules above that clippy cannot: file length (RL001/RL002), names (RL003/RL004), crate direction and UI crates (RL005/RL006), unsafe placement (RL007), folder budgets (RL008), `deny(warnings)` (RL009), member profiles (RL010), workspace dependencies (RL011), TODO comments (RL012), `block_on` in app and pipeline code (RL013), its own waivers (RL014), the `test-support` feature outside tests (RL015), banned process, hook and input APIs (RL016, rule `anticheat`), no library loading in the base (RL018), nothing the base links is add-on code, a web view or a script engine (RL019, rule `desktop`), and no program links a video decoder crate or names Media Foundation's decoders (RL020); RL017 is retired. Each check, its waiver comment and its registry is documented in `tools/repo-lint/README.md`.
- Run `sh scripts/repo-lint.sh --base <rev> <paths>` on changed paths including deletions. The default `HEAD` misses an allowlist raise once committed.

## Ship
Done means the maintainer's running copy is the new build (AGENTS.md, Done). After verifying the merge and updating `main`, the lead ships from the main checkout: `pwsh -NoProfile -File scripts/ship.ps1 -Stop -Start`, plus `-StartApp` when the change is in the UI. Run it as a background job outside the resource guard (it guards its own build) and wait for its exit before you report. Its `running <exe> pid= path=` lines show what runs from where; it fails when the recorder (with `-Start`) does not run from `dist\` afterwards.
- It builds and replaces only the programs whose crate or a crate they link changed since `dist\.shipped` (`scripts/affected.ps1`), each in its own target folder: the recorder with `release` in `target`, the app with `ship` in `target\app`, the host and the add-on compiler with `ship` in `target\host` and `target\compiler` (the recorder keeps thin LTO, its game impact was measured with it), and packs the add-ons, of which it replaces only the packages that differ. `-All` ships everything. Its header holds the layout of `dist\`, the stop and start rules and the failure cases.
- `-Stop` ends the affected programs of `dist\` and any shipped program that runs from another folder (an installed release in `%LOCALAPPDATA%\Programs\Backspin` holds the recorder's single instance): the app and the recorder gracefully (`taskkill` without `/F`, at most 65 s and 15 s), the host at once. A changed host or add-on ends all of them, because the app and the recorder start a host that ended again. Never while a game runs and the recorder holds a replay buffer: ask first then.
- What it stopped starts again in the background through `scripts/start-background.ps1`, which never takes the maintainer's focus and starts through WMI, so the program outlives an agent session whose job forbids breakaway (it prints `stole_focus=False in_job=False`); never `Start-Process`, which activates the window and leaves the program in the caller's job.
- A pipeline change brings its end-to-end check before the land (rule `testing`, End to end). Then tell the maintainer what is new and where to find it.
