//! Crate-level rules from `cargo metadata` and the member manifests: the dependency direction
//! (RS-DO-03), UI crates only in the app's crates, profiles only in the root manifest
//! (RS-PERF-05), every dependency declared once in `[workspace.dependencies]` (rule `rust`,
//! Dependencies), and the `test-support` feature only for tests (rule `testing`).

use crate::finding::{Finding, Rule};
use crate::items::TEST_FEATURE;
use crate::repo::{Crate, CrateDependency};

/// The crates that are tests' own and stand above what they run: they may turn on `test-support` of
/// a normal dependency, since no program links them. In [`DIRECTION`] other crates name them only as
/// a dev-dependency.
const TESTS_OWN: &[&str] = &["bsp-addon-stage", "bsp-view-walks"];

/// The direction table (.agents/rules/crates.md, Workspace; keep both in step): each member, the
/// workspace crates it may depend on as a normal, build or dev dependency, and the ones it may
/// use only as a dev-dependency. A new member needs a row here before it builds clean; crates
/// are checked the moment they appear under `crates/`. A member may also name itself as a
/// dev-dependency: that only turns on its own `test-support` for its integration tests and
/// crosses to no other crate. A name ending in `*` stands for every crate it starts: `game-*` is
/// each game's integration crate, one row for all of them, and only `bsp-games` may
/// depend on them, so a new game adds no row.
const DIRECTION: &[(&str, &[&str], &[&str])] = &[
    // Layer 0: the add-on contract as plain data, the reading of language files, and the domain
    // model.
    ("backspin-contract", &[], &[]),
    ("backspin-words", &[], &[]),
    ("bsp-i18n", &["backspin-words"], &[]),
    ("bsp-model", &[], &[]),
    // How a program behaves beside a game: the recorder, its workers and the add-on host.
    ("bsp-process", &[], &[]),
    // Layer 1.
    ("bsp-testkit", &["bsp-model"], &[]),
    ("bsp-ring", &["bsp-model"], &["bsp-testkit"]),
    ("bsp-sqlite", &[], &[]),
    (
        "bsp-store",
        &["backspin-contract", "bsp-model", "bsp-integration", "bsp-signed", "bsp-sqlite"],
        &["bsp-testkit"],
    ),
    ("bsp-input", &["backspin-contract", "bsp-model"], &["bsp-testkit"]),
    ("bsp-ipc", &["backspin-contract", "bsp-model"], &["bsp-testkit"]),
    ("bsp-integration", &["backspin-contract", "bsp-model"], &[]),
    // What we sign, and the check of it, for the programs and for the release tool on Linux.
    ("bsp-signed", &["backspin-contract"], &[]),
    // What several add-ons put into one place, merged by their groups: for the app and the tray.
    ("bsp-groups", &["backspin-contract"], &[]),
    // The add-ons' side: the macros and the SDK. An add-on knows `backspin` and nothing else here,
    // so neither may use a crate of the app.
    ("backspin-macros", &["backspin-words"], &[]),
    ("backspin", &["backspin-contract", "backspin-macros", "backspin-words"], &[]),
    // Where everything in an add-on's view stands, whatever paints it.
    ("bsp-view", &["backspin-contract"], &["backspin", "bsp-view-walks"]),
    // What every painter of a view has to hold, played on a screen of its own. No program links it.
    ("bsp-view-walks", &["backspin", "backspin-contract", "bsp-view"], &[]),
    // Layer 2: the games' integrations and their registry.
    ("game-*", &["bsp-model", "bsp-integration"], &[]),
    (
        "bsp-games",
        &["bsp-model", "bsp-integration", "bsp-store", "backspin-contract", "game-*"],
        &["bsp-detect"],
    ),
    // The clip trigger policy, pure: the engine's runs, the match report's replay and the app's
    // split of a long recording decide by it.
    ("bsp-policy", &["bsp-model"], &[]),
    // An add-on's view as a picture, without a window: for an export and for what add-ons make.
    ("bsp-draw", &["backspin-contract", "bsp-view"], &["backspin", "bsp-input", "bsp-model"]),
    // The sandbox around an add-on's module, and the program that compiles a module and ends: the
    // compiler is in no program that stays.
    ("bsp-wasm", &["backspin-contract"], &[]),
    ("bsp-addon-compile", &["backspin-contract", "bsp-wasm"], &[]),
    // Layer 3.
    ("bsp-gpu", &["bsp-model"], &["bsp-testkit"]),
    ("bsp-audio", &["bsp-model"], &["bsp-testkit"]),
    ("bsp-media", &["bsp-model"], &["bsp-testkit"]),
    (
        "bsp-events",
        &["bsp-model", "bsp-integration", "bsp-policy", "bsp-sqlite"],
        &["bsp-testkit", "bsp-games"],
    ),
    ("bsp-detect", &["bsp-model", "bsp-integration"], &["bsp-testkit", "bsp-games"]),
    ("bsp-sdk", &["bsp-model"], &[]),
    // Layer 4.
    ("bsp-capture", &["bsp-model", "bsp-gpu"], &["bsp-testkit", "bsp-games"]),
    // Its GPU tests read their streams back on the encoding adapter's decoder.
    (
        "bsp-encode",
        &["bsp-model", "bsp-gpu", "bsp-sdk"],
        &["bsp-testkit", "bsp-decode", "bsp-media"],
    ),
    // Hardware video decode: the graphics card's decoder through Windows' interface.
    ("bsp-decode", &["bsp-model", "bsp-gpu", "bsp-media"], &["bsp-testkit"]),
    // The targets, the transfer and the streaming source of the storages.
    ("bsp-cloud", &["bsp-model", "bsp-store", "bsp-media"], &["bsp-testkit"]),
    // Layer 5.
    (
        "bsp-engine",
        &[
            "backspin-contract",
            "bsp-draw",
            "bsp-model",
            "bsp-ring",
            "bsp-store",
            "bsp-input",
            "bsp-gpu",
            "bsp-audio",
            "bsp-media",
            "bsp-events",
            "bsp-policy",
            "bsp-capture",
            "bsp-encode",
            "bsp-decode",
            "bsp-detect",
            "bsp-integration",
            "bsp-games",
        ],
        &["bsp-testkit"],
    ),
    // Layer 6: the recorder process (bin backspin-recorder, shipped as Backspin Recorder.exe).
    (
        "bsp-recorder",
        &[
            "backspin-contract",
            "bsp-groups",
            "bsp-model",
            "bsp-store",
            "bsp-ipc",
            "bsp-integration",
            "bsp-games",
            "bsp-engine",
            "bsp-input",
            "bsp-process",
        ],
        // Its tests play the whole line: a real host, a real module, a real video.
        &["bsp-testkit", "bsp-cloud", "bsp-host", "bsp-media", "bsp-studio", "bsp-wasm"],
    ),
    // Layers 7 to 9: the UI crates.
    // The app's window, and an app without one for the tests.
    ("ui-shell", &["bsp-gpu", "bsp-model"], &[]),
    // The theme without a window: what the widgets and an add-on's view stand on.
    // `ui-shell` only for its tests' support, whose pictures the window's painter draws.
    ("ui-theme", &["bsp-model", "ui-shell"], &[]),
    ("ui-base", &["bsp-model", "bsp-store", "ui-theme"], &[]),
    ("ui-widgets", &["bsp-model", "bsp-store", "ui-theme"], &[]),
    // What add-ons make of clips, through the recorder's export worker.
    (
        "bsp-studio",
        &["backspin-contract", "bsp-draw", "bsp-ipc", "bsp-media", "bsp-model", "bsp-store"],
        &["bsp-testkit"],
    ),
    // The storages of add-ons that keep clips elsewhere; only the add-on host links them (RL019,
    // module `base`).
    (
        "bsp-storage",
        &[
            "backspin-contract",
            "bsp-model",
            "bsp-store",
            "bsp-ipc",
            "bsp-process",
            "bsp-cloud",
            "bsp-media",
            "bsp-decode",
        ],
        &["bsp-testkit"],
    ),
    // The add-on host (bin backspin-host, shipped as Backspin Host.exe): the one program that runs
    // add-ons. No crate of the recorder or the app may link it (RL019, module `base`).
    (
        "bsp-host",
        &[
            "backspin-contract",
            "bsp-cloud",
            "bsp-events",
            "bsp-games",
            "bsp-input",
            "bsp-ipc",
            "bsp-model",
            "bsp-process",
            "bsp-signed",
            "bsp-storage",
            "bsp-store",
            "bsp-studio",
            "bsp-wasm",
        ],
        &["bsp-media", "bsp-testkit"],
    ),
    // What an add-on shows, drawn with the app's own widgets.
    (
        "ui-view",
        &["backspin-contract", "bsp-draw", "bsp-groups", "bsp-view", "ui-theme", "ui-widgets"],
        &["backspin", "bsp-model", "bsp-view-walks"],
    ),
    // An add-on at work inside a test of the app, with the host's own hand on clips and files. No
    // program links it.
    (
        "bsp-addon-stage",
        // bsp-cloud: the keys the host keeps (KeyStore), in memory here.
        &["backspin", "backspin-contract", "bsp-cloud", "bsp-host", "bsp-store", "ui-view"],
        &["bsp-ipc", "bsp-media", "bsp-model", "bsp-storage", "bsp-wasm", "ui-theme", "ui-widgets"],
    ),
    (
        "ui-player",
        // `bsp-gpu` for the texture a decoded picture lies in, `ui-shell` for the film that shows it.
        &["bsp-gpu", "bsp-model", "bsp-media", "bsp-decode", "ui-shell", "ui-theme", "ui-base"],
        &["bsp-testkit"],
    ),
    // How the user moves and sizes a layer on the player's picture: no player, no store.
    (
        "ui-overlay",
        &[
            "backspin-contract",
            "bsp-model",
            "bsp-input",
            "ui-theme",
            "ui-base",
            "ui-view",
            "ui-widgets",
        ],
        &["bsp-addon-stage", "bsp-draw", "bsp-store"],
    ),
    (
        "ui-library",
        &[
            "backspin-contract",
            "bsp-groups",
            "ui-view",
            "bsp-model",
            "bsp-store",
            "bsp-ipc",
            "bsp-media",
            "bsp-decode",
            "ui-theme",
            "ui-base",
            "ui-widgets",
            "ui-player",
        ],
        &["backspin", "bsp-addon-stage", "bsp-testkit"],
    ),
    (
        "ui-editor",
        &[
            "backspin-contract",
            "ui-view",
            "bsp-model",
            "bsp-store",
            "bsp-input",
            "bsp-media",
            "ui-theme",
            "ui-base",
            "ui-widgets",
            "ui-overlay",
            "ui-player",
        ],
        &["bsp-addon-stage", "bsp-testkit"],
    ),
    (
        "ui-settings",
        &[
            "backspin-contract",
            "bsp-model",
            "bsp-store",
            "bsp-ipc",
            "bsp-integration",
            "bsp-games",
            "bsp-input",
            "ui-view",
            "ui-theme",
            "ui-base",
            "ui-widgets",
            "ui-overlay",
        ],
        &["backspin-contract", "bsp-addon-stage", "bsp-testkit"],
    ),
    // Layer 10: the app (bin backspin, shipped as Backspin.exe), on every ui-* crate.
    (
        "bsp-app",
        &[
            "bsp-model",
            "bsp-games",
            "bsp-policy",
            "bsp-store",
            "bsp-ipc",
            "bsp-media",
            "bsp-decode",
            "backspin-contract",
            "bsp-draw",
            "bsp-groups",
            "bsp-input",
            "ui-theme",
            "ui-base",
            "ui-shell",
            "ui-widgets",
            "ui-view",
            "ui-overlay",
            "ui-player",
            "ui-library",
            "ui-editor",
            "ui-settings",
        ],
        &["bsp-addon-stage", "bsp-testkit"],
    ),
    // The setup (bin backspin-setup, shipped as Backspin Setup.exe): its own
    // window on the app's theme and widgets; it links no program it installs.
    (
        "bsp-setup",
        &["backspin-contract", "bsp-model", "bsp-store", "ui-theme", "ui-widgets"],
        &["bsp-signed"],
    ),
    ("repo-lint", &[], &[]),
    // Brings an add-on out alone, on the pipeline's Linux runner.
    ("addon-release", &["backspin-contract", "bsp-signed"], &[]),
    ("detect-eval", &["bsp-model", "bsp-detect", "bsp-games", "bsp-integration"], &[]),
    ("render-icon", &[], &[]),
    // The anti-cheat proof: the product's reads through bsp-capture, run against the
    // pattern window in its ignored test.
    ("ac-proof", &["bsp-capture"], &["bsp-model", "bsp-testkit"]),
    // The add-on author's command (`cargo backspin`), and the two that draw an invented library.
    (
        "backspin-tool",
        &[
            "backspin",
            "backspin-contract",
            "backspin-words",
            "bsp-groups",
            "bsp-integration",
            "bsp-ipc",
            "bsp-model",
            "bsp-store",
            "bsp-view",
            "bsp-wasm",
            "ui-theme",
            "ui-view",
            "ui-widgets",
        ],
        &[],
    ),
    (
        "demo-library",
        &["backspin", "backspin-contract", "bsp-input", "bsp-model", "bsp-store"],
        &[],
    ),
    ("sample-clips", &["bsp-engine", "bsp-model"], &[]),
];

