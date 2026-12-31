---
paths:
  - "**/Cargo.toml"
  - "Cargo.lock"
  - "clippy.toml"
  - "rustfmt.toml"
  - "rust-toolchain.toml"
  - ".config/nextest.toml"
  - "scripts/**"
  - "ci/**"
---

# Rust build contract

The project owns its workspace, lint, toolchain, check and pipeline files and the versions in them. Every
outcome below holds after a change to one of them.

## Workspace
- One Cargo workspace at the root. Its members are a glob over one packages folder, so a new package is a member
  at once and no package escapes the checks.
- Members inherit version, edition and `rust-version` from the workspace, set `publish = false` and
  `lints.workspace = true`. `rust-version` is the pinned toolchain's version.
- `Cargo.lock` is committed; a pipeline cargo call runs with `--locked`. Why: CI then builds what ran locally.
- Keep git-ignored `target/` output local to the checkout and reuse it at the same path. Two checkouts never share a
  `CARGO_TARGET_DIR`. Why: cargo can then run the code of the other one.
- Build folders need no upkeep by hand where the machine's resource guard looks after them. Run every cargo command
  through it (`.agents/guides/checks.md`), also the first one in a new worktree: it starts with the downloaded crates built.
  After a run the guard removes what cargo can never read again. Its README names the switches.
- Never sweep by age (`cargo sweep --time`). Why: cargo notes no use, so age takes living builds and keeps dead ones.
  Without such a guard, delete the whole `target/` of your own finished checkout.
- `[profile.dev]` sets `debug = "line-tables-only"`, `[profile.dev.package."*"]` `debug = false`. Why: full debug
  info is most of `target/`; backtraces keep file and line, and nobody steps through dependencies.
- The dev profile builds dependencies at `opt-level = 2` and eight own packages at `opt-level = 1`: `bsp-model`,
  `bsp-detect`, `bsp-audio`, `bsp-input`, `bsp-engine`, `bsp-media`, `ui-base` and `ui-theme`
  (`Cargo.toml` says why for each group). Every other own package stays at 0. Why: their sample, pixel and
  per-frame loops set the tests' run time; a package joins the list only with a measured test time.

## Toolchain and format
- `rust-toolchain.toml` pins one exact stable release with `clippy` and `rustfmt` and the minimal profile. It is the
  one place that names the Rust version. A bump is a change of its own that also fixes the new clippy findings.
  Why: each release adds and moves lints, so an unpinned toolchain breaks `-D warnings`.
- `rustfmt.toml` formats with the workspace edition's style and keeps short calls, struct literals and chains on
  one line up to the full width.

## Lint contract
- Lints live in `[workspace.lints]` of the root manifest and in one root `clippy.toml`. Never a package-local
  `clippy.toml`: clippy reads only the nearest one, so it replaces the root file.
- Every level is `warn`; the check passes `-D warnings`. Never `deny` in a manifest: a new release then breaks the build.
- Clippy's default groups plus `pedantic` as a group below single entries. Allowed, since nothing outside the
  workspace calls these packages: `must_use_candidate`, `missing_errors_doc`, `missing_panics_doc`.
- Single restriction lints, never a whole group: `allow_attributes`, `allow_attributes_without_reason`,
  `dbg_macro`, `print_stdout`, `print_stderr`, `todo`, `unimplemented`, `get_unwrap`, `panic`, `unwrap_used`,
  `unwrap_in_result`, `let_underscore_must_use`, `mem_forget`, `redundant_clone`, `multiple_inherent_impl`,
  `multiple_unsafe_ops_per_block`, `undocumented_unsafe_blocks`; from rustc `unsafe_code`.
- `clippy.toml`: at most 80 lines per function, nesting 6 (impl, body and each closure count, so four levels of
  control flow remain), 7 arguments; tests may unwrap, panic, print, `dbg!` and index; the API-shape lints also
  check `pub` items. `disallowed-methods` bans `std::thread::sleep`, `Command::output` and `Command::status`,
  each with a reason that names the way out.

## The check
- For crates, tools, assets or LICENSE use `sh scripts/rust-check.sh --files <list> --dependents`. Use `--all` for shared Cargo inputs, toolchain, format, lint, nextest or runner changes.
- Include [repo-lint](crates.md) for all paths, full scope for changes to the lint itself. Run `sh scripts/notices.sh --check` for inputs in `ci/notices-inputs.yml` and changes to either notices or Windows tooling.
- The step checks formatting, runs clippy on all targets with `-D warnings`, builds the tests and runs them.
  Each step reports its own failure. A failed build blocks execution of the tests.
- Clippy and the test build use `--workspace --keep-going`. A package subset can change Cargo features and
  rebuild dependencies even after a full build. One feature set lets Cargo reuse its fingerprints.
- For `--files <list> [--dependents]`, format each remaining Rust file with its package edition from Cargo metadata.
  Include deleted paths in the scope. Never pass the whole list on one command line.
- Test each package that owns or embeds a changed file and every direct or indirect dependent.
  Include build and dev dependencies. The script prints the scope. `--all` tests the workspace.
- `scripts/windows-tool.sh` pins cargo-nextest by version and checksum outside the slots. It runs one process per test,
  across binaries in parallel. Cargo runs the workspace doc tests alongside it.
- `.config/nextest.toml` sets the schedule. The check reports tests taking at least a second (rule `testing`).
  The resource guard's share (its processor count times its CPU limit) sets the defaults when available:
  the tests take all of it, the build nine tenths. Why: a build at the whole share crossed the limit, and the guard paused it.
- With `CI=true`, every Cargo command uses `--locked`. The script exits 0 on success, 1 on failure and 2 on bad usage.

## Pipeline
- The project's Windows checks and Linux pipeline have different jobs. See `docs/release.md`, Tests.
- Keep the per-crate rustdoc output directories in `ci/rustdoc-own-folder.sh` so crates build in parallel.
- Shard suites by measured crate durations only when the time saved exceeds runner startup and queue time.
