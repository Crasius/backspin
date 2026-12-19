//! The base: `Backspin.exe` and `Backspin Recorder.exe`, the members [`BASE_ROOTS`],
//! and everything they link. Two rules keep add-on code out of it; both read what the base links
//! (module `links`):
//!
//! - **RL019 base-links.** No package in the closure is the add-on kit, an add-on's program
//!   (`addon-*`), a web view ([`WEB_VIEWS`]) or a script or bytecode engine ([`ENGINES`]): the
//!   base runs only code it shipped, and add-on code runs in the add-on's own program. A network
//!   client is no finding: any crate may link one (RL017, which banned that, is retired).
//! - **RL018 library-loading.** The base loads a driver's library from System32 by a literal
//!   name, or Intel's VPL runtime from its Driver Store folder, and nothing by a name or folder it
//!   chose otherwise; it loads no add-on code. A library-loading crate ([`LOADER_CRATES`]) is in
//!   the closure only through a crate of [`LOADER_USERS`], each with its reason. In the code of
//!   the base's members ([`check_sources`]) the loader calls ([`LOADER_CALLS`]) appear only in the
//!   files of [`SYSTEM_LOADERS`] and [`DRIVER_STORE_LOADERS`]. In a system loader every
//!   `LoadLibraryEx*` call names `LOAD_LIBRARY_SEARCH_SYSTEM32`: never a library from beside the
//!   executable, the add-ons folder or the `PATH`. A Driver Store loader makes exactly one
//!   `LoadLibraryExW` call, whose arguments name the vetted path type ([`DRIVER_STORE_PATH`]) and
//!   both [`DRIVER_STORE_FLAGS`], and names none of [`DRIVER_STORE_BANNED`], the ways to a folder
//!   the executable's place, the working directory or the environment chooses.
//!
//! Neither rule is waivable: the lists are the registry, and a change to them is a reviewed
//! change of its own.

use super::links::{Linked, Links};
use crate::finding::{Finding, Rule};
use crate::items::Token;
use crate::repo::Crate;
use crate::tree::Source;

/// The members whose binaries are the base: the app and the recorder.
pub const BASE_ROOTS: &[&str] = &["bsp-app", "bsp-recorder"];
/// The add-on kit: what an add-on's program links, never the base.
pub const ADDON_KIT: &str = "bsp-addon-kit";
/// The prefix of every add-on's program crate.
pub const ADDON_PREFIX: &str = "addon-";
/// Web view crates.
pub const WEB_VIEWS: &[&str] =
    &["wry", "webview2-com", "webview2-com-sys", "webview2", "web-view", "cef", "tauri"];