/// The words of every crate that shows any: layer 0 below the whole table, so no row names it. It
/// uses only `backspin-words`, which add-ons read their words with too.
const WORDS_CRATE: &str = "bsp-i18n";

/// The workspace crates a member may depend on: any kind, and dev-only.
type Allowed = (&'static [&'static str], &'static [&'static str]);

/// The workspace crates `name` may depend on, or `None` when it has no row.
fn allowed_dependencies(name: &str) -> Option<Allowed> {
    DIRECTION.iter().find(|(row, _, _)| names(row, name)).map(|&(_, normal, dev)| (normal, dev))
}

/// Whether the table's `pattern` names the crate `name`: itself, or with a trailing `*` every
/// crate it starts (module doc of [`DIRECTION`]).
fn names(pattern: &str, name: &str) -> bool {
    pattern.strip_suffix('*').map_or(pattern == name, |prefix| name.starts_with(prefix))
}

/// UI crates; only the app's crates may depend on them, so the recorder and the domain crates
/// stay testable without a window.
const UI_CRATES: &[&str] = &["egui", "eframe", "egui_extras", "egui_kittest", "epaint", "resvg"];
/// The window crate: the app's window. A crate that draws without a window of its own may not
/// depend on it ([`is_windowless`]).
const WINDOW_CRATE: &str = "eframe";

