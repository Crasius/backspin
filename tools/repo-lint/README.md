# repo-lint

The repository rules that clippy cannot check. It reads the Rust files git knows outside `vendor/`, the member manifests and `cargo metadata`, and what the base and the add-on host link from `cargo tree`, because `cargo metadata` unifies features across the workspace and would charge the base with what only the host or a test turns on.

```sh
cargo run -q -p repo-lint                      # whole repository
cargo run -q -p repo-lint -- crates/ui-widgets   # only files and crates under a path
cargo run -q -p repo-lint -- --base main    # allowlist may not grow against this revision (default HEAD)
cargo run -q -p repo-lint -- --lengths         # shipped line counts over 400, longest first
cargo run -q -p repo-lint -- --shrink-allowlist  # lower allowlist entries to the current lengths
```

Exit 0 = clean, 1 = findings (one line each: `path[:line]: RLxxx name: message and fix`), 2 = the tool could not run. It runs through `scripts/repo-lint.sh` and in the pipeline's `lint` job. The Rust rules it enforces live in `.agents/rules/crates.md`; this file documents the checks.

**PATHs** (`src/scope.rs`): pass the files a change touched, deleted ones included, or a finding on their folder is missed. A finding on a file counts when a PATH covers the file; a folder's finding (RL008) when a PATH is a file directly in that folder; a deleted file's allowlist entry (RL002) when a PATH covers the deleted file.

## Terms