/// Script and bytecode engines: what would run code the base did not ship.
pub const ENGINES: &[&str] = &[
    "rquickjs",
    "rquickjs-core",
    "rquickjs-sys",
    "quickjs-rs",
    "boa_engine",
    "deno_core",
    "v8",
    "mlua",
    "rlua",
    "rhai",
    "pyo3",
    "wasmtime",
    "wasmer",
    "wasmi",
];
/// Crates whose job is to load a library at run time.
pub const LOADER_CRATES: &[&str] = &["libloading", "dlopen", "dlopen2", "sharedlib", "dlib"];
/// The crates that may bring a library loader into the base, each with why.
pub const LOADER_USERS: &[(&str, &str)] = &[(
    "glutin",
    "eframe's OpenGL context: it loads the system's opengl32.dll and the driver's WGL entry \
     points, never a library of ours",
)];
/// Calls and crate paths that load a library or look up a function in one.
pub const LOADER_CALLS: &[&str] = &[
    "LoadLibraryA",
    "LoadLibraryW",
    "LoadLibraryExA",
    "LoadLibraryExW",
    "LoadPackagedLibrary",
    "LdrLoadDll",
    "GetProcAddress",
    "libloading",
];
/// The loader calls a [`SYSTEM_LOADERS`] file may make, each `LoadLibraryEx*` call with
/// [`SYSTEM32`].
const SYSTEM_CALLS: &[&str] = &["LoadLibraryExA", "LoadLibraryExW", "GetProcAddress"];
/// The flag that keeps a load in System32.
pub const SYSTEM32: &str = "LOAD_LIBRARY_SEARCH_SYSTEM32";
/// The base's files that load a driver's library from System32, each with why.
pub const SYSTEM_LOADERS: &[(&str, &str)] = &[
    (
        "crates/bsp-encode/src/platform/nvenc/library.rs",
        "NVIDIA's encoder, nvEncodeAPI64.dll, which the driver installs in System32",
    ),
    (
        "crates/bsp-sdk/src/platform/amf/library.rs",
        "AMD's encoder runtime, amfrt64.dll, which the driver installs in System32",
    ),
    (
        "crates/bsp-decode/src/platform/nvdec/library.rs",
        "NVIDIA's decoder, nvcuda.dll and nvcuvid.dll, which the driver installs in System32",
    ),
];
/// The loader calls a [`DRIVER_STORE_LOADERS`] file may make.
const DRIVER_STORE_CALLS: &[&str] = &["LoadLibraryExW", "GetProcAddress"];
/// The type whose value is the only path a Driver Store load takes: a full path its constructor
/// vetted to lie under `%SystemRoot%\System32\DriverStore\FileRepository\`.
pub const DRIVER_STORE_PATH: &str = "DriverStorePath";
/// The flags a Driver Store load names: the runtime's own folder for its dependencies and
/// System32 for the system's.
pub const DRIVER_STORE_FLAGS: &[&str] = &["LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR", SYSTEM32];
/// Names a Driver Store loader never uses: each leads to a folder the executable's place, the
/// working directory or the environment chooses.
pub const DRIVER_STORE_BANNED: &[&str] = &[
    "current_exe",
    "current_dir",
    "GetModuleFileNameW",
    "GetCurrentDirectoryW",
    "SearchPathW",
    "SetDllDirectoryW",
    "AddDllDirectory",
    "var",
    "var_os",
];
/// The base's files that load a vendor runtime from the adapter's Driver Store folder, each with
/// why.
pub const DRIVER_STORE_LOADERS: &[(&str, &str)] = &[(
    "crates/bsp-sdk/src/platform/vpl/library.rs",
    "Intel's VPL runtime, libmfx64-gen.dll, which the driver installs in its Driver Store folder \
     and names in the adapter's DriverStorePathForVPL value, not in System32",
)];

/// Why the base may not link a package, or `None` when it may.
fn refused(linked: &Linked) -> Option<String> {
    let name = linked.name.as_str();
    if name == ADDON_KIT {
        Some(format!("{name} is the add-on kit, which only an add-on's program links"))
    } else if name.starts_with(ADDON_PREFIX) {
        Some(format!("{name} is an add-on's program"))
    } else if WEB_VIEWS.contains(&name) {
        Some(format!("{name} is a web view"))
    } else if ENGINES.contains(&name) {
        Some(format!("{name} is a script or bytecode engine"))
    } else {
        None
    }
}

/// The manifest a finding about `root` points at.
fn manifest_of<'a>(crates: &'a [Crate], root: &str) -> Option<&'a Crate> {
    crates.iter().find(|krate| krate.name == root)
}