/// The UI owners without a window: the theme and the widgets.
fn is_windowless(name: &str) -> bool {
    matches!(name, "ui-theme" | "ui-widgets")
}

/// The app's crates: the `bsp-app` bin and the `ui-*` crates below it, plus `bsp-setup`, the setup
/// with its own window, and two tools: `render-icon` draws the app icon (a UI asset; it ships
/// nothing and links into no binary), `backspin-tool` shows an add-on's view to its author.
fn is_ui_owner(name: &str) -> bool {
    matches!(name, "bsp-app" | "bsp-setup" | "render-icon" | "backspin-tool")
        || name.starts_with("ui-")
}

/// `bsp-draw` draws covers and layers into a video without a window: it reads the app's icons,
/// which are SVG, and none of the other UI crates. The tests of `bsp-addon-stage` click through the
/// storages' pages as the app draws them; its library, which other crates' tests link, does not.
fn may_use(krate: &str, dependency: &CrateDependency) -> bool {
    is_ui_owner(krate)
        || (krate == "bsp-draw" && dependency.name == "resvg")
        || (krate == "bsp-addon-stage" && dependency.dev_only)
}

pub fn check_crates(crates: &[Crate]) -> Vec<Finding> {
    let members: Vec<&str> = crates.iter().map(|c| c.name.as_str()).collect();
    let mut findings = Vec::new();
    for krate in crates {
        let manifest = format!("{}/Cargo.toml", krate.dir);
        let Some((normal, dev)) = allowed_dependencies(&krate.name) else {
            findings.push(Finding::file(
                Rule::CrateDirection,
                &manifest,
                format!(
                    "crate {} has no row in the dependency direction table (tools/repo-lint/src/manifest.rs); \
                     add it with the workspace crates it may use (.agents/rules/crates.md, Workspace)",
                    krate.name
                ),
            ));
            continue;
        };
        for dependency in &krate.dependencies {
            let name = dependency.name.as_str();
            let listed = |list: &[&str]| list.iter().any(|pattern| names(pattern, name));
            let allowed =
                listed(normal) || (dependency.dev_only && (listed(dev) || name == krate.name));
            if members.contains(&name) && name != WORDS_CRATE && !allowed {
                findings.push(Finding::file(
                    Rule::CrateDirection,
                    &manifest,
                    format!(
                        "{} depends on {name}; {}. Move the shared item down to a crate both may \
                         use: bsp-model for domain types, ui-theme or ui-base for UI code (RS-DO-03)",
                        krate.name,
                        allowed_text(normal, dev)
                    ),
                ));
            }
            if UI_CRATES.contains(&name) && !may_use(&krate.name, dependency) {
                findings.push(Finding::file(
                    Rule::UiDependency,
                    &manifest,
                    format!(
                        "{} depends on the UI crate {name}; only bsp-app and the ui-* crates may (RS-DO-03)",
                        krate.name
                    ),
                ));
            }
            if name == WINDOW_CRATE && is_windowless(&krate.name) {
                findings.push(Finding::file(
                    Rule::UiDependency,
                    &manifest,
                    format!(
                        "{} depends on {WINDOW_CRATE}; it draws without a window of its own (the \
                         theme and the widgets). Use \
                         egui and ui-theme; the window code stays in ui-base",
                        krate.name
                    ),
                ));
            }
        }
    }
    findings
}