- **Test code**: a file is test-only when every path to it from a Cargo target goes through a test or bench target or a test-only module declaration. A cfg is test-only when it holds only in test builds: `#[cfg(test)]`, `#[cfg(all(test, ...))]`, and the `test-support` feature that exports test helpers to other crates' tests (`#[cfg(any(test, feature = "test-support"))]`, also nested in `all(...)`); the shipped build never turns that feature on (RL015). In a shipped file, items under a test-only cfg are test lines.
- **Shipped lines**: a file's lines minus its test lines. Test-only files count zero.
- **Waiver**: a comment that starts with `repo-lint: expect(RL007) <reason>` waives the named rules on its own line (trailing comment) or the next line with code. Only RL003, RL004, RL007, RL009, RL012, RL013 and RL016 (for `OpenProcess` and `NtQuerySystemInformation` only) can be waived this way; the other rules have their own registry (allowlist, `.module-budget`, the direction table, the base's lists). A waiver that matches no finding is RL014, so waivers can only shrink, like `#[expect]`.

## Rules

Ids are stable: a rule keeps its id, a retired id is never reused, and a retired rule's entry stays here naming its replacement.

### RL001 file-length
- Rule: a file over 700 shipped lines needs an entry in `file-lengths.allow`, and an allowlisted file may not grow past its entry, whatever its length. The rule text and the review part are RS-READ-04 in `.agents/rules/crates.md`.
- Why: a Rust file is the module boundary a reader scans. A long file hides its parts and usually holds more than one topic.
- Enforced by: repo-lint, counting shipped lines. `--lengths` lists the files over 400 lines for the review part.

### RL002 length-allowlist
- Rule: `file-lengths.allow` only shrinks. An entry above its file's length is lowered (`--shrink-allowlist`), an entry of a file within 700 lines or of a deleted file is removed, and an entry that is new or higher than at `--base` is refused.
- Why: the allowlist is debt that may only go down. A raised entry would silently undo RL001.
- Enforced by: repo-lint, comparing with `git show <base>:tools/repo-lint/file-lengths.allow`. The default base `HEAD` catches only a raise that is not committed yet; a branch runs with `--base <the branch it forked from>`, CI with the pull request's base or the commit before the push.

### RL003 role-suffix
- Rule: no `struct`, `enum`, `trait` or `type` whose name ends in `Manager`, `Service`, `Helper` or `Handler` (RS-DONT-08).
- Why: a role suffix names no responsibility, so the type grows without a boundary. Name the work: `ClipIndexLoader`, `FramePacer`.
- Enforced by: repo-lint on declarations. Clippy's `disallowed_names` covers only bindings.

### RL004 vague-module
- Rule: no module named `utils`, `util`, `helpers`, `helper`, `common` or `misc` (RS-DONT-08).
- Why: such a module collects unrelated items; each belongs with its topic.
- Enforced by: repo-lint on `mod` declarations and inline modules.

### RL005 crate-direction
- Rule: workspace crates depend only on the crates the direction table in `src/manifest.rs` allows (RS-DO-03; what each crate is for: `.agents/rules/crates.md`, Workspace). `bsp-testkit` is allowed only as a dev-dependency, so test fakes never link into a shipped binary. A crate without a row and a `crates/<name>/Cargo.toml` that is not a workspace member are findings too.
- Why: the direction keeps the recorder free of UI and the UI free of the recording pipeline, so nothing the UI does can stall a recording, and domain crates test without a GPU, a display or a game.
- Enforced by: repo-lint on `cargo metadata` (normal, optional, dev and build dependencies).

### RL006 ui-dependency
- Rule: only `bsp-app`, the `ui-*` crates, `bsp-setup` and the tools `render-icon` and `backspin-tool` depend on `egui`, `eframe`, `egui_extras`, `egui_kittest`, `epaint` or `resvg` (RS-DO-03). Two exceptions: `bsp-draw` reads the app's icons with `resvg`, and `bsp-addon-stage` may use them as dev-dependencies, because its tests click through the storages' pages as the app draws them. `ui-theme` and `ui-widgets` never depend on `eframe`: they draw without a window of their own.
- Why: UI crates in the recorder or a domain crate link rendering code into it and make its tests need a window.
- Enforced by: repo-lint on `cargo metadata`.

### RL007 unsafe-outside-platform
- Rule: the `unsafe` keyword appears only in files under a `platform/` folder (or a `platform.rs` file) (RS-DONT-03).
- Why: FFI stays in small, reviewed, OS-specific modules behind safe functions; UI and domain code never needs unsafe.
- Enforced by: repo-lint on code tokens (strings and comments excluded). Inside platform modules, clippy's `undocumented_unsafe_blocks` and `multiple_unsafe_ops_per_block` and the `unsafe_code` lint with `#![expect(unsafe_code, reason)]` apply.

### RL008 folder-budget
- Rule: a module folder under `src/` holds at most 12 shipped `.rs` files (`mod.rs`, `lib.rs`, `main.rs` and test-only files not counted). Above that, split it into sub-modules or add a `.module-budget` file whose first line says why the files belong together. A budget file in a folder within the limit is stale (RS-READ-09).
- Why: a flat folder of many files hides its sub-topics the way a long file hides its parts.
- Enforced by: repo-lint.

### RL009 deny-warnings
- Rule: no `#![deny(warnings)]` or `forbid(warnings)` in source (RS-DONT-07).
- Why: it turns every new compiler or clippy release into a build break for anyone building the code. `-D warnings` belongs on the command line (CI, ship).
- Enforced by: repo-lint on attributes.

### RL010 member-profile
- Rule: `[profile.*]` tables live only in the root `Cargo.toml` (RS-PERF-05).
- Why: Cargo ignores profiles in member manifests, so a setting there silently does nothing.
- Enforced by: repo-lint on member manifests.

### RL011 workspace-dependency
- Rule: every dependency of a member is declared once in `[workspace.dependencies]` and used with `workspace = true`; a member may add features (rule `rust`, Dependencies).
- Why: one place for versions and feature choices keeps the lock file free of duplicate versions and makes every dependency visible in one table.
- Enforced by: repo-lint on member manifests.

### RL012 todo-comment
- Rule: no comment that opens with `TODO` or `FIXME`, or carries `TODO:`/`TODO(` (AGENTS.md, Done).
- Why: an open note in a commit is unfinished work that nobody tracks.
- Enforced by: repo-lint on comments. Clippy's `todo` and `unimplemented` cover the macros.

### RL013 block-on
- Rule: no `block_on` in shipped code under `crates/bsp-app/src/`, `crates/ui-*/src/` and the recording hot path `crates/{bsp-capture,bsp-encode,bsp-sdk,bsp-audio,bsp-engine}/src/` (`HOT_PATH_CRATES`) (RS-DONT-06). Test drivers may use it.
- Why: the update path never blocks, and any other app thread that blocks on async work stalls the one the UI waits on; on the hot path a blocked thread drops frames or audio samples. Clippy's `disallowed-methods` cannot list `Runtime::block_on`, because `#[tokio::test]` and `#[tokio::main]` expand to it with the caller's span.
- Enforced by: repo-lint on code tokens outside test code.

### RL014 expectation
- Rule: a waiver comment names a waivable rule, gives a reason of at least ten characters, and matches a finding.
- Why: waivers are the suppression registry; a stale or unexplained one hides nothing and misleads.
- Enforced by: repo-lint.

### RL015 test-support-feature
- Rule: a member manifest turns on a dependency's `test-support` feature only under `[dev-dependencies]` (any target), or forwards it from its own `[features]` list (`test-support = ["bsp-model/test-support"]`). Never in a normal or build dependency (rule `testing`), except of a crate that is the tests' own and that other crates name only under `[dev-dependencies]` (`TESTS_OWN` in `src/manifest.rs`).
- Why: the feature exports fakes and probes to the tests of the crates above. In a normal dependency it would link them into `Backspin.exe` or `Backspin Recorder.exe`.
- Enforced by: repo-lint on member manifests.

### RL016 anti-cheat-api
- Rule: code under `crates/`, shipped and test alike, never names a Win32 API that touches another process, injects or hooks, synthesises input or sends a report to an input device (`src/boundary/anticheat.rs`, `DENIED`; AC-01 to AC-03, `.agents/rules/anticheat.md`). A file that names a call of Windows' HID library may not name what opens or uses a handle for writing either (`HID_WRITES`).
  Only `OpenProcess` and `NtQuerySystemInformation` can be waived, with a reason that names the access right or the information class that reads a game's image path and nothing more (`PROCESS_QUERY_LIMITED_INFORMATION`; `SystemProcessIdInformation`). Any other waiver is an RL014 finding.
- Why: these calls are what anti-cheats look for in external cheats and injectors. A write to a keyboard goes through the channel its configurator uses for actuation points, remaps and macros.
- Enforced by: repo-lint on code tokens (identifiers; strings and comments excluded).

### RL017 network-boundary (retired)
- Retired when the ban on internet access was lifted. Its part on what the base links, without the network client, is RL019.

### RL018 library-loading
- Rule (`src/boundary/base.rs`): the base loads a driver's library from System32 by a literal name, or Intel's VPL runtime from its Driver Store folder, and nothing by a name or folder it chose otherwise. The lists there are the registry, each entry with its reason; a change to them is a reviewed change of its own, and nothing is waivable.
  - **Crates.** A library-loading crate (`LOADER_CRATES`) is in the closure of the base only through a crate of `LOADER_USERS`.
  - **Calls.** The loader calls (`LOADER_CALLS`) appear only in the files of `SYSTEM_LOADERS`, and every load names `LOAD_LIBRARY_SEARCH_SYSTEM32`: never a library from beside the executable, the add-ons folder or the `PATH`.
  - **Driver Store.** A file of `DRIVER_STORE_LOADERS` makes exactly one load, from the adapter's Driver Store folder, whose path a type of its own vets (`DriverStorePath`). It names none of the ways to a folder that the executable's place, the working directory or the environment chooses (`DRIVER_STORE_BANNED`). A listed file without its load is a finding too.
- Why: add-ons run in the add-on host, which the base talks to over a pipe; a library loaded into the app or the recorder would put add-on code into the base's processes, and a DLL from beside the executable is the classic way to plant one.
- Enforced by: repo-lint on the base's `cargo tree` and on code tokens of the base's members, shipped and test.

### RL019 base-links
- Rule (`src/boundary/base.rs`): nothing in the closure of `bsp-app` and `bsp-recorder`, external crates included, is one of the add-on host's crates (`HOST_CRATES`), a web view (`WEB_VIEWS`) or a script or bytecode engine (`ENGINES`). The finding names the chain from the base binary to the package. A network client is no finding. Not waivable: the lists are the registry, and a change to them is a reviewed change of its own.
- Why: the base runs only the code it shipped; add-on code runs in the host, a program the base starts and never links. A crash or a stall there is a closed pipe, never a stopped recording.
- Enforced by: repo-lint on the base's `cargo tree`.

### RL020 software-decoder
- Rule (`src/boundary/decoders.rs`): no package in the closure of the base or of the add-on host is a video decoder crate (`DECODER_CRATES`, `DECODER_FAMILIES`), and code under `crates/`, shipped and test alike, never names `MFT_CATEGORY_VIDEO_DECODER`, the category by which Media Foundation lists its decoder transforms. Not waivable: the lists are the registry, and a change to them is a reviewed change of its own.
- Why: every video frame is decoded by the graphics card through Windows' D3D11 video interface (`bsp-decode`), never on the CPU. Media Foundation's decoder transforms fall back to the CPU by themselves. AAC and JPEG are no video and stay; `tools/detect-eval` runs `ffmpeg` as a program of its own and ships nowhere.
- Enforced by: repo-lint on the base's and the host's `cargo tree`, and on code tokens under `crates/`.

### RL021 test-clock
- Rule (`src/test_clock.rs`): test code under `crates/` and `tools/` never names a bounded wait, a pause or a clock (`CLOCK_NAMES`). The one exception is a measurement file: a test-only file whose stem starts with `measure` or ends in `_measure` or `measure_tests`, in which every test carries `#[ignore = "measure: <what it measures>"]`. `bsp-testkit`'s own `src/` is no test code by cfg, so its pattern window and load generators, which stand for a game, keep their pacing. In `crates/backspin/` a `sleep` that is not a thread's is the add-ons' own, which goes on when a test says that time passes. Not waivable.
- Why: a wall-clock bound runs on while the machine is busy, so a test that has one fails at random under load (rule `testing`, Waiting).
- Enforced by: repo-lint on code tokens. A timeout handed to a Win32 wait as a number has no name to match and is left to review.

## Adding a rule

Add a `Rule` variant with the next free id in `src/finding.rs`, a check with focused tests for its parsing or decision logic, and an entry here (Rule, Why, Enforced by). Land it together with the fixes or registry entries for its existing findings, so the repository stays clean.