/// RL019's and RL018's findings on what the base binaries link.
pub fn check_links(crates: &[Crate], links: &Links) -> Vec<Finding> {
    let mut findings = Vec::new();
    for root in BASE_ROOTS {
        let Some(krate) = manifest_of(crates, root) else { continue };
        let manifest = format!("{}/Cargo.toml", krate.dir);
        for linked in links.linked_by(root) {
            let chain = linked.chain.join(" -> ");
            if let Some(why) = refused(&linked) {
                findings.push(Finding::file(
                    Rule::BaseLinks,
                    &manifest,
                    format!(
                        "{root} links {chain}; {why}. The base links no web view, script engine or \
                         add-on code: the feature goes into an add-on's program \
                         (crates/addon-<id>), which the base starts and never links (rule desktop, \
                         Processes and rights)"
                    ),
                ));
            }
            let unlisted: Vec<&str> = linked
                .dependents
                .iter()
                .map(String::as_str)
                .filter(|from| !LOADER_USERS.iter().any(|(user, _)| user == from))
                .collect();
            if LOADER_CRATES.contains(&linked.name.as_str()) && !unlisted.is_empty() {
                findings.push(Finding::file(
                    Rule::LibraryLoading,
                    &manifest,
                    format!(
                        "{root} links {chain}; {} loads libraries at run time and comes in through \
                         {}, which is not on the loader list \
                         (tools/repo-lint/src/boundary/base.rs, LOADER_USERS). The base loads no \
                         add-on code: drop the dependency, or list the crate there with why in a \
                         reviewed change",
                        linked.name,
                        unlisted.join(", ")
                    ),
                ));
            }
        }
    }
    findings
}

/// The folders of the workspace members the base binaries link, the roots included.
pub fn member_dirs(crates: &[Crate], links: &Links) -> Vec<String> {
    let mut names: Vec<String> = BASE_ROOTS.iter().map(|root| (*root).to_owned()).collect();
    for root in BASE_ROOTS {
        names.extend(links.linked_by(root).into_iter().map(|linked| linked.name));
    }
    let mut dirs: Vec<String> = crates
        .iter()
        .filter(|krate| names.contains(&krate.name))
        .map(|krate| format!("{}/", krate.dir))
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// RL018 in one file of a base member's folder (`base_dirs` from [`member_dirs`]), shipped and
/// test code alike.
pub fn check_sources(path: &str, source: &Source, base_dirs: &[String]) -> Vec<Finding> {
    if !base_dirs.iter().any(|dir| path.starts_with(dir.as_str())) {
        return Vec::new();
    }
    if DRIVER_STORE_LOADERS.iter().any(|(file, _)| *file == path) {
        return check_driver_store_loader(path, source);
    }
    let system = SYSTEM_LOADERS.iter().any(|(file, _)| *file == path);
    let tokens = &source.tokens;
    let mut findings = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let name = token.text.as_str();
        if !LOADER_CALLS.contains(&name) {
            continue;
        }
        if !system || !SYSTEM_CALLS.contains(&name) {
            findings.push(Finding::at(
                Rule::LibraryLoading,
                path,
                token.line,
                format!(
                    "{name} loads a library or looks up a function in one; the base loads no \
                     add-on code. Only the files of SYSTEM_LOADERS \
                     (tools/repo-lint/src/boundary/base.rs) load a driver's library, with \
                     LoadLibraryExW and {SYSTEM32}, and only those of DRIVER_STORE_LOADERS one \
                     from the Driver Store"
                ),
            ));
            continue;
        }
        let is_call = tokens.get(index + 1).is_some_and(|next| next.text == "(");
        let arguments = tokens.get(index + 1..).map(call_arguments).unwrap_or_default();
        if name.starts_with("LoadLibraryEx")
            && is_call
            && !arguments.iter().any(|argument| argument.text == SYSTEM32)
        {
            findings.push(Finding::at(
                Rule::LibraryLoading,
                path,
                token.line,
                format!(
                    "{name} without {SYSTEM32} searches beside the executable and the PATH; a \
                     driver's library loads from System32 only"
                ),
            ));
        }
    }
    findings
}