/// Crate manifests under `crates/` that are not workspace members: cargo would not check them,
/// and neither would the direction table.
pub fn check_membership(manifests: &[String], crates: &[Crate]) -> Vec<Finding> {
    manifests
        .iter()
        .filter(|manifest| {
            !crates.iter().any(|krate| format!("{}/Cargo.toml", krate.dir) == **manifest)
        })
        .map(|manifest| {
            Finding::file(
                Rule::CrateDirection,
                manifest,
                "this crate is not a workspace member: add \"crates/*\" to [workspace] members in \
                 the root Cargo.toml (.agents/rules/crates.md, Workspace)"
                    .to_owned(),
            )
        })
        .collect()
}

fn allowed_text(normal: &[&str], dev: &[&str]) -> String {
    let normal = if normal.is_empty() {
        "it may use no workspace crate".to_owned()
    } else {
        format!("it may use {}", normal.join(", "))
    };
    if dev.is_empty() {
        normal
    } else {
        format!("{normal}, and {} only as a dev-dependency", dev.join(", "))
    }
}

/// Profile tables, dependencies that bypass `[workspace.dependencies]`, and the test feature in a
/// shipped dependency, in a member manifest.
pub fn check_member_manifest(path: &str, text: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("[profile") {
            findings.push(Finding::at(
                Rule::MemberProfile,
                path,
                index + 1,
                "Cargo ignores profiles outside the root manifest: move it to the root Cargo.toml (RS-PERF-05)".to_owned(),
            ));
        }
    }
    for dependency in dependencies(text).into_iter().filter(|d| !d.inherits) {
        findings.push(Finding::at(
            Rule::WorkspaceDependency,
            path,
            dependency.line,
            format!(
                "{} is declared here; declare it once in [workspace.dependencies] of the root Cargo.toml \
                 and use `{}.workspace = true` (rule rust, Dependencies)",
                dependency.name, dependency.name
            ),
        ));
    }
    let is_tests_own = TESTS_OWN.iter().any(|name| path == format!("crates/{name}/Cargo.toml"));
    let shipped = if is_tests_own { Vec::new() } else { test_feature_lines(text) };
    for line in shipped {
        findings.push(Finding::at(
            Rule::TestSupportFeature,
            path,
            line,
            format!(
                "a shipped dependency turns on `{TEST_FEATURE}`, which links test fakes into the \
                 app; enable it under [dev-dependencies] or forward it from [features] (rule testing)"
            ),
        ));
    }
    findings
}

