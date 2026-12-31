# Release builds and CI

The project's GitLab pipeline (`.gitlab-ci.yml`, `ci/checks.yml`, `ci/image.yml`, scripts in `ci/`) checks every merge request, builds the release programs in the one that sets a new version, and checks a push to `main` only when no merge request pipeline passed its tree. A pipeline runs only what verifies something not yet verified. A release tag publishes the programs of its merge request to Creative Downloads, in one release with four downloads: the setup and the portable folder, each without and with the paid Backspin Cloud. A tag of an add-on publishes that add-on alone, for the update in the app.

## Cut a release

1. In a worktree, run `pwsh -NoProfile -File scripts/set-version.ps1 -Version X.Y.Z`. It sets `version` in `[workspace.package]` of the root `Cargo.toml` and brings both `Cargo.lock` after it (the root's and that of `addons/`; only the workspace crates' versions change and nothing compiles). An add-on has a version of its own, in its `Cargo.toml` or `addon.json`. In the same change, add the section `## vX.Y.Z` to the top of `CHANGELOG.md`: only what players notice, in plain words (`AGENTS.md`, Engineering). Merge through a green merge request: its pipeline runs the checks and, because `CHANGELOG.md` changed, builds every release program (`release-part`).
2. Tag the merge commit right away and push the tag: `git tag vX.Y.Z <commit>`, `git push origin vX.Y.Z`. The `main` pipeline need not end first, because the publish asks for the proof itself (The publish).
3. The tag's job `creative-downloads` publishes. Its artifacts `publish.json` and `release-notes.md` show what went out. When it ends as a warning (exit code 76), it published nothing and started a second pipeline for the tag, which checks, builds and publishes: wait for that one.

The tag must equal the version in `Cargo.toml`: the publish stops otherwise (`ci/build-release.sh assemble`). The programs carry that version in their file properties: `winresource` takes it from Cargo (`crates/*/build.rs`). Settings, About names the commit of the merge request's head, which the tagged merge commit contains. Only a protected tag publishes; `v*` tags are protected, so only Maintainers can create one. The release notes are the tag's section of `CHANGELOG.md` (`ci/release-notes.sh`); a tag without its section stops the publish.

### The publish

`ci/publish-release.sh` builds and checks nothing. `ci/release-proof.sh` asks for the proof, and `ci/release-proof.py` takes the programs of the merge request only when all of this holds:

- the tagged commit is the merge commit of a merge request and has the same files as that request's head;
- every job of the head's last pipeline is green, the checks and the parts;
- GitLab still has the files of each part (14 days). They come from the job that wrote them, by its id, so no other job can put a file there.

So a merge request that `main` overtook publishes nothing by itself: merge `main` into it before its last pipeline. Without the proof the job starts a pipeline for the tag that runs every check, builds every part and publishes. A person who starts a pipeline on a tag gets the same. An unexpected answer of GitLab fails the job; run it again.

`sh ci/publish-creative-downloads.sh <notes file> --dry-run` checks the files and packs the setups without an upload.

### The release image

Setting a version changes every crate of the workspace, but none of its dependencies. The parts therefore run in the image `ci/release`: the CI image and a layer with the dependencies compiled for the release profile (`ci/release-image.sh`). On `main`, job `release-image` builds it again when an external package, a manifest, the toolchain or the release flags (`ci/release-env.sh`) changed, and ends at once otherwise. An older image stays correct, since cargo compiles what it lacks. `ci/check-image-origin.sh` stops a part in an image that was not built from a commit on `main`. When the image is gone, start a pipeline on `main` by hand (Build, Pipelines, Run pipeline).

## An add-on alone

A shipped add-on comes out between two releases of Backspin too: the user gets it with "Look for updates" on the Add-ons page.

1. In the change to the add-on, raise its version: `version` in its `Cargo.toml` (and `addons/Cargo.lock`), or in the `addon.json` of one without code. The numbers are semantic: a region or an interface that is gone or means something else is a new first number, because other add-ons say which one they were made for. In the same change write `addons/<id>/release.json`:

   ```json
   {
     "backspin": "0.8.0",
     "news": { "en": "Notices kills in the new HUD.", "de": "...", "es": "..." }
   }
   ```

   `backspin` is the oldest Backspin that takes it: the one that has everything its screen rules and its code use. `news` is what the user reads beside the button, as player's words as in `CHANGELOG.md`.
2. Merge through a green merge request, tag the merge commit `addon/<id>/vX.Y.Z` and push the tag.
3. `addon-build` packs the add-on and `addon-publish` signs it and brings it out. When `addon-build` ends as a warning (exit code 76), the merge request did not check exactly the tagged files, and a second pipeline for the tag does all of it (The publish, above).