/// RL018 in a [`DRIVER_STORE_LOADERS`] file: one `LoadLibraryExW` call with the vetted path and
/// both flags, otherwise only `GetProcAddress`, and none of [`DRIVER_STORE_BANNED`].
fn check_driver_store_loader(path: &str, source: &Source) -> Vec<Finding> {
    let tokens = &source.tokens;
    let mut findings = Vec::new();
    let mut loads = 0_usize;
    let mut finding = |line: usize, message: String| {
        findings.push(Finding::at(Rule::LibraryLoading, path, line, message));
    };
    for (index, token) in tokens.iter().enumerate() {
        let name = token.text.as_str();
        if DRIVER_STORE_BANNED.contains(&name) {
            finding(
                token.line,
                format!(
                    "{name} leads to a folder the executable, the working directory or the \
                     environment chooses; a Driver Store loader takes its folder from the \
                     adapter's registry value only"
                ),
            );
            continue;
        }
        if !LOADER_CALLS.contains(&name) {
            continue;
        }
        if !DRIVER_STORE_CALLS.contains(&name) {
            finding(
                token.line,
                format!(
                    "{name} in a Driver Store loader; it loads with one LoadLibraryExW call and \
                     looks up functions with GetProcAddress only"
                ),
            );
            continue;
        }
        let is_call = tokens.get(index + 1).is_some_and(|next| next.text == "(");
        if name != "LoadLibraryExW" || !is_call {
            continue;
        }
        loads += 1;
        if loads > 1 {
            finding(
                token.line,
                "a second LoadLibraryExW call in a Driver Store loader; it loads its one \
                 runtime once"
                    .to_owned(),
            );
            continue;
        }
        let arguments = tokens.get(index + 1..).map(call_arguments).unwrap_or_default();
        let missing: Vec<&str> = std::iter::once(DRIVER_STORE_PATH)
            .chain(DRIVER_STORE_FLAGS.iter().copied())
            .filter(|needed| !arguments.iter().any(|argument| argument.text == *needed))
            .collect();
        if !missing.is_empty() {
            finding(
                token.line,
                format!(
                    "LoadLibraryExW in a Driver Store loader without {}; the load takes the \
                     vetted DriverStorePath with LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR and {SYSTEM32} \
                     only",
                    missing.join(", ")
                ),
            );
        }
    }
    if loads == 0 {
        finding(
            1,
            "a Driver Store loader without its LoadLibraryExW call; load through it or drop the \
             file from DRIVER_STORE_LOADERS (tools/repo-lint/src/boundary/base.rs)"
                .to_owned(),
        );
    }
    findings
}

