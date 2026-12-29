# Contributing to Backspin

Thank you for helping. This page explains how to set up, what to check before a pull request, how a pull request gets merged and what a reviewer looks for.

## Before you start

- Backspin is licensed under the [Functional Source License 1.1, Apache 2.0 Future License](LICENSE). Every contribution needs the contributor license agreement in [CLA.md](CLA.md): you keep your copyright and give Northbyte a license that lets it ship, relicense and sell your contribution. The pull request template holds the statement you leave in the pull request to agree.
- Issues and pull requests go to the public repository, <https://github.com/Crasius/backspin>.
- For anything larger than a fix, open an issue first and describe the change, so that nobody builds something that will not be merged.
- Security problems go through [SECURITY.md](SECURITY.md), never into a public issue or pull request.

## Anti-cheat safety comes first

Backspin sees a game only through Windows.Graphics.Capture, WASAPI, the files and local interfaces the game offers and, for an integration the player switches on, its publisher's services ([docs/games.md](docs/games.md) lists each game's). A change that injects code into a game, hooks it, reads its memory, draws over it or sends it input is never merged, however useful it is. [.agents/rules/anticheat.md](.agents/rules/anticheat.md) lists what the app may do to a game, and `tools/repo-lint` rejects the banned Windows APIs.

## How to read AGENTS.md

[AGENTS.md](AGENTS.md) and the rules in `.agents/rules/` are the project's rulebook, written for coding agents and the maintainer. As a human contributor, follow its Engineering, Git and Invariants sections and the rules for the files you change. Its Done section is the maintainer's (the ship to their installed copy), and what is about agents, models and the maintainer's chat does not apply to you.

## Set up

1. Install git, [rustup](https://rustup.rs), Git for Windows (for its `sh`) and Visual Studio 2022 Build Tools with the "Desktop development with C++" workload. `rust-toolchain.toml` pins the toolchain; rustup installs it on the first `cargo` command.
2. Install [jq](https://jqlang.org) and put it on your `PATH`; the check script reads `cargo metadata` with it.
3. Run the app: `cargo run -p bsp-app --bin backspin` for the library and editor, `cargo run -p bsp-recorder --bin backspin-recorder` for the recorder in the tray.

Recording needs an NVIDIA, AMD or Intel graphics card with a current driver. Tests that need a graphics card, an audio device or a running game are marked `#[ignore]` and do not run by default.

## Where the code lives

The workspace is a set of crates in layers; a crate uses only crates of a lower layer. The layer table with every crate is in [.agents/rules/crates.md](.agents/rules/crates.md), [docs/repo-structure.md](docs/repo-structure.md) maps the folders, and `tools/repo-lint` enforces the layers.

| Crates | What they hold |
|---|---|
| `bsp-capture`, `bsp-audio`, `bsp-gpu`, `bsp-encode`, `bsp-ring`, `bsp-engine` | The recording pipeline: capture, sound, colour conversion on the GPU, the vendor encoders, the replay buffer and the engine that runs them |
| `bsp-decode`, `bsp-media` | Hardware decoding and the MP4 files of clips |
| `bsp-recorder`, `bsp-ipc` | The recorder process in the tray and its link to the app |
| `bsp-events`, `bsp-detect`, `bsp-policy`, `bsp-integration`, `bsp-games`, `game-*` | Game events: official game interfaces, on-screen detection and the rules that turn events into clips |
| `bsp-app`, `ui-*` | The library, the Viewer, the editor and the settings, in egui |
| `bsp-store`, `bsp-model`, `bsp-input` | The clip library on disk, the shared data model and the recorded keyboard and mouse input |
| `bsp-storage`, `bsp-cloud` | The engine that keeps clips elsewhere, which the add-on host runs: buckets, network folders, signed addresses |
| `bsp-setup` | The Windows setup |
| `tools/` | `repo-lint`, the detector evaluation and other development tools |

[docs/architecture.md](docs/architecture.md) explains how the processes and crates work together, and [docs/games.md](docs/games.md) how each game integration finds its moments.

## Before you open a pull request

- Run `sh scripts/rust-check.sh --all` from Git Bash and fix every finding. It checks the format, runs clippy on every target with `-D warnings` and runs the tests under cargo-nextest, which it downloads in a pinned version on first use.
- Run `sh scripts/repo-lint.sh` for the repository rules clippy cannot check.
- Add tests as [.agents/rules/testing.md](.agents/rules/testing.md) says: a regression test for every bug you fix. UI changes are proven by kittest walkthroughs that assert state ([.agents/rules/ui.md](.agents/rules/ui.md)).
- A change to the recording path must not cost the game frames: [.agents/rules/pipeline.md](.agents/rules/pipeline.md) names the budgets and how they are measured.
- Write commit subjects in the imperative mood, in English, and put what you checked in the body.
- Keep one topic per pull request, and never commit recordings, tokens, keys or `.env` files.

## How a pull request gets merged

The project's source of truth is a GitLab repository; this GitHub repository is its mirror, and it takes pull requests.

1. Open the pull request on GitHub against `main` and fill in the template, including the CLA statement.
2. The pull request workflow (`.github/workflows/pull-request.yml`) checks it: format, repository rules, clippy and the tests of what you changed. A maintainer may have to approve the run for a first-time contributor.
3. A maintainer reads the whole change, then approves it and sets the label `merge-approved`. That lands it through GitLab, once the checks there pass, with a merge commit that keeps your commits as they are. A commit you push after the approval needs a new one. Nobody merges on GitHub, and nobody squashes or rebases your commits.
4. When GitLab's `main` reaches the mirror, GitHub shows your pull request as merged.

Push more commits to your branch to answer review comments. Until it is landed you may also rewrite your branch; once it is landed, your commits are part of `main`.

## What a reviewer expects

- The checks above pass, and the pull request says what you ran.
- The change does one thing and fits the structure: the right crate for its layer, no duplicated code, names that say what a thing is.
- No leftover `TODO`, no old and new code path side by side, no special case that hides a broken path.
- The doc comment (`//!`) of a module you change still explains why the code has its shape.
- User-facing text in the app is English.

The maintainer may ask for changes, push small fixes on top of your commits, or decline a change that does not fit the product. Pull request content is read before anything of it is built.
