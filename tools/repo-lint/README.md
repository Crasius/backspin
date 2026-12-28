# repo-lint

The repository rules that clippy cannot check. It reads the Rust files git knows (tracked, plus untracked files that are not ignored) outside `vendor/` folders, whose third-party code keeps its upstream style (rule `rust`, Dependencies), the workspace from `cargo metadata --no-deps`, the member manifests, and what the two base binaries link from `cargo tree -p bsp-app -p bsp-recorder -e normal,build --target x86_64-pc-windows-msvc` (`src/boundary/links.rs`; `cargo metadata`'s resolve unifies features across the whole workspace and would charge the base with what only an add-on or a test turns on), and what the add-ons' programs link from the same `cargo tree` over every `addon-*` member. Std plus `serde_json`, a few seconds on the whole repository.

```sh
cargo run -q -p repo-lint                      # whole repository
cargo run -q -p repo-lint -- crates/ui-widgets   # only files and crates under a path
cargo run -q -p repo-lint -- --base main    # allowlist may not grow against this revision (default HEAD)
cargo run -q -p repo-lint -- --lengths         # shipped line counts over 400, longest first
cargo run -q -p repo-lint -- --shrink-allowlist  # lower allowlist entries to the current lengths
```

Exit 0 = clean, 1 = findings (one line each: `path[:line]: RLxxx name: message and fix`), 2 = the tool could not run. It runs through `scripts/repo-lint.sh` and in the pipeline's `lint` job. The Rust rules it enforces live in `.agents/rules/crates.md`; this file documents the checks.

**PATHs** (`src/scope.rs`): pass the files a change touched, deleted ones included. A finding on a file counts when a PATH covers the file; a folder's finding (RL008) when a PATH is a file directly in that folder; a deleted file's allowlist entry (RL002) when a PATH covers the deleted file.

- **A folder's finding fell outside the PATHs.** Mechanism: the scoped check passed only the existing changed files and kept only findings whose own path one of them covered; RL008's path is the folder, which is never a changed path, so a change that added a 13th module file passed the scoped check, and only `repo-check.sh` on main found it. Prevention: the scope rule above, with `src/scope.rs`'s tests for an added and a removed file. Fix: rerun the check; for an old finding, split the folder (RS-READ-09).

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
- Rule: workspace crates depend only on the crates the direction table in `src/manifest.rs` allows, the layer table of `.agents/rules/crates.md` (Workspace): `bsp-model` on none; `bsp-testkit`, `bsp-ring`, `bsp-store`, `bsp-ipc` (layer 1) and `bsp-gpu`, `bsp-audio`, `bsp-media`, `bsp-events` (layer 2) on `bsp-model`; `bsp-capture`, `bsp-encode`, `bsp-detect` on `bsp-model` and `bsp-gpu`; `bsp-engine` on every `bsp-*` crate of layers 0 to 3 except `bsp-testkit` and `bsp-ipc`; `bsp-recorder` on `bsp-model`, `bsp-addon`, `bsp-store`, `bsp-ipc`, `bsp-engine` and its own layers; `bsp-addon` (the add-on contract) on none; `bsp-cloud` on `bsp-model`, `bsp-store`, `bsp-media`; `bsp-addon-kit` on `bsp-addon`, `bsp-model`, `bsp-store`, `bsp-ipc`, `ui-theme`, `ui-widgets`; every add-on's program (one row, `addon-*`) on those, the kit, `bsp-cloud` and `bsp-media`; `addon-matches`, which reads games, also on `bsp-audio`, `bsp-events`, `bsp-integration`, `game-cs2` and `game-league`; no row names an add-on, and only the add-ons' row names the kit, so nothing depends on an add-on and the base never on the kit; the `ui-*` crates and `bsp-app` as in the table; `repo-lint` on none. `bsp-testkit` is allowed only as a dev-dependency (its column in the table), so test fakes never link into a shipped binary. A new crate needs a row (RS-DO-03); the planned crates have theirs already, so each is checked from its first commit. A `crates/<name>/Cargo.toml` that is not a workspace member is a finding too: the root `members` holds only `tools/repo-lint` until the first crate lands (cargo refuses a member glob that matches nothing), and that crate's change adds `"crates/*"`.
- Why: the direction keeps the recorder free of UI and the UI free of the recording pipeline, so nothing the UI does can stall a recording, and domain crates test without a GPU, a display or a game.
- Enforced by: repo-lint on `cargo metadata` (normal, optional, dev and build dependencies; a dependency counts as dev-only when every declaration of it is a dev-dependency).

### RL006 ui-dependency
- Rule: only `bsp-app`, the `ui-*` crates, the add-on kit `bsp-addon-kit`, the add-ons' programs (`addon-*`) and the icon tool `render-icon` depend on `egui`, `eframe`, `egui_extras`, `egui_kittest` or `resvg` (RS-DO-03). Of them, `ui-theme`, `ui-widgets`, the kit and every add-on never depend on `eframe` in any kind (`src/manifest.rs`, `is_windowless`): an add-on's view draws into the app's frame and has no window of its own.
- Why: UI crates in the recorder or a domain crate link rendering code into it and make its tests need a window; a window crate in an add-on would let it open windows of its own beside the app.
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
- Rule: a member manifest turns on a dependency's `test-support` feature only under `[dev-dependencies]` (any target), or forwards it from its own `[features]` list (`test-support = ["bsp-model/test-support"]`). Never in a normal or build dependency (rule `testing`).
- Why: the feature exports fakes and probes to the tests of the crates above. In a normal dependency it would link them into `Backspin.exe` or `Backspin Recorder.exe`.
- Enforced by: repo-lint on member manifests.

### RL016 anti-cheat-api
- Rule: code under `crates/`, shipped and test alike, never names a Win32 API that touches another process, injects or hooks, or synthesises input: `SetWindowsHookEx(A|W)`, `SetWinEventHook`, `CreateRemoteThread(Ex)`, `NtCreateThreadEx`, `QueueUserAPC`, `WriteProcessMemory`, `ReadProcessMemory`, `NtReadVirtualMemory`, `NtWriteVirtualMemory`, `ZwReadVirtualMemory`, `VirtualAllocEx`, `VirtualProtectEx`, `VirtualQueryEx`, `DebugActiveProcess`, `DebugSetProcessKillOnExit`, `OpenThread`, `SuspendThread`, `NtSuspendProcess`, `SendInput`, `keybd_event`, `mouse_event`, `BlockInput`, `DuplicateHandle`, `NtOpenProcess`, `OpenProcess`, `NtQuerySystemInformation`, `ZwQuerySystemInformation`, `MiniDumpWriteDump`, and the two calls that send a report to an input device, `HidD_SetOutputReport` and `HidD_SetFeature` (`src/boundary/anticheat.rs`, `DENIED`). A file that names any call of Windows' HID library (`HidD_*`, `HidP_*`) may not name what opens or uses a handle for writing either: `GENERIC_WRITE`, `GENERIC_ALL`, `FILE_GENERIC_WRITE`, `FILE_WRITE_DATA`, `WriteFile`, `WriteFileEx`, `DeviceIoControl` (`HID_WRITES`); such a file opens its device with `GENERIC_READ` alone. Only `OpenProcess` and `NtQuerySystemInformation` can be waived, with `repo-lint: expect(RL016) <reason>` whose reason names the access right or the information class that reads a game's image path and nothing more (`PROCESS_QUERY_LIMITED_INFORMATION`; `SystemProcessIdInformation`, the process table's name of one pid) (`WAIVABLE`); a waiver on any other API, or one whose reason names neither, is itself an RL014 finding (AC-01 to AC-03, `.agents/rules/anticheat.md`).
- Why: the recorder must be safe under every anti-cheat (EAC, BattlEye, Vanguard, VAC, FACEIT, Denuvo Anti-Cheat): it sees games only through Windows.Graphics.Capture, WASAPI and official game APIs, never through their process. These calls are what anti-cheats look for in external cheats and injectors. A write to a keyboard goes through the channel its configurator uses for actuation points, remaps and macros, so the press depth is read from a handle that cannot write.
- Enforced by: repo-lint on code tokens (identifiers; strings and comments excluded), in shipped and test code of every crate under `crates/`.

### RL017 network-boundary (retired)
- Retired when the ban on internet access was lifted: any crate may link a network client, the recorder and the app included, and game integrations may call their publisher's services. Its part on what the base links, without the network client, is RL019. The id is not reused.

### RL018 library-loading
- Rule (`src/boundary/base.rs`): the base loads a driver's library from System32 by a literal name, or Intel's VPL runtime from its Driver Store folder, and nothing by a name or folder it chose otherwise.
  - **Crates.** A library-loading crate (`LOADER_CRATES`: `libloading`, `dlopen`, `dlopen2`, `sharedlib`, `dlib`) is in the closure of `bsp-app` and `bsp-recorder` only through a crate of `LOADER_USERS`, each with its reason: today `glutin`, eframe's OpenGL context, which loads the system's `opengl32.dll` and the driver's WGL entry points. A base member that depends on a loader crate directly is a finding.
  - **Calls.** In the code of the base's workspace members, shipped and test, the loader calls (`LOADER_CALLS`: `LoadLibraryA`, `LoadLibraryW`, `LoadLibraryExA`, `LoadLibraryExW`, `LoadPackagedLibrary`, `LdrLoadDll`, `GetProcAddress`, a `libloading` path) appear only in the files of `SYSTEM_LOADERS`, each with its reason: `crates/bsp-encode/src/platform/nvenc/library.rs` (NVENC, `nvEncodeAPI64.dll`), `crates/bsp-sdk/src/platform/amf/library.rs` (AMF, `amfrt64.dll`) and `crates/bsp-decode/src/platform/nvdec/library.rs` (NVDEC, `nvcuda.dll`, `nvcuvid.dll`). There only `LoadLibraryEx*` and `GetProcAddress` are allowed, and every `LoadLibraryEx*` call names `LOAD_LIBRARY_SEARCH_SYSTEM32` in its arguments: a driver's library from System32, never one from beside the executable, the add-ons folder or the `PATH`.
  - **Driver Store.** The files of `DRIVER_STORE_LOADERS` load a vendor runtime from the adapter's Driver Store folder, each with its reason: today `crates/bsp-sdk/src/platform/vpl/library.rs` (oneVPL, `libmfx64-gen.dll`, which Intel's driver names in the adapter's `DriverStorePathForVPL` value, not in System32). Such a file makes exactly one `LoadLibraryExW` call, whose arguments name `DriverStorePath` (the type whose constructor vets the path to lie under `%SystemRoot%\System32\DriverStore\FileRepository\`), `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` and `LOAD_LIBRARY_SEARCH_SYSTEM32`; it calls no other loader than `GetProcAddress`, and names none of `DRIVER_STORE_BANNED` (`current_exe`, `current_dir`, `GetModuleFileNameW`, `GetCurrentDirectoryW`, `SearchPathW`, `SetDllDirectoryW`, `AddDllDirectory`, `var`, `var_os`), the ways to a folder the executable's place, the working directory or the environment chooses. A listed file without its load is a finding too.
  - Not waivable: the lists are the registry, and a change to them is a reviewed change of its own.
- Why: an add-on is a program of its own that the base talks to over a pipe; a library loaded into the app or the recorder would put add-on code into the base's processes, and a DLL from beside the executable is the classic way to plant one.
- Enforced by: repo-lint on the base's `cargo tree` and on code tokens (identifiers; strings and comments excluded) of the base's members.

### RL019 base-links
- Rule (`src/boundary/base.rs`): nothing in the closure of `bsp-app` and `bsp-recorder` (`BASE_ROOTS`; normal and build edges of `cargo tree` for the shipped target, external crates included) is the add-on kit `bsp-addon-kit`, an `addon-*` crate, a web view (`WEB_VIEWS`: `wry`, `webview2-com`, `webview2`, `web-view`, `cef`, `tauri`, ...) or a script or bytecode engine (`ENGINES`: QuickJS, Boa, Deno, V8, Lua, Rhai, PyO3, Wasmtime, Wasmer, wasmi). The finding names the chain from the base binary to the package, so a package that arrives only as a transitive dependency is caught too. A network client is no finding. Not waivable: the lists are the registry, and a change to them is a reviewed change of its own.
- Why: the base runs only the code it shipped; add-on code, and a web view or engine that would run code the base did not ship, live in an add-on's own program, which the base starts and never links. A crash or a stall there is a closed pipe, never a stopped recording. This was RL017's base part; it no longer names network clients.
- Enforced by: repo-lint on the base's `cargo tree`.

### RL020 software-decoder
- Rule (`src/boundary/decoders.rs`): no package in the closure of the base (`BASE_ROOTS`, its graph as RL019 reads it) or of an add-on's program (every `addon-*` member; one `cargo tree` over all of them, whose unified features can only add packages) is a video decoder crate (`DECODER_CRATES`: `rav1d`, `dav1d`, `openh264`, `libde265`, the FFmpeg bindings `ffmpeg-next`, `ffmpeg-the-third`, `rsmpeg`, `rusty_ffmpeg`, `ac-ffmpeg`) or one of their families (`DECODER_FAMILIES`: `rav1d-*`, `dav1d-*`, `openh264-*`, `libde265-*`, `ffmpeg-sys*`, `ffmpeg-next-*`). The finding names the chain from the program to the package. And code under `crates/`, shipped and test alike, never names `MFT_CATEGORY_VIDEO_DECODER` (`MF_DECODERS`), the category by which Media Foundation lists its decoder transforms. Not waivable: the lists are the registry, and a change to them is a reviewed change of its own.
- Why: every video frame is decoded by the graphics card through its vendor's SDK (`bsp-decode`), never on the CPU, not as a fallback and not in tests; a clip the card cannot decode is refused with the reason. Media Foundation's decoder transforms fall back to the CPU by themselves, so the category that finds them is banned too. AAC (symphonia) and JPEG (WIC) are no video and stay; `tools/detect-eval` runs `ffmpeg` as a program of its own and ships nowhere.
- Enforced by: repo-lint on the base's and the add-ons' `cargo tree`, and on code tokens (identifiers; strings and comments excluded) under `crates/`.

### RL021 test-clock
- Rule (`src/test_clock.rs`): test code under `crates/` and `tools/` never names a bounded wait, a pause or a clock (`CLOCK_NAMES`): `sleep`, `recv_timeout`, `recv_deadline`, `wait_timeout`, `wait_timeout_while`, `wait_timeout_ms`, `park_timeout`, `set_read_timeout`, `set_write_timeout`, `yield_now`, `spin_loop`, `elapsed()` as a call, `Instant`, `SystemTime`, `QpcClock`, `Stopwatch`, `Watchdog`. The one exception is a measurement file: a test-only file whose stem starts with `measure` or ends in `_measure` or `measure_tests`. It may read the clock, and every test in it carries `#[ignore = "measure: <what it measures>"]`. `bsp-testkit`'s own `src/` is no test code by cfg, so its pattern window and load generators, which stand for a game, keep their pacing. Not waivable.
- Why: a wall-clock bound runs on while the machine is busy, so a test that has one fails at random under load. A test blocks on the event instead, and nextest ends a hung one (`.config/nextest.toml`).
- Enforced by: repo-lint on code tokens (identifiers; strings and comments excluded). A timeout handed to a Win32 wait as a number has no name to match and is left to review.

## Adding a rule

Add a `Rule` variant with the next free id in `src/finding.rs`, a check with focused tests for its parsing or decision logic, and an entry here (Rule, Why, Enforced by). Land it together with the fixes or registry entries for its existing findings, so the repository stays clean.