/// Lines that turn on a dependency's `test-support` feature outside `[dev-dependencies]`: in a
/// normal or build dependency table, per target or dotted. A `[features]` list may forward the
/// feature (`test-support = ["bsp-model/test-support"]`), since a feature only adds test items.
fn test_feature_lines(text: &str) -> Vec<usize> {
    let quoted = format!("\"{TEST_FEATURE}\"");
    let mut in_shipped_table = false;
    let mut lines = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.split(" #").next().unwrap_or_default().trim();
        if line.starts_with('[') {
            let header = line.trim_matches(|c| c == '[' || c == ']');
            let lists_dependencies =
                header.ends_with("dependencies") || header.contains("dependencies.");
            in_shipped_table = lists_dependencies && !header.contains("dev-dependencies");
            continue;
        }
        if in_shipped_table && line.contains(&quoted) {
            lines.push(index + 1);
        }
    }
    lines
}

#[derive(Debug, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub line: usize,
    /// Declared with `workspace = true`.
    pub inherits: bool,
}

/// The dependencies of a member manifest, from every `[*dependencies]` table (normal, dev, build,
/// per target) and every `[dependencies.<name>]` table. Not a TOML parser: it follows the layout
/// Cargo manifests use (one key per line, values that may span lines).
pub fn dependencies(text: &str) -> Vec<Dependency> {
    let mut out: Vec<Dependency> = Vec::new();
    let mut in_table = false;
    let mut in_dotted = false;
    let mut open: Option<(String, usize, String)> = None;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.split(" #").next().unwrap_or_default().trim();
        if let Some((name, start, mut value)) = open.take() {
            value.push_str(line);
            finish_or_keep(&mut out, &mut open, name, start, value);
            continue;
        }
        if line.starts_with('[') {
            let header = line.trim_matches(|c| c == '[' || c == ']');
            in_table = header.ends_with("dependencies") && !header.starts_with("workspace");
            let dotted =
                header.rsplit_once("dependencies.").filter(|_| !header.starts_with("workspace"));
            in_dotted = dotted.is_some();
            if let Some((_, name)) = dotted {
                out.push(Dependency { name: name.to_owned(), line: index + 1, inherits: false });
            }
            continue;
        }
        if in_dotted
            && line.replace(' ', "") == "workspace=true"
            && let Some(last) = out.last_mut()
        {
            last.inherits = true;
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_table) else {
            continue;
        };
        finish_or_keep(
            &mut out,
            &mut open,
            key.trim().to_owned(),
            index + 1,
            value.trim().to_owned(),
        );
    }
    out
}

