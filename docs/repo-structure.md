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
| `crates/` | The workspace crates: `bsp-*` (engine and shared parts; `bsp-recorder`, `bsp-app` and `bsp-setup` are the programs), `ui-*` (the UI), `game-<id>` (one per game integration, with its HUD profiles) and `addon-<id>` (one per add-on program). Layers and dependencies: rule `crates` |
| `tools/` | `repo-lint`, the repository rules clippy cannot check (`tools/repo-lint/README.md`); `detect-eval`, which scores the HUD detectors on labelled clips; `render-icon`, the app icon from its SVG master; `ac-proof`, which runs the game watcher's own reads against a process to prove they stay within rule `anticheat` |
| `assets/` | `icon/`: the app icon and the programs' manifest; `ui-icons/`: the UI's icon set, drawn by its `build.py`; `notices/`: the committed third-party notices |
| `docs/` | `product.md` (what Backspin does), `architecture.md` (how it is built), `games.md` (each supported game's integration and anti-cheat stance), `release.md` (builds, CI and releases), `localization.md` (the languages: how words are written, translated and added), this map, and `media/` (the README's pictures of the app) |
| `scripts/` | What people run: `rust-check.sh` (the local check), `ship.ps1` (builds and ships to `dist/`), `start-background.ps1` and `capture-window.ps1` (look at the app without taking the focus), `game-impact.ps1` (PresentMon A/B runs), `set-version.ps1` and `notices.sh` (a release), `land-pr.sh` (a GitHub pull request) |
| `ci/` | The pipeline's scripts (`docs/release.md`) |
| `dist/` | The local ship, git-ignored: the base alone (`Backspin.exe`, `Backspin Recorder.exe`), each add-on as a package of its own in `dist\addons\<id>\` (rule `crates`, Ship) |
| `target/` | Cargo's build output, git-ignored; reuse and cleanup in rule `rust-build` |
| `tmp/` | Scratch, git-ignored. Nothing durable lives only here |
| `runtime/` | Runtime data, git-ignored |
| `.build/` | Build tool caches, git-ignored. Appears with the first build |

Every top-level folder and every project folder that a `project` row of `.agents/budgets.txt` names has one line here. The check step `repo` fails for a folder without its line.