/// The tokens of a call's parenthesised arguments, when `after` starts with `(`.
fn call_arguments(after: &[Token]) -> &[Token] {
    if after.first().is_none_or(|token| token.text != "(") {
        return &[];
    }
    let mut depth = 0_usize;
    for (index, token) in after.iter().enumerate() {
        match token.text.as_str() {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            return after.get(1..index).unwrap_or_default();
        }
    }
    after.get(1..).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str) -> Crate {
        Crate {
            name: name.to_owned(),
            dir: format!("crates/{name}"),
            dependencies: Vec::new(),
            roots: Vec::new(),
        }
    }

    fn members() -> Vec<Crate> {
        ["bsp-app", "bsp-recorder", "ui-base", "bsp-events", "bsp-addon-kit", "addon-cloud-s3"]
            .into_iter()
            .map(member)
            .collect()
    }

    fn found(links: &Links) -> Vec<(Rule, String)> {
        check_links(&members(), links)
            .into_iter()
            .map(|finding| (finding.rule, finding.path))
            .collect()
    }

    /// Today's shape: the add-on links the cloud crate and its client, the base links a TLS
    /// stack, a hyper server and eframe's loader through glutin. No finding.
    fn todays_graph() -> Vec<(&'static str, &'static [&'static str])> {
        vec![
            ("bsp-app", &["ui-base", "bsp-addon"]),
            ("ui-base", &["eframe"]),
            ("eframe", &["glutin"]),
            ("glutin", &["libloading"]),
            ("libloading", &[]),
            ("bsp-addon", &[]),
            ("bsp-recorder", &["bsp-events"]),
            ("bsp-events", &["rustls", "hyper"]),
            ("rustls", &[]),
            ("hyper", &[]),
            ("addon-cloud-s3", &["bsp-addon-kit", "bsp-cloud"]),
            ("bsp-addon-kit", &["bsp-addon"]),
            ("bsp-cloud", &["ureq"]),
            ("ureq", &[]),
        ]
    }

    #[test]
    fn todays_base_is_clean() {
        assert_eq!(found(&Links::of(&todays_graph())), Vec::new());
    }

    /// `todays_graph` with `from` also linking the package `named`.
    fn with_link(from: &str, named: &'static str) -> Vec<(&'static str, &'static [&'static str])> {
        let mut graph = todays_graph();
        graph.retain(|(name, _)| *name != named);
        graph.push((named, &[]));
        let edges = graph.iter_mut().find(|(name, _)| *name == from).unwrap();
        let mut linked = edges.1.to_vec();
        linked.push(named);
        edges.1 = Vec::leak(linked);
        graph
    }

    #[test]
    fn the_base_linking_add_on_code_a_web_view_or_an_engine_is_named() {
        let app = "crates/bsp-app/Cargo.toml".to_owned();
        let recorder = "crates/bsp-recorder/Cargo.toml".to_owned();
        for (from, named, root) in [
            ("bsp-addon", "bsp-addon-kit", &app),
            ("bsp-events", "addon-share", &recorder),
            ("bsp-addon", "wry", &app),
            ("bsp-events", "rquickjs", &recorder),
            ("ui-base", "wasmtime", &app),
        ] {
            let findings = check_links(&members(), &Links::of(&with_link(from, named)));
            assert_eq!(findings.len(), 1, "{named}: {findings:?}");
            assert_eq!((findings[0].rule, &findings[0].path), (Rule::BaseLinks, root));
            assert!(
                findings[0].message.contains(&format!("-> {named}")),
                "{}",
                findings[0].message
            );
        }
    }

    /// A network client in the base, the recorder included, is no finding.
    #[test]
    fn the_base_may_link_a_network_client() {
        for (from, named) in [
            ("bsp-events", "ureq"),
            ("ui-base", "reqwest"),
            ("bsp-events", "hyper-util"),
            ("bsp-events", "tungstenite"),
            ("ui-base", "bsp-cloud"),
        ] {
            assert_eq!(found(&Links::of(&with_link(from, named))), Vec::new(), "{named}");
        }
    }

    #[test]
    fn a_library_loader_through_a_crate_off_the_list_is_named() {
        let mut graph = todays_graph();
        graph.push(("plugin-host", &["libloading"]));
        let app = graph.iter_mut().find(|(name, _)| *name == "bsp-app").unwrap();
        app.1 = &["ui-base", "bsp-addon", "plugin-host"];
        assert_eq!(
            found(&Links::of(&graph)),
            [(Rule::LibraryLoading, "crates/bsp-app/Cargo.toml".to_owned())]
        );
        let direct = vec![("bsp-recorder", &["libloading"][..]), ("libloading", &[])];
        assert_eq!(
            found(&Links::of(&direct)),
            [(Rule::LibraryLoading, "crates/bsp-recorder/Cargo.toml".to_owned())]
        );
    }

    #[test]
    fn the_base_members_are_the_roots_and_what_they_link() {
        let dirs = member_dirs(&members(), &Links::of(&todays_graph()));
        assert_eq!(
            dirs,
            ["crates/bsp-app/", "crates/bsp-events/", "crates/bsp-recorder/", "crates/ui-base/"]
        );
    }

    fn source_lines(path: &str, text: &str) -> Vec<usize> {
        let dirs = vec![
            "crates/bsp-encode/".to_owned(),
            "crates/bsp-sdk/".to_owned(),
            "crates/bsp-decode/".to_owned(),
            "crates/bsp-app/".to_owned(),
        ];
        check_sources(path, &Source::parse(text.to_owned()), &dirs)
            .into_iter()
            .filter_map(|finding| finding.line)
            .collect()
    }

    const SYSTEM_LOAD: &str = "use windows::Win32::System::LibraryLoader::{\n    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,\n};\n\
        let module = unsafe { LoadLibraryExW(w!(\"nvEncodeAPI64.dll\"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }?;\n\
        let proc = unsafe { GetProcAddress(module, name) };\n";

    #[test]
    fn a_system_loader_may_load_from_system32_only() {
        let file = "crates/bsp-encode/src/platform/nvenc/library.rs";
        assert_eq!(source_lines(file, SYSTEM_LOAD), Vec::<usize>::new());
        let anywhere = "let m = unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_APPLICATION_DIR) };\n\
            let n = unsafe { LoadLibraryW(name) };\n";
        assert_eq!(source_lines(file, anywhere), [1, 2]);
    }

    #[test]
    fn loader_calls_elsewhere_in_the_base_are_named_and_outside_it_are_not() {
        assert_eq!(
            source_lines("crates/bsp-app/src/app/addons/platform.rs", SYSTEM_LOAD),
            [2, 2, 4, 5]
        );
        let crate_path = "let lib = unsafe { libloading::Library::new(path) }?;\n";
        assert_eq!(source_lines("crates/bsp-app/tests/t.rs", crate_path), [1], "tests too");
        assert_eq!(source_lines("crates/addon-x/src/main.rs", SYSTEM_LOAD), Vec::<usize>::new());
        let text = "// LoadLibraryW is named in a comment\nlet s = \"GetProcAddress\";\n";
        assert_eq!(source_lines("crates/bsp-app/src/lib.rs", text), Vec::<usize>::new());
    }

    const DRIVER_STORE: &str = "crates/bsp-sdk/src/platform/vpl/library.rs";
    const DRIVER_STORE_LOAD: &str = "use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW};\n\
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;\n\
        let m = unsafe { LoadLibraryExW(DriverStorePath::as_pcwstr(path), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) }?;\n\
        let f = unsafe { GetProcAddress(m, s!(\"MFXInitialize\")) };\n";

    #[test]
    fn a_driver_store_loader_loads_the_vetted_path_once() {
        assert_eq!(source_lines(DRIVER_STORE, DRIVER_STORE_LOAD), Vec::<usize>::new());
        let second = format!(
            "{DRIVER_STORE_LOAD}let n = unsafe {{ LoadLibraryExW(DriverStorePath::as_pcwstr(other), \
             None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) }};\n"
        );
        assert_eq!(source_lines(DRIVER_STORE, &second), [5], "a planted second load");
        let one_flag =
            DRIVER_STORE_LOAD.replace("None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | ", "None, ");
        assert_eq!(source_lines(DRIVER_STORE, &one_flag), [3], "a missing flag");
        let any_path = DRIVER_STORE_LOAD.replace("DriverStorePath::as_pcwstr(path)", "name");
        assert_eq!(source_lines(DRIVER_STORE, &any_path), [3], "a path not vetted");
        assert_eq!(source_lines(DRIVER_STORE, "let f = 1;\n"), [1], "no load at all");
    }

    #[test]
    fn a_driver_store_loader_names_no_chosen_folder_and_no_other_loader() {
        for banned in DRIVER_STORE_BANNED {
            let text = format!("{DRIVER_STORE_LOAD}let d = std::env::{banned}();\n");
            assert_eq!(source_lines(DRIVER_STORE, &text), [5], "a banned name: {banned}");
        }
        let other = format!("{DRIVER_STORE_LOAD}let n = unsafe {{ LoadLibraryW(name) }};\n");
        assert_eq!(source_lines(DRIVER_STORE, &other), [5]);
        // The same text in another base file: every loader call is a finding.
        assert_eq!(
            source_lines("crates/bsp-sdk/src/platform/vpl/other.rs", DRIVER_STORE_LOAD),
            [1, 1, 3, 4]
        );
    }
}
