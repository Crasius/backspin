# Release builds and CI

The project's GitLab pipeline (`.gitlab-ci.yml`, `ci/checks.yml`, `ci/image.yml`, scripts in `ci/`) checks every merge request, builds the release programs in the one that sets a new version, and checks a push to `main` only when no merge request pipeline passed its tree. A pipeline runs only what verifies something not yet verified. A release tag publishes the programs of its merge request to Creative Downloads, in one release with four downloads: the setup and the portable folder, each without and with the paid Backspin Cloud.

## Cut a release

1. In a worktree, run `pwsh -NoProfile -File scripts/set-version.ps1 -Version X.Y.Z`. It sets `version` in `[workspace.package]` of the root `Cargo.toml` and brings both `Cargo.lock` after it (the root's and that of `addons/`; only the workspace crates' versions change and nothing compiles). An add-on has a version of its own, in its `Cargo.toml` or `addon.json`. In the same change, add the section `## vX.Y.Z` to the top of `CHANGELOG.md`: only what players notice, in plain words (`AGENTS.md`, Engineering). Merge through a green merge request: its pipeline runs the checks and, because `CHANGELOG.md` changed, builds every release program (`release-part`).
2. Tag the merge commit right away and push the tag: `git tag vX.Y.Z <commit>`, `git push origin vX.Y.Z`. The `main` pipeline need not end first, because the publish asks for the proof itself (The publish).
3. The tag's job `creative-downloads` publishes. Its artifacts `publish.json` and `release-notes.md` show what went out. When it ends as a warning (exit code 76), it published nothing and started a second pipeline for the tag, which checks, builds and publishes: wait for that one.

The tag must equal the version in `Cargo.toml`: the publish stops otherwise (`ci/build-release.sh assemble`). Settings, About names the commit of the merge request's head, which the tagged merge commit contains. Only a protected tag publishes; `v*` tags are protected, so only Maintainers can create one. The release notes are the tag's section of `CHANGELOG.md` (`ci/release-notes.sh`); a tag without its section stops the publish.

### The publish

`ci/publish-release.sh` builds and checks nothing. `ci/release-proof.py` takes the programs of the merge request only when all of this holds:

- the tagged commit is the merge commit of a merge request and has the same files as that request's head;
- every job of the head's last pipeline is green, the checks and the parts;
- GitLab still has the files of each part (14 days). They come from the job that wrote them, by its id, so no other job can put a file there.

So a merge request that `main` overtook publishes nothing by itself: merge `main` into it before its last pipeline. Without the proof the job starts a pipeline for the tag that runs every check, builds every part and publishes. A person who starts a pipeline on a tag gets the same. An unexpected answer of GitLab fails the job; run it again.

`sh ci/publish-creative-downloads.sh <notes file> --dry-run` checks the files and packs the setups without an upload.

### The release image

Setting a version changes every crate of the workspace, but none of its dependencies. The parts therefore run in the release image: the CI image and a layer with the dependencies compiled for the release profile (`ci/release-image.sh`). On `main`, job `release-image` builds it again when an external package, a manifest, the toolchain or the release flags (`ci/release-env.sh`) changed, and ends at once otherwise. An older image stays correct, since cargo compiles what it lacks. `ci/check-image-origin.sh` stops a part in an image that was not built from a commit on `main`. When the image is gone, start a pipeline on `main` by hand (Build, Pipelines, Run pipeline).

## Platforms

Backspin runs on Windows x64 only (Windows 10 or newer; target `x86_64-pc-windows-msvc`). The pipeline runs on Linux, so every Windows step is a cross-build with `cargo xwin`, which brings the MSVC CRT and the Windows SDK.

There is no Windows arm64 build: the recorder encodes only through the runtimes of NVIDIA, AMD and Intel, which exist for x64.