The next release of Backspin ships the add-on in that version or a later one, and the update on the user's PC goes by itself.

### What is published

Two files in the project's generic package registry, package `addons`, version `1`. `https://backspin-clips.com/addons/<file>` leads there, and Backspin knows only that address, so the place can change without a new Backspin.

- **`<id>-<version>.bspaddon`**: a zip with the package, its proof (every file with its length and SHA-256, the oldest Backspin) and the signature on that proof.
- **`addons.list`**: the newest version of each add-on with its length, its hash, its news and what it needs, signed too. It only shows what there is; a package counts by its own signature.

`tools/addon-release` writes both with the code by which the programs check them (`crates/bsp-signed`), and goes on only when the signature counts by the public keys of the tagged source. An add-on version comes out once. The job that signs compiles nothing, and the one that compiles has no key.

### The keys

Ed25519, two pairs. The public halves are the files `crates/bsp-signed/keys/daily.der` and `reserve.der`; while they are empty no signature counts. The maintainer makes both pairs once, with `sh scripts/addon-keys.sh` in a terminal of their own, and nobody else ever sees a private half. The script shows none and writes none into a file.

- **Daily**: its private half is the CI variable `ADDON_KEY`, one line of base64 over its DER, hidden, protected and for the environment `addons` alone, so only `addon-publish` on a protected tag gets it.
- **Reserve**: its private half, a line of the same kind, lies in the maintainer's key vault. Every Backspin takes its signature as it takes the daily one's.
- **The daily key is lost**: make a new pair (`openssl genpkey -algorithm ed25519 -outform DER`, its public half with `openssl pkey -inform DER -pubout -outform DER`) and put its public half into the source. Until that Backspin is out, `ADDON_KEY` holds the reserve key.
- **The daily key is stolen**: the same, and call the old one back at once. Fetch `addons.list`, write the next one with `addon-release call-back addons.list <old daily.der> .`, sign `addons.json` with the reserve key (its line from the vault through `openssl base64 -d -A` is `reserve.private.der`; `openssl pkeyutl -sign -rawin -keyform DER -inkey reserve.private.der -in addons.json -out addons.sig`; then delete that file), and publish what `addon-release list addons.json addons.sig .` writes. Each Backspin that loads it takes nothing more by the old key, for good.

### Set up once

1. `sh scripts/addon-keys.sh`, and the commit of the two public halves it leaves in `crates/bsp-signed/keys`.
2. Protect the tags `addon/*` as `v*` are.
3. Let everybody read the package registry: Settings, General, Visibility, "Allow anyone to pull from package registry". It holds nothing but the add-ons.
4. For the first add-on that ever comes out, set the CI variable `ADDONS_FIRST` to `1` and delete it afterwards. Without it a missing list is a fault, because a new one would forget every other add-on.

## Platforms

