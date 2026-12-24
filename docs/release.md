# Release builds and CI

The project's GitLab pipeline (`.gitlab-ci.yml`, `ci/checks.yml`, `ci/image.yml`, scripts in `ci/`) checks every merge request, checks a push to `main` only when no merge request pipeline passed its tree, and builds the release programs for a tag. A pipeline runs only what verifies something not yet verified. A release tag also publishes that build to Creative Downloads, in one release with four downloads: the setup and the portable folder, each without and with the paid Backspin Cloud.

## Cut a release

1. In a worktree, run `pwsh -NoProfile -File scripts/set-version.ps1 -Version X.Y.Z`. It sets `version` in `[workspace.package]` of the root `Cargo.toml` and in every `crates/addon-*/addon.json`, and runs `cargo update --workspace --offline` so that `Cargo.lock` follows (it changes only the workspace crates' versions and compiles nothing). In the same change, add the section `## vX.Y.Z` to the top of `CHANGELOG.md`: what changed for players, in plain words. Merge through a green merge request.
2. When the merge commit's `main` pipeline is green, tag it and push the tag: `git tag vX.Y.Z <commit>`, `git push origin vX.Y.Z`. Green means its child pipeline passed: either its checks passed, or job `merge-request-checked` found the merge commit's tree equal to the head of the merge request whose pipeline passed (Checks, main).
3. The tag's pipeline runs every check and the release build on the tagged tree, then job `creative-downloads` publishes. No `main` pipeline builds the release programs: the tag's pipeline is the one that publishes, so it builds its own. Its artifacts `publish.json` and `release-notes.md` show what went out.

The tag must equal the version in `Cargo.toml`: the build job stops otherwise (`ci/build-release.sh`). The programs carry that version in their file properties: `winresource` takes it from Cargo (`crates/*/build.rs`). An add-on is built from the same commit and carries the same version: its program reports it in `Hello` and its `addon.json` names it. The build job stops when a manifest names another version than `Cargo.toml`. Only a protected tag publishes; `v*` tags are protected, so only Maintainers can create one. The release notes are the tag's section of `CHANGELOG.md` (`ci/release-notes.sh`); a tag without its section stops the publish.

## Platforms

Backspin runs on Windows x64 only (Windows.Graphics.Capture, D3D11, WASAPI, the encoders' native SDKs). The CI runner is Linux amd64, so every Windows step is a cross-build: `cargo xwin` in the `cargo-xwin` image, pinned by digest in `ci/image.yml`, with the MSVC CRT and the Windows SDK that `xwin` downloads into `.xwin-cache`.

| Download | Target | Runs on |
|---|---|---|
| `BackspinSetup` (`windows:x64`) | `x86_64-pc-windows-msvc` | Windows 10 or newer, x64 |
| `BackspinPortable` (`windows:x64`) | `x86_64-pc-windows-msvc` | the same |
| `BackspinSetupWithCloud`, `BackspinPortableWithCloud` (`windows:x64`) | `x86_64-pc-windows-msvc` | the same |

There is no Windows arm64 build. The recorder encodes only through NVENC, AMF and oneVPL and decodes only through NVDEC, AMF and oneVPL, whose x64 runtimes (`nvEncodeAPI64.dll`, `nvcuvid.dll`, `amfrt64.dll`, Intel's VPL runtime) an Arm machine does not have.

- MSVC, not GNU: the target of the MSVC CRT and the Windows SDK that `xwin` downloads (above).
- `+crt-static`: a fresh Windows need not have the Visual C++ redistributable.
- `/IGNORE:4099`: the CRT libraries name debug files that only Microsoft has, and the release profile strips debug info anyway. `lld-link` warns about each one otherwise.
- The icon, the asInvoker manifest and the version info come from each program's `build.rs` through `winresource`, which calls `llvm-rc` on a Linux host. Its build dependency has no Windows-only cfg, because a build dependency's cfg reads the host.
- `ring` is compiled by `clang-cl` from the image.
- The encoder and decoder SDKs are loaded at run time from System32 or the driver store (RL018), so nothing of them links at build time. Their headers in `crates/*/vendor/` are only the source of the hand-written bindings.

## Packages

The base and each add-on are packages of their own, as `scripts/ship.ps1` lays them out in `dist\`. `ci/build-release.sh` builds the base in one `cargo xwin build -p bsp-app -p bsp-recorder` and each add-on in a build of its own, so that an add-on's features never unify into the base, and places them as two folders, one of them without `addons/backspin-cloud/`. Then it builds `bsp-setup`. The publish appends each folder to a copy of it as its payload (`ci/pack-setup.sh`), because an artifact with the packed setups is too large for GitLab (413, 2026-12-24, v0.7.0). The downloads come out in `dist/windows-x64/`:

```text
dist/windows-x64/
  SetupProgram/        backspin-setup.exe, the setup without a payload; not a download
  BackspinSetup/       Backspin Setup.exe (the payload appended), THIRD-PARTY-NOTICES.txt
  BackspinPortable/    Backspin.exe, Backspin Recorder.exe, THIRD-PARTY-NOTICES.txt
                         addons/<id>/  addon.json, Backspin <Name>.exe, THIRD-PARTY-NOTICES.txt
  BackspinSetupWithCloud/, BackspinPortableWithCloud/
                       the same two with the add-on backspin-cloud
  BackspinStore/       the same as BackspinPortable, with the store build of Backspin.exe
```

- **The setup** installs per user into `%LOCALAPPDATA%\Programs\Backspin` with the add-ons you switch on. Run again (the download, or Modify in Apps & Features), it adds and removes add-ons, updates the base to its version, or uninstalls. Headless: `"Backspin Setup.exe" [--install-dir <dir>] [--addons <id,...>] --quiet` and `--uninstall --quiet` (`bsp_setup::cli`). The copy in the install folder hands over to a copy in the temp folder and exits at once, so a headless uninstall through it returns before the folder is gone (`bsp_setup::handover`).
- **Without and with Backspin Cloud.** The two downloads with the plain names hold nothing of the add-on `backspin-cloud`: no program, no page and no entry in the setup. The other files are the same. A setup without it leaves an installed Backspin Cloud at its old version (`bsp_setup::plan`), so its users update with the setup that carries it.
- **The portable folder** is the base with its add-ons, unpacked and run where it lies. It writes no registry entry and no shortcut.
- **The payload** is the portable folder as a ustar archive under `gzip -9`, behind a trailer `BSPSETUP` and its length in 16 hex digits (`bsp_setup::payload`). `ci/pack-setup.sh` writes it with `tar` and `gzip` alone, so it runs on the Linux runner and in Git Bash on a local `dist\`: `sh ci/pack-setup.sh <backspin-setup.exe> <folder> <output exe>`. Deflate was chosen over zstd: zstd packs about a fifth smaller but takes about four times as long, flate2 is already in the dependency tree, and `gzip` is in every image.

**The store folder** `BackspinStore/` is the portable folder with `Backspin.exe` built a second time with `BSP_CHANNEL=store`. That build shows no tip link; the rest is byte for byte the portable folder's. It carries no setup. It is not published to Creative Downloads.

`ci/publish-creative-downloads.sh` publishes the setups and the portable folders as Windows x64 downloads of the same release; the download page hands out each as a `.zip`, so a setup comes as a zip that holds the one program. A new `crates/addon-<id>` with its `addon.json` joins every download with no change here. The publish stops when one of its files is missing from a portable folder, a setup has no payload or `BackspinPortable` holds Backspin Cloud.

## Checks

The merge request pipeline is the full check before a merge into `main` (`only_allow_merge_if_pipeline_succeeds`). The local check (`scripts/rust-check.sh`) checks the crates a change touches and their dependents; the pipeline also runs the plain clippy pass and the doc build of the whole workspace. Its jobs, in `ci/checks.yml`, run in parallel, each in a pod of its own, in the CI image (below):

- `lint`: `cargo fmt --all --check`, `sh .agents/hooks/repo-check.sh` (repo-lint included), `ci/repo-lint-base.sh`, which runs repo-lint against the merge request's base or the commit before the push (`ci/base.sh`), so that a raised length allowlist fails (RL002), and repo-lint's own tests on the host.
- `notices`: `sh scripts/notices.sh --check` (Third-party notices). In a merge request only when one of its inputs changed: `ci/notices-inputs.yml`, the one list, included by `.gitlab-ci.yml`. cargo-about processes the three manifests in parallel.
- `clippy-tests`, `clippy`, `doc` (`ci/rust-check.sh`): the two clippy passes and the doc build against the Windows target, for the whole workspace. `--all-targets` lints the libraries with `test-support` on and type-checks every test; the plain pass lints the shipped variant (rule `rust`, Check). `cargo xwin` has no doc command, so `ci/doc.sh` takes over the environment of `cargo xwin env` for a plain `cargo doc`.
- `secret-scan` (Secret scan).

A merge request that changes no file a cargo pass can read (the list `.rust-inputs` in `ci/checks.yml`; a docs-only change) runs only `lint` and `secret-scan`. A new push to a merge request cancels its running pipeline, started jobs included (`workflow:auto_cancel:on_new_commit: interruptible`; every job is interruptible but the publish). `build-windows-x64` runs on the tags and in a pipeline started by hand on `main`, after the checks.

**main.** `main` merges with merge commits. When the branch includes `origin/main` at the last pipeline, the merge commit's tree is its second parent's, the request's head, whose pipeline GitLab required to pass. Checking that tree again verifies nothing. A rule cannot compare trees, so a push to `main` runs no check job of its own: job `main-scope` (`ci/main-scope.sh`, a pod in the base image with a clone of depth 2) compares the trees and writes the configuration of a child pipeline, which `main-checks` starts after the image job (`strategy: depend`, so the child's result is the pipeline's):

| Push to `main` | Child pipeline |
|---|---|
| merge commit with its second parent's tree, and that parent is the head of a merge request (`refs/merge-requests/<iid>/head`) | `merge-request-checked`: one pod without a clone that names the request |
| anything else: `main` moved between the request's pipeline and the merge, a push that is not a merge, a parent that is no request's head, a git error | every check of `ci/checks.yml`, as on a tag; `lint` compares with the commit before the push (`PUSH_BEFORE_SHA`, `ci/base.sh`) |

Checks that exit at once after a tree compare were not taken: they would still start six pods, five of them pulling the new `latest`. The rest of a `main` pipeline is the image update (CI image) and `prune-images`.

**What the passes build.** The CI image holds the three passes and repo-lint's host build done for the commit it was made from, and the list of that commit's files. `ci/restore-mtimes.sh` dates every file of the job's clone that is the same as there back to 2000-01-01. Cargo judges a workspace crate's freshness by its files' modification times, and a fresh clone dates every file now. So cargo, by its own fingerprints, builds exactly the crates whose files changed since the image's commit and the crates that depend on them, and finds every other crate and every dependency fresh. The passes take the whole workspace (`--workspace`) because a subset (`-p`) unifies other features: `windows`, `eframe`, `wgpu-hal` and a dozen more crates would be built again in every job.

### Tests

The workspace is built for Windows only: `bsp-model`, which nearly every crate depends on, calls Win32 for its clock, and the pipeline crates need D3D11, WGC or WASAPI. So their tests do not run on the Linux runner; they run locally through `scripts/rust-check.sh`, under cargo-nextest (rule `rust-build`, The check). The pipeline type-checks every test in `clippy-tests` and runs repo-lint's own tests on the host. It does not link the tests (`cargo xwin test --no-run`): the local check builds and runs them, and the release build links every program. Wine is not used: most tests need a real D3D11 device, WGC or WASAPI, which it does not offer, and a test that passes under Wine says nothing of Windows.

## CI image

`ci/image.sh` builds `$CI_REGISTRY_IMAGE/ci`: the `cargo-xwin` image (`XWIN_IMAGE`, by digest) plus one layer with cargo-about (`ci/install-build-deps.sh`), the toolchain of `rust-toolchain.toml` with the Windows target, the MSVC CRT and Windows SDK of xwin, the unpacked crates of `Cargo.lock` and `/opt/target` with the builds above. The job runs in the image it extends, so the layer is what the job wrote; `crane` puts it onto the base and pushes, with no Docker daemon. The jobs and the image share their paths, variables and commands (`.rust-env`, `ci/rust-check.sh`), which keeps cargo's fingerprints equal.

| Pipeline | Image job | Tag the Rust jobs use |
|---|---|---|
| merge request that changes what the image is made from (`.image-inputs`) | `ci-image` from the base | `mr-<iid>-<pipeline id>`, its own |
| other merge request | none | `latest` |
| `main` after a change to those | `ci-image` from the base, `latest` | `latest`, after the job |
| `main` after any other push, a dependency, a manifest or a profile included | `ci-image-update` from `latest`: cargo builds what the change touched | `latest`, after the job |
| tag | none | `latest` |

**What the image is made from** is the list `.image-inputs` in `ci/image.yml`: that file (the base image `XWIN_IMAGE` by digest, `WINDOWS_TARGET` and `.rust-env`, the paths and variables of the image's builds), `ci/image.sh`, `ci/install-build-deps.sh` (cargo-about), `ci/restore-mtimes.sh` and `rust-toolchain.toml`. Only these build an image from the base, about 9 to 12 minutes: the update job runs in `latest`, so a new base, tool or toolchain needs the cold build to reach the image. Everything else (a dependency or a profile in a manifest, the lock, the flags of a pass in `ci/rust-check.sh` or `ci/doc.sh`, or any other line of `.gitlab-ci.yml`) is the incremental update's work: cargo's fingerprints build again what changed. An update after a dependency change keeps the old dependency's builds in `/opt/target` until the next cold build; every image job prints the folder's size (Runner).

The jobs pull `latest` on every start, so a new image counts from the next job. An image older than `main` stays correct: cargo builds what changed since its commit, so a merge request only takes longer.

**When `latest` is gone.** Every Rust job of a merge request that does not build its own image pulls `latest`, so without it they fail at the pull (`ErrImagePull ... ci:latest: not found`). GitLab moves no project that still holds registry tags, so a project move empties the registry. Rebuild it from the base with one pipeline on `main`: `glab ci run -b main` (or Build > Pipelines > Run pipeline); `ci-image` runs for a `web` or `api` pipeline on `main`.

**Who may push `latest`.** The registry protects the tag `latest` (tag protection rule `^latest$`: push and delete only by an administrator). A pipeline's job token acts with the role of the user who started it and is refused (`PROTECTED_TAG: insufficient permissions to push or delete protected tag`). A deploy token passes the rule. The deploy token (`write_registry`, `read_registry`) lies in the protected variables `CI_IMAGE_PUSH_USER` and `CI_IMAGE_PUSH_TOKEN` (masked), which only protected refs see, and `ci/image.sh` pushes `latest` with it and nothing else. So only `main`'s pipeline, or a protected tag's, can set `latest`; a merge request pipeline sees neither variable. The release build also checks that its image was built from a commit on `main` (`ci/check-image-origin.sh`: the image names its commit in `/opt/target/ci-image-commit` and in the label `org.opencontainers.image.revision`) and stops otherwise.

**Merge request images.** A merge request has one image at most: after its image job pushed `mr-<iid>-<pipeline id>`, `ci/prune-images.py` deletes the request's older ones. Job `prune-images` runs in every merge request and `main` pipeline and deletes every image of a request that is no longer open, so a merged request's image goes with the merge's `main` pipeline and a closed request's with the next pipeline of any request or of `main`; GitLab starts no pipeline when a request is closed. The registry's cleanup policy is the backstop: daily, tags matching `^mr-.*` older than 7 days, the shortest age it offers. `latest` is kept by `name_regex_keep` and, being protected, cannot be removed by a cleanup policy anyway.

## Runner

The jobs run as pods of a Kubernetes executor. Its limits shape the jobs:

- Every capability is dropped: a job's root cannot switch users, change owners or write to another user's files. So `ci/install-build-deps.sh` unpacks `cargo-about` into `/opt/build-deps` instead of installing it, and the image is built without a Docker daemon.
- A job's CPU, memory and disk are limited. So jobs build without incremental data and without debug info, and each prints what `/opt/target` takes at its end.
- The Rust jobs use no GitLab cache: the image holds what a cache would.

## Secret scan

Job `secret-scan` scans with gitleaks and its default rules (`ci/secret-scan.sh`): in a merge request the request's commits, from its diff base to `HEAD`, fetching the full history only when the shallow clone does not reach that base; on `main` and the tags the full history. `.gitleaks.toml` exempts one value from the rule `generic-api-key`: the made-up GSI token `0123456789abcdef0123456789abcdef` of the CS2 and Dota 2 fixtures and tests. Any other value, and every other rule, still fails the job.

## Third-party notices

Every package holds `THIRD-PARTY-NOTICES.txt` beside its program, and the setup's download one with the notices of everything it carries, as the licenses of the shipped crates ask. `cargo-about` writes them. It is the one generator, pinned by version in `ci/install-build-deps.sh`, which puts it into the CI image (the Linux build by its checksum there, the Windows build by its checksum in `scripts/windows-tool.sh`). The config and the template are `ci/about.toml` and `ci/about.hbs`, and `scripts/notices.sh` holds the file's format.

- **The base's notices are committed**: `sh scripts/notices.sh` writes `assets/notices/THIRD-PARTY-NOTICES.txt` for `Backspin.exe`, `Backspin Recorder.exe` and `Backspin Setup.exe`, whose copy stays beside the base for Apps & Features. The app embeds that file and shows it in Settings, About, Third-party software, so a local ship carries the same list as a release. `ci/build-release.sh` copies it beside the base.
- **Drift**: the `notices` job runs `sh scripts/notices.sh --check`. Run it locally too when a change touches the lock, a manifest or one of the script's inputs; a stale file fails with "run sh scripts/notices.sh". After `cargo update` or a new dependency, run it and commit the file with the lock. On Windows, cargo-about and cargo-nextest share `%LOCALAPPDATA%/backspin-dev/tools` across checkouts. Each version downloads once.
- **An add-on's notices** are written at release time only, by `sh scripts/notices.sh --addon <crate> <exe> <file>` in `ci/build-release.sh`.
- It lists only what links on the Windows target, per program under its name, and a crate under a license outside `accepted` stops the build. MPL-2.0 (symphonia among them) asks to say where the source is: each entry names its repository. The workspace's own crates are `publish = false` and so not listed (`[private] ignore`).
- The script appends what no crate brings: the Inter font's OFL text (`ui-theme`, in every program), the licenses of the NVENC, NVDEC, AMF and VPL headers the bindings were written from (each in the programs that link it; every add-on gets the decoder ones through `bsp-decode`) and the AnalogSense SDK's MIT notice (`bsp-input`, in the app and the recorder).
- The Rust standard library and the statically linked Microsoft C runtime are named by hand in the file's preamble. egui's fonts come through `epaint_default_fonts`.
- Backspin itself is licensed under FSL-1.1-ALv2: `LICENSE` at the root, `license-file` in the workspace's manifest.

## CI variables

Set them in the project's CI/CD settings or with `glab variable set`. The three `CDL_*` publish variables are protected, so only `main` and protected tags can read them.

| Variable | Holds |
|---|---|
| `CDL_CI_PROJECT` | The project path of the Creative Downloads CLI, whose publish template `.gitlab-ci.yml` includes. Not protected: every pipeline reads the include. |
| `CDL_TOKEN` | Creative Downloads token with the scopes `creations:read` and `packages:publish`. Also masked. |
| `CDL_CREATION` | The creation "Backspin" |
| `CDL_VARIANT` | Its variant |

Creative Downloads' CI template installs `cdl` in the job with the job token. If that project's inbound job token scope is turned on, its allowlist must name this project.

## Renew the token

The token expires 180 days after it was made; job `creative-downloads` cannot publish after that. After the maintainer has logged in with `cdl auth login`, pipe the new secret straight into the variable, so that it reaches neither a file nor a log:

```sh
cdl token create --name "backspin release job" --expires-in 180 \
    --scope creations:read --scope packages:publish \
  | GITLAB_HOST=<gitlab host> glab variable set CDL_TOKEN --masked --protected -R <group>/<project>
```

## GitHub mirror

The public repository is <https://github.com/Crasius/backspin>. Only the GitLab project's push mirror writes to it; nobody pushes or merges there (rule `git-flow`).

- **GitLab side:** Settings, Repository, Mirroring repositories holds one push mirror to `ssh://git@github.com/Crasius/backspin.git` with SSH public key authentication and "Mirror only protected branches". It carries `main` and every tag, so a tag pushed to `origin` is public.
- **GitHub side:** the mirror's public key is a deploy key with write access (Settings, Deploy keys). Two rulesets let only deploy keys write: one covers updating, deleting and force-pushing `main`, the other creating, changing and deleting `v*` tags. No account bypasses them, the owner's included. Merging is limited to merge commits, GitHub Actions need approval for every pull request of an outside contributor, and private vulnerability reporting and secret scanning with push protection are on. The rulesets, the approval, vulnerability reporting and secret scanning need a public repository; while it is private they are off, so check them after making it public.
- **A mirror run that fails:** the GitLab page shows the error. A rejected key means the deploy key was removed or lost its write access: read the key again (`GET /projects/:id/remote_mirrors/:mirror_id/public_key`) and add it as a deploy key.
- **Pull requests** land through GitLab (`scripts/land-pr.sh`, rule `git-flow`); `.github/workflows/pull-request.yml` checks them on a Windows runner.

## Limits

- The programs are not signed. Windows SmartScreen warns on a file that came through a browser. A signature of the setup would have to be made after its payload is appended: the payload lies past the end of the PE image, and `bsp_setup::payload` finds it by the file's last 24 bytes, which an appended signature would move.
- The GitLab pipeline runs no test of the Windows crates; it type-checks them. The tests run on a Windows machine (`scripts/rust-check.sh`), and for a GitHub pull request on its Windows runner (`.github/workflows/pull-request.yml`).
- The GitLab pipeline has no Windows runner, so nothing starts the cross-built programs before they ship.