- `+crt-static`: a fresh Windows need not have the Visual C++ redistributable.
- `/IGNORE:4099`: the CRT libraries name debug files that only Microsoft has, and `lld-link` warns about each one otherwise.
- A `build.rs` has no Windows-only cfg on its build dependency `winresource`, because a build dependency's cfg reads the host, which is Linux here.
- The encoder SDKs are loaded at run time from System32 or the driver store (RL018), so nothing of them links at build time. Their headers in `crates/*/vendor/` are only the source of the hand-written bindings.

## Packages

The programs lie beside each other and every add-on is a package in `addons2\`, as `scripts/ship.ps1` lays them out in `dist\`. `ci/build-release.sh` builds each program in a build of its own, so that its features never unify into another's. An add-on's package from the pipeline holds no machine code, because that would be the runner's: the add-on compiler, which ships beside the host, makes it on the user's PC. The publish appends the payload to the setup, because an artifact with the packed setups is too large for GitLab. The downloads come out in `dist/windows-x64/`:

```text
BackspinSetup/       Backspin Setup.exe (the payload appended), THIRD-PARTY-NOTICES.txt
BackspinPortable/    Backspin.exe, Backspin Recorder.exe, Backspin Host.exe,
                       Backspin Add-on Compiler.exe, THIRD-PARTY-NOTICES.txt
                       addons2/<id>/  the add-on's package
BackspinSetupWithCloud/, BackspinPortableWithCloud/
                     the same two with the add-on backspin-cloud