Backspin runs on Windows x64 only (Windows.Graphics.Capture, D3D11, WASAPI, the encoders' native SDKs). The pipeline runs on Linux, so every Windows step is a cross-build: `cargo xwin` in the `cargo-xwin` image, pinned by digest in `ci/image.yml`, with the MSVC CRT and the Windows SDK that `xwin` downloads into `.xwin-cache`.

| Download | Target | Runs on |
|---|---|---|
| `BackspinSetup` (`windows:x64`) | `x86_64-pc-windows-msvc` | Windows 10 or newer, x64 |
| `BackspinPortable` (`windows:x64`) | `x86_64-pc-windows-msvc` | the same |
| `BackspinSetupWithCloud`, `BackspinPortableWithCloud` (`windows:x64`) | `x86_64-pc-windows-msvc` | the same |

There is no Windows arm64 build. The recorder encodes only through NVENC, AMF and oneVPL, whose x64 runtimes (`nvEncodeAPI64.dll`, `amfrt64.dll`, Intel's VPL runtime) an Arm machine does not have.

- MSVC, not GNU: the target of the MSVC CRT and the Windows SDK that `xwin` downloads (above).
- `+crt-static`: a fresh Windows need not have the Visual C++ redistributable.
- `/IGNORE:4099`: the CRT libraries name debug files that only Microsoft has, and the release profile strips debug info anyway. `lld-link` warns about each one otherwise.
- The icon, the asInvoker manifest and the version info come from each program's `build.rs` through `winresource`, which calls `llvm-rc` on a Linux host. Its build dependency has no Windows-only cfg, because a build dependency's cfg reads the host.
- `ring` is compiled by `clang-cl` from the image.
- The encoder SDKs are loaded at run time from System32 or the driver store (RL018), so nothing of them links at build time. Their headers in `crates/*/vendor/` are only the source of the hand-written bindings.

## Packages

The programs lie beside each other and every add-on is a package in `addons2\`, as `scripts/ship.ps1` lays them out in `dist\`. `ci/build-release.sh` builds each program in a build of its own, so that its features never unify into another's; the packages are made by `backspin pack`, which runs on the runner itself. A package from there has no compiled module, because that would be the runner's: the add-on compiler, which ships beside the host, makes it on the user's PC at the first start. The parts build in parallel jobs (`release-part`); `build-release.sh assemble` places their files as two folders, one of them without `addons2/backspin-cloud/`. The publish appends each folder to a copy of the setup's program as its payload (`ci/pack-setup.sh`), because an artifact with the packed setups is too large for GitLab (413, 2026-12-24, v0.7.0). The downloads come out in `dist/windows-x64/`:

```text
dist/windows-x64/
  SetupProgram/        backspin-setup.exe, the setup without a payload; not a download
  BackspinSetup/       Backspin Setup.exe (the payload appended), THIRD-PARTY-NOTICES.txt
  BackspinPortable/    Backspin.exe, Backspin Recorder.exe, Backspin Host.exe,
                         Backspin Add-on Compiler.exe, THIRD-PARTY-NOTICES.txt
                         addons2/<id>/  addon.json, addon.wasm, pictures/, words/, game/
  BackspinSetupWithCloud/, BackspinPortableWithCloud/
                       the same two with the add-on backspin-cloud
  BackspinStore/       the same as BackspinPortable, with the store build of Backspin.exe
```

- **The setup** installs per user into `%LOCALAPPDATA%\Programs\Backspin` with the add-ons you switch on. Run again (the download, or Modify in Apps & Features), it adds and removes add-ons, updates the base to its version, or uninstalls. Headless: `"Backspin Setup.exe" [--install-dir <dir>] [--addons <id,...>] --quiet` and `--uninstall --quiet` (`bsp_setup::cli`). The copy in the install folder hands over to a copy in the temp folder and exits at once, so a headless uninstall through it returns before the folder is gone (`bsp_setup::handover`).
- **Without and with Backspin Cloud.** The two downloads with the plain names hold nothing of the add-on `backspin-cloud`: no package, no page and no entry in the setup. The other files are the same. A setup without it leaves an installed Backspin Cloud at its old version (`bsp_setup::plan`), so its users update with the setup that carries it.
- **The portable folder** is the programs with the add-ons, unpacked and run where it lies. It writes no registry entry and no shortcut.
- **The payload** is the portable folder as a ustar archive under `gzip -9`, behind a trailer `BSPSETUP` and its length in 16 hex digits (`bsp_setup::payload`). `ci/pack-setup.sh` writes it with `tar` and `gzip` alone, so it runs on the Linux runner and in Git Bash on a local `dist\`: `sh ci/pack-setup.sh <backspin-setup.exe> <folder> <output exe>`. Deflate was chosen over zstd: zstd packs about a fifth smaller but takes about four times as long, flate2 is already in the dependency tree, and `gzip` is in every image.

**The store folder** `BackspinStore/` is the portable folder with `Backspin.exe` built a second time with `BSP_CHANNEL=store`. That build shows no tip link; the rest is byte for byte the portable folder's. It carries no setup. It is not published to Creative Downloads, so no release waits for it: the tag's pipeline builds its `Backspin.exe` beside the publish (`store-build`), and a pipeline by hand on `main` lays out the whole folder (`build-windows-x64`).

`ci/publish-creative-downloads.sh` publishes the setups and the portable folders as Windows x64 downloads of the same release; the download page hands out each as a `.zip`, so a setup comes as a zip that holds the one program. A new add-on in `addons/` joins every download by itself. The publish stops when one of its files is missing from a portable folder, a setup has no payload or `BackspinPortable` holds Backspin Cloud.

## Checks

The merge request pipeline checks every change before it reaches `main`; the local check is `scripts/rust-check.sh`. The jobs are in `ci/checks.yml`:

- `lint`: formatting, repo-lint and its own tests.
- `notices`: `sh scripts/notices.sh --check` (Third-party notices), when one of its inputs changed.
- `clippy-tests`, `clippy`, `doc` (`ci/rust-check.sh`): the two clippy passes and the doc build against the Windows target, for the whole workspace. `--all-targets` type-checks every test; the plain pass lints the shipped variant (rule `rust`, Check).
- `secret-scan` runs the secret scan and `sh .agents/hooks/repo-check.sh` for repository hygiene.

Only a merge request limited to Markdown files directly under `docs/` and the root README, changelog, contributing and security guides runs just `secret-scan` in the check stage. Any other path also selects `lint`, both clippy passes and `doc`. A push to `main` is checked again only when its tree is not the one the merge request's pipeline passed.

### Tests

The workspace is built for Windows only: `bsp-model`, which nearly every crate depends on, calls Win32 for its clock, and the pipeline crates need D3D11, WGC or WASAPI. So their tests do not run on the Linux runner; they run locally through `scripts/rust-check.sh`, under cargo-nextest (rule `rust-build`, The check). The pipeline type-checks every test in `clippy-tests` and runs repo-lint's own tests on the host. It does not link the tests (`cargo xwin test --no-run`): the local check builds and runs them, and the release build links every program. Wine is not used: most tests need a real D3D11 device, WGC or WASAPI, which it does not offer, and a test that passes under Wine says nothing of Windows.

### GitHub

`.github/workflows/pull-request.yml` checks a pull request on GitHub's runners in jobs beside each other: `lint` on Linux, `clippy` and `tests` on Windows.

- A pull request builds what it changes and runs the tests of the changed crates and their dependents (`ci/github-scope.sh`). A documentation-only one runs just `lint`; one that changes the workflow or a file in `ci/` or `scripts/` checks everything.
- A push to `main` runs the same jobs with every test and keeps each successful build in GitHub's cache, from which the pull requests start (`ci/restore-mtimes.sh`). After a changed `Cargo.lock`, root `Cargo.toml` or toolchain, `main` builds once from the ground up.
- A test that hangs ends after two minutes there (profile `ci` in `.config/nextest.toml`).

## Secret scan

Job `secret-scan` scans with gitleaks and its default rules (`ci/secret-scan.sh`): in a merge request the request's commits, from its diff base to `HEAD`, fetching the full history only when the shallow clone does not reach that base; in one that sets a new version and on `main` the full history. `.gitleaks.toml` exempts one value from the rule `generic-api-key`: the made-up GSI token `0123456789abcdef0123456789abcdef` of the CS2 and Dota 2 fixtures and tests. Any other value, and every other rule, still fails the job.

## Third-party notices

`THIRD-PARTY-NOTICES.txt` lies beside the programs and beside the setup, as the licenses of the shipped crates ask. `cargo-about` writes them. It is the one generator, pinned by version in `ci/install-build-deps.sh`, which puts it into the CI image (the Linux build by its checksum there, the Windows build by its checksum in `scripts/windows-tool.sh`). The config and the template are `ci/about.toml` and `ci/about.hbs`, and `scripts/notices.sh` holds the file's format.

- **They are committed**: `sh scripts/notices.sh` writes `assets/notices/THIRD-PARTY-NOTICES.txt` for every program, for the modules of the add-ons together, and for `Backspin Setup.exe`, whose copy stays beside the programs for Apps & Features. The app embeds that file and shows it in Settings, About, Third-party software, so a local ship carries the same list as a release. `ci/build-release.sh` copies it beside the programs.
- **Drift**: the `notices` job runs `sh scripts/notices.sh --check`. Run it locally too when a change touches the lock, a manifest or one of the script's inputs; a stale file fails with "run sh scripts/notices.sh". After `cargo update` or a new dependency, run it and commit the file with the lock. On Windows, cargo-about and cargo-nextest share `%LOCALAPPDATA%/backspin-dev/tools` across checkouts. Each version downloads once.
- **What it reads**: cargo-about searches every file of a crate for license texts. `ci/about.toml` names the license files of Microsoft's large bindings with their checksums, so it does not read their sources. Another text under those names makes it read the crate again.
- It lists only what links on the Windows target, per program under its name, and a crate under a license outside `accepted` stops the build. MPL-2.0 (symphonia among them) asks to say where the source is: each entry names its repository. The workspace's own crates are `publish = false` and so not listed (`[private] ignore`).
- The script appends what no crate brings: the Inter font's OFL text (`ui-theme`, in every program), the licenses of the NVENC, AMF and VPL headers the bindings were written from (each in the programs that link it) and the AnalogSense SDK's MIT notice (`bsp-input`, in the app and the recorder).
- The Rust standard library and the statically linked Microsoft C runtime are named by hand in the file's preamble. egui's fonts come through `epaint_default_fonts`.
- Backspin itself is licensed under FSL-1.1-ALv2: `LICENSE` at the root, `license-file` in the workspace's manifest.

## Limits

- The programs are not signed. Windows SmartScreen warns on a file that came through a browser. A signature of the setup would have to be made after its payload is appended: the payload lies past the end of the PE image, and `bsp_setup::payload` finds it by the file's last 24 bytes, which an appended signature would move.
- The GitLab pipeline runs no test of the Windows crates; it type-checks them. The tests run on a Windows machine (`scripts/rust-check.sh`), and on GitHub's Windows runner for a pull request and after each push to `main` (GitHub, above).
- The GitLab pipeline has no Windows runner, so nothing starts the cross-built programs before they ship.
