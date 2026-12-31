# Repo structure

Each folder has one job. Each fact has one home.

| File | Holds |
|---|---|
| `README.md` | What Backspin is, how to install and build it |
| `LICENSE` | The license: FSL-1.1-ALv2 (Functional Source License 1.1, Apache 2.0 future license) |
| `CONTRIBUTING.md` | How to contribute: building, checks, pull requests |
| `CLA.md` | The contributor license agreement |
| `SECURITY.md` | How to report a vulnerability |
| `CHANGELOG.md` | The changes per release; a release's notes (`docs/release.md`, Cut a release) |
| `AGENTS.md`, `CLAUDE.md` | The project contract for AI coding agents |
| `Cargo.toml`, `Cargo.lock` | The Rust workspace and its locked dependencies |
| `clippy.toml`, `rustfmt.toml`, `rust-toolchain.toml` | Lint, format and toolchain settings |
| `.gitlab-ci.yml` | The CI pipeline (`docs/release.md`) |
| `.gitleaks.toml` | The secret scan's allowlist (`docs/release.md`, Secret scan) |

| Folder | Holds |
|---|---|
| `.agents/` | AI agent sources: `rules/`, `skills/`, `hooks/` (guards and checks), `budgets.txt` with `budgets.debt.txt` (size and folder budgets) and `toolkit.lock.yaml` |
| `.claude/` | Claude Code pointer stubs to `.agents/` and `settings.json` (the shell-check hook) |
| `.codex/` | Codex hook registration (`hooks.json`, the shell-check hook) |
| `.config/` | `nextest.toml`: the settings of cargo-nextest, which runs the check's tests (rule `rust-build`, The check) |
| `.github/` | The pull request and issue templates and the pull request workflow (`CONTRIBUTING.md`) |
| `crates/` | The workspace crates: the `bsp-*` engine crates, the `ui-*` UI crates, the `bsp-recorder`, `bsp-app` and `bsp-host` binaries, one `game-<id>` crate per game integration with its facts and its code, brought by the add-on `addons/<id>` (rule `crates`, Workspace), and the add-ons' contract and SDK (`backspin-contract`, `backspin`) (`docs/architecture.md`, Add-ons) |
| `tools/` | `repo-lint`, the repository rules clippy cannot check (`tools/repo-lint/README.md`); `detect-eval`, which scores the HUD detectors on labelled clips; `render-icon`, the app icon from its SVG master; `ac-proof`, which runs the game watcher's own reads against a process to prove they stay within rule `anticheat`; `backspin`, the add-on author's command `cargo backspin` (new, dev, test, pack; `docs/addons/README.md`); `addon-release`, which brings one of our add-ons out alone (`docs/release.md`, An add-on alone); `demo-library` and `sample-clips`, which draw an invented library of clips to try the app on |
| `addons/` | The shipped add-ons, a Rust workspace of its own that knows `crates/backspin` (the SDK) and nothing else of the repository: one folder per add-on with its `addon.json` or, for one with code, its `src/`, a game's HUD profiles and pictures in `game/`, the `kit-*` libraries several of them share, and `examples/`, which the documentation and the tests use and no download holds (`docs/addons/README.md`) |
| `assets/` | `icon/`: the app icon (the SVG master, the rendered `.ico` and window PNG, the asInvoker manifest both programs embed); `ui-icons/`: the UI's own icon set, one SVG per icon and `build.py`, which draws them; `notices/`: the committed third-party notices |
| `docs/` | `product.md` (what Backspin does), `architecture.md` (how it is built), `games.md` (each supported game's integration and anti-cheat stance), `release.md` (builds, CI and releases), `localization.md` (the languages: how words are written, translated and added), `kit.md` (how the kit add-ons draw with is extended: a component, a kind, a painter), `addons/` (how to write an add-on: the start, a cookbook, the places, the views, a design of one's own, games), this map, and `media/` (the README's pictures of the app) |
| `scripts/` | Rust checks via `rust-check.sh` with `windows-tool.sh` (the pinned test runner and notices generator) and `repo-lint.sh`; `notices.sh`; the Windows tools in PowerShell: `ship.ps1` (builds and ships the changed programs) with `affected.ps1`, `start-background.ps1` and `hidden-start.ps1` (starts without focus), `capture-window.ps1`, `game-impact.ps1` (PresentMon A/B runs), `set-version.ps1` (the release version), `v2.ps1` (builds and starts the app with every add-on on an invented library, beside the installed one); `land-pr.sh` (imports a GitHub pull request for review, rule `git-flow`); `addon-keys.sh`, which the maintainer alone runs to make the keys our add-ons are signed with (`docs/release.md`, The keys) |
| `ci/` | The pipeline's scripts (`.gitlab-ci.yml`): the CI image, the release image, the Windows cross-build of the programs, the packages of the add-ons, the doc check, the license notices, the release notes, the publish and that of one add-on alone (`docs/release.md`) |
| `dist/` | The local ship, git-ignored: the programs (`Backspin.exe`, `Backspin Recorder.exe`, `Backspin Host.exe`, `Backspin Add-on Compiler.exe`) and every add-on as a package in `dist\addons2\<id>\` (rule `crates`, Ship) |
| `target/` | Cargo's build output, git-ignored; reuse and cleanup in rule `rust-build` |
| `tmp/` | Scratch, git-ignored. Nothing durable lives only here |
| `runtime/` | Runtime data, git-ignored |
| `.build/` | Build tool caches, git-ignored. Appears with the first build |

Every top-level folder and every project folder that a `project` row of `.agents/budgets.txt` names has one line here. The check step `repo` fails for a folder without its line.