BackspinStore/       BackspinPortable with the store build of Backspin.exe; not published
```

- **The setup** installs per user into `%LOCALAPPDATA%\Programs\Backspin` with the add-ons you pick, all of them unless you switch some off. Run again (the download, Modify in Apps & Features, or "Add or remove" in Settings, Add-ons), it adds and removes add-ons, updates everything to its version, or uninstalls. An update keeps your choice and adds what is new. Headless: `"Backspin Setup.exe" [--install-dir <dir>] [--addons <id,...>] --quiet` and `--uninstall --quiet`. An uninstall started from the install folder hands over to a copy in the temp folder and returns before the folder is gone.
- **Without and with Backspin Cloud.** The two downloads with the plain names hold nothing of the add-on `backspin-cloud`. A setup without it leaves an installed Backspin Cloud at its old version, so its users update with the setup that carries it.
- **The portable folder** runs where it lies and writes no registry entry and no shortcut.
- **The payload** is the portable folder as a ustar archive under `gzip -9` with a trailer (`bsp_setup::payload`). To pack a local `dist\`: `sh ci/pack-setup.sh <backspin-setup.exe> <folder> <output exe>`. Deflate was chosen over zstd: zstd packs about a fifth smaller but takes about four times as long, flate2 is already in the dependency tree, and `gzip` is in every image.
- **The store folder** holds `Backspin.exe` built with `BSP_CHANNEL=store`, which shows no tip link. The tag's pipeline builds that program beside the publish (`store-build`); a pipeline by hand on `main` lays out the whole folder (`build-windows-x64`).

The download page hands out each download as a `.zip`. A new add-on in `addons/` joins every download by itself; the publish stops when one is missing from a portable folder or when `BackspinPortable` holds Backspin Cloud.

## Checks

The merge request pipeline checks every change before it reaches `main`; the local check is `scripts/rust-check.sh`. The jobs are in `ci/checks.yml`. Two clippy passes run because `--all-targets` type-checks every test and only the plain pass lints the shipped variant. `secret-scan` also runs `sh .agents/hooks/repo-check.sh`.

Only a merge request limited to Markdown files directly under `docs/` and the root README, changelog, contributing and security guides runs just `secret-scan` in the check stage. Any other path also selects `lint`, both clippy passes and `doc`. A push to `main` is checked again only when its tree is not the one the merge request's pipeline passed.

### Tests

The workspace is built for Windows only: `bsp-model`, which nearly every crate depends on, calls Win32 for its clock, and the pipeline crates need D3D11, WGC or WASAPI. So their tests do not run on the Linux runner; they run locally through `scripts/rust-check.sh`, under cargo-nextest (rule `rust-build`, The check). The pipeline type-checks every test in `clippy-tests` and runs repo-lint's own tests on the host. It does not link the tests (`cargo xwin test --no-run`): the local check builds and runs them, and the release build links every program. Wine is not used: most tests need a real D3D11 device, WGC or WASAPI, which it does not offer, and a test that passes under Wine says nothing of Windows.

### GitHub

`.github/workflows/pull-request.yml` checks a pull request on GitHub's runners in jobs beside each other: `lint` on Linux, `clippy` and `tests` on Windows.

- A pull request builds what it changes and runs the tests of the changed crates and their dependents (`ci/github-scope.sh`). A documentation-only one runs just `lint`; one that changes the workflow or a file in `ci/` or `scripts/` checks everything.
- A push to `main` runs the same jobs with every test and keeps each successful build in GitHub's cache, from which the pull requests start (`ci/restore-mtimes.sh`). After a changed `Cargo.lock`, root `Cargo.toml` or toolchain, `main` builds once from the ground up.
- A test that hangs ends after two minutes there (profile `ci` in `.config/nextest.toml`).

## Secret scan

Job `secret-scan` scans with gitleaks and its default rules (`ci/secret-scan.sh`): in a merge request the request's commits, from its diff base to `HEAD`, fetching the full history only when the shallow clone does not reach that base; in one that sets a new version and on `main` the full history. `.gitleaks.toml` exempts two things: the made-up GSI token of the CS2 and Dota 2 fixtures, for the rule `generic-api-key` only, and the generated `.agents/toolkit.lock.yaml`, whose git blob hashes that rule takes for secrets.

## Third-party notices

`THIRD-PARTY-NOTICES.txt` lies beside the programs and beside the setup, as the licenses of the shipped crates ask. `cargo-about` writes it. Its version and Linux checksum are pinned in `ci/install-build-deps.sh`, the Windows checksum in `scripts/windows-tool.sh`; the config is `ci/about.toml`.

- **It is committed**: `sh scripts/notices.sh` writes `assets/notices/THIRD-PARTY-NOTICES.txt` for every program, for the modules of the add-ons together, and for `Backspin Setup.exe`, whose copy stays beside the programs for Apps & Features. The app embeds that file and shows it in Settings, About, Third-party software, so a local ship carries the same list as a release.
- **Drift**: the `notices` job runs `sh scripts/notices.sh --check`. Run it locally too when a change touches a lock, a manifest or one of the script's inputs; a stale file fails with "run sh scripts/notices.sh". After `cargo update` or a new dependency, run it and commit the file with the lock.
- **What it reads**: cargo-about searches every file of a crate for license texts. `ci/about.toml` names the license files of Microsoft's large bindings with their checksums, so it does not read their sources. Another text under those names makes it read the crate again.
- It lists only what links on the shipped targets, per program under its name, and a crate under a license outside `accepted` stops the build. MPL-2.0 (symphonia among them) asks to say where the source is: each entry names its repository. The workspace's own crates are `publish = false` and so not listed (`[private] ignore`).
- The script appends what no crate brings: the Inter font's OFL text, the licenses of the NVENC, AMF and VPL headers the bindings were written from and the AnalogSense SDK's MIT notice, each with the programs that hold it.
- The Rust standard library and the statically linked Microsoft C runtime are named by hand in the file's preamble.

## Limits

- The programs are not signed. Windows SmartScreen warns on a file that came through a browser. A signature of the setup would have to be made after its payload is appended: the payload lies past the end of the PE image, and `bsp_setup::payload` finds it by the file's last 24 bytes, which an appended signature would move.
- The GitLab pipeline runs no test of the Windows crates; it type-checks them. The tests run on a Windows machine (`scripts/rust-check.sh`), and on GitHub's Windows runner for a pull request and after each push to `main` (GitHub, above).
- The GitLab pipeline has no Windows runner, so nothing starts the cross-built programs before they ship.