fn finish_or_keep(
    out: &mut Vec<Dependency>,
    open: &mut Option<(String, usize, String)>,
    key: String,
    line: usize,
    value: String,
) {
    if nesting(&value) > 0 {
        *open = Some((key, line, value));
        return;
    }
    let (name, inherits) = match key.strip_suffix(".workspace") {
        Some(name) => (name.to_owned(), value == "true"),
        None => (key, value.replace(' ', "").contains("workspace=true")),
    };
    out.push(Dependency { name, line, inherits });
}

/// How many `{`/`[` of a TOML value are still open at its end.
pub fn nesting(value: &str) -> i32 {
    value.chars().fold(0i32, |depth, c| match c {
        '{' | '[' => depth + 1,
        '}' | ']' => depth - 1,
        _ => depth,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dependencies_from_every_kind_of_table() {
        let manifest = "[package]\nname = \"x\"\n\n[dependencies]\nserde.workspace = true\n\
            arboard = { version = \"3.7\", default-features = false }\n\
            windows-sys = { workspace = true, features = [\n    \"A\",\n] }\n\
            [target.'cfg(windows)'.build-dependencies]\nwinresource = \"0.1\"\n\
            [dev-dependencies.wiremock]\nworkspace = true\n\
            [package.metadata.bundle]\nname = \"Backspin\"\n";
        let summary: Vec<(String, usize, bool)> =
            dependencies(manifest).into_iter().map(|d| (d.name, d.line, d.inherits)).collect();
        assert_eq!(
            summary,
            [
                ("serde".to_owned(), 5, true),
                ("arboard".to_owned(), 6, false),
                ("windows-sys".to_owned(), 7, true),
                ("winresource".to_owned(), 11, false),
                ("wiremock".to_owned(), 12, true),
            ]
        );
    }

    #[test]
    fn workspace_table_and_package_keys_are_not_dependencies() {
        let root = "[workspace.dependencies]\nserde = \"1\"\n[package]\nversion = \"1\"\n";
        assert_eq!(dependencies(root), []);
    }

    fn krate(name: &str, dependencies: &[(&str, bool)]) -> Crate {
        Crate {
            name: name.to_owned(),
            dir: format!("crates/{name}"),
            dependencies: dependencies
                .iter()
                .map(|&(dependency, dev_only)| CrateDependency::new(dependency, dev_only))
                .collect(),
            roots: Vec::new(),
        }
    }

    fn found(crates: &[Crate]) -> Vec<(Rule, String)> {
        check_crates(crates).into_iter().map(|f| (f.rule, f.path)).collect()
    }

    #[test]
    fn the_test_kit_is_allowed_only_as_a_dev_dependency() {
        let crates = [
            krate("bsp-model", &[]),
            krate("bsp-testkit", &[("bsp-model", false)]),
            krate("bsp-ring", &[("bsp-model", false), ("bsp-testkit", true)]),
            krate("bsp-store", &[("bsp-model", false), ("bsp-testkit", false)]),
            krate("ui-base", &[("bsp-model", false), ("bsp-testkit", true)]),
        ];
        assert_eq!(
            found(&crates),
            [
                (Rule::CrateDirection, "crates/bsp-store/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/ui-base/Cargo.toml".to_owned()),
            ]
        );
    }

    /// The widgets and the theme stay off the window crate.
    #[test]
    fn the_theme_and_the_widgets_never_depend_on_the_window_crate() {
        let crates = [
            krate("bsp-model", &[]),
            krate("bsp-store", &[("bsp-model", false)]),
            krate("ui-theme", &[("bsp-model", false), ("ui-base", false)]),
            krate("ui-base", &[("bsp-model", false), ("ui-theme", false)]),
            krate("ui-widgets", &[("ui-theme", false), ("ui-base", false)]),
        ];
        assert_eq!(
            found(&crates),
            [
                (Rule::CrateDirection, "crates/ui-theme/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/ui-widgets/Cargo.toml".to_owned()),
            ]
        );
    }

    /// Only the add-on host may depend on the storages: neither the app nor a UI crate does.
    #[test]
    fn the_app_never_depends_on_the_storages() {
        let crates = [
            krate("bsp-storage", &[("bsp-cloud", false)]),
            krate("bsp-app", &[("backspin-contract", false), ("bsp-storage", false)]),
            krate("ui-settings", &[("bsp-storage", true)]),
            krate("backspin-contract", &[]),
            krate("bsp-cloud", &[]),
        ];
        assert_eq!(
            found(&crates),
            [
                (Rule::CrateDirection, "crates/bsp-app/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/ui-settings/Cargo.toml".to_owned()),
            ]
        );
    }

    #[test]
    fn a_crate_may_name_itself_only_as_a_dev_dependency() {
        let crates = [
            krate("bsp-model", &[]),
            krate("bsp-media", &[("bsp-model", false), ("bsp-media", true)]),
            krate("bsp-store", &[("bsp-model", false), ("bsp-store", false)]),
        ];
        let normal_self = (Rule::CrateDirection, "crates/bsp-store/Cargo.toml".to_owned());
        assert_eq!(found(&crates), [normal_self], "the dev-only self edge of bsp-media passes");
    }

    #[test]
    fn upward_and_sideways_edges_and_ui_crates_outside_the_app_are_refused() {
        let crates = [
            krate("bsp-model", &[("egui", false)]),
            krate("bsp-gpu", &[("bsp-model", false)]),
            krate(
                "bsp-capture",
                &[("bsp-model", false), ("bsp-gpu", false), ("bsp-encode", false)],
            ),
            krate("bsp-encode", &[("bsp-gpu", false)]),
            krate("bsp-recorder", &[("bsp-engine", false), ("bsp-media", false)]),
            krate("bsp-engine", &[("bsp-capture", false), ("bsp-encode", false)]),
            krate("bsp-media", &[("bsp-model", false)]),
            krate("ui-player", &[("bsp-media", false), ("egui", false), ("eframe", false)]),
            krate("bsp-app", &[("ui-player", false), ("egui_kittest", true)]),
            krate("repo-lint", &[("bsp-model", false)]),
            krate("render-icon", &[("resvg", false)]),
            krate("backspin-tool", &[("egui", false), ("egui_kittest", false)]),
            krate("bsp-draw", &[("resvg", false), ("egui", false)]),
            krate("bsp-addon-stage", &[("egui", false), ("egui_kittest", true)]),
        ];
        assert_eq!(
            found(&crates),
            [
                (Rule::UiDependency, "crates/bsp-model/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/bsp-capture/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/bsp-recorder/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/repo-lint/Cargo.toml".to_owned()),
                (Rule::UiDependency, "crates/bsp-draw/Cargo.toml".to_owned()),
                (Rule::UiDependency, "crates/bsp-addon-stage/Cargo.toml".to_owned()),
            ]
        );
    }

    /// What an add-on's view is and where it stands knows no framework: any painter can stand on it.
    #[test]
    fn a_views_core_its_contract_and_the_sdk_know_no_ui_crate() {
        for name in ["bsp-view", "backspin-contract", "backspin"] {
            let manifest = format!("crates/{name}/Cargo.toml");
            let uses = |own: &str| found(&[krate(name, &[(own, false)]), krate("ui-theme", &[])]);
            for own in ["egui", "epaint", "eframe", "resvg"] {
                assert_eq!(uses(own), [(Rule::UiDependency, manifest.clone())], "{name}: {own}");
            }
            assert_eq!(uses("ui-theme"), [(Rule::CrateDirection, manifest)], "{name}");
        }
    }

    /// One row holds every game crate, a new game needs none, and only the registry
    /// links a game; a game links no other game and none of the machinery.
    #[test]
    fn every_game_crate_shares_one_row_and_only_the_registry_depends_on_one() {
        let game = |name| krate(name, &[("bsp-model", false), ("bsp-integration", false)]);
        let crates = [
            game("game-cs2"),
            game("game-new-one"),
            krate("game-dota2", &[("bsp-integration", false), ("bsp-events", false)]),
            krate("game-league", &[("bsp-integration", false), ("game-cs2", false)]),
            krate("bsp-events", &[("bsp-model", false), ("bsp-integration", false)]),
            krate(
                "bsp-games",
                &[("game-cs2", false), ("game-new-one", false), ("bsp-detect", true)],
            ),
            krate("bsp-engine", &[("bsp-games", false), ("game-cs2", false)]),
            krate("ui-settings", &[("bsp-games", false), ("bsp-integration", false)]),
        ];
        assert_eq!(
            found(&crates),
            [
                (Rule::CrateDirection, "crates/game-dota2/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/game-league/Cargo.toml".to_owned()),
                (Rule::CrateDirection, "crates/bsp-engine/Cargo.toml".to_owned()),
            ]
        );
        assert!(allowed_dependencies("gamey").is_none(), "the prefix is the dash too");
    }

    #[test]
    fn a_crate_folder_outside_the_members_is_named() {
        let manifests =
            ["crates/bsp-model/Cargo.toml".to_owned(), "crates/bsp-ring/Cargo.toml".to_owned()];
        let findings = check_membership(&manifests, &[krate("bsp-model", &[])]);
        let paths: Vec<&str> = findings.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["crates/bsp-ring/Cargo.toml"]);
    }

    #[test]
    fn a_crate_without_a_row_is_named() {
        assert_eq!(
            found(&[krate("bsp-overlay", &[])]),
            [(Rule::CrateDirection, "crates/bsp-overlay/Cargo.toml".to_owned())]
        );
    }

    #[test]
    fn test_support_is_enabled_only_for_tests() {
        let manifest = "[features]\ntest-support = [\"bsp-model/test-support\", \"dep:bsp-testkit\"]\n\
            [dependencies]\nbsp-model.workspace = true\n\
            bsp-store = { workspace = true, features = [\"test-support\"] } # wrong\n\
            [target.'cfg(windows)'.dependencies.bsp-gpu]\nworkspace = true\nfeatures = [\"test-support\"]\n\
            [dev-dependencies]\nbsp-model = { workspace = true, features = [\"test-support\"] }\n\
            [target.'cfg(windows)'.dev-dependencies]\nbsp-gpu = { workspace = true, features = [\"test-support\"] }\n";
        assert_eq!(test_feature_lines(manifest), [5, 8]);
        let found = |path: &str| {
            let all = check_member_manifest(path, manifest);
            all.iter().filter(|finding| finding.rule == Rule::TestSupportFeature).count()
        };
        assert_eq!(found("crates/bsp-app/Cargo.toml"), 2);
        assert_eq!(found("crates/bsp-addon-stage/Cargo.toml"), 0, "no program links it");
        let links = DIRECTION.iter().flat_map(|(_, normal, _)| *normal);
        assert_eq!(links.filter(|name| TESTS_OWN.contains(name)).count(), 0);
    }
}
