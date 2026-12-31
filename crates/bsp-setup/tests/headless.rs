//! End to end through the built program: a copy of `backspin-setup.exe` with a
//! payload of small fixture files appended, as `ci/pack-setup.sh` appends the real one, installs
//! headless into a temp folder with two add-ons, runs again keeping one, updates an install whose
//! add-ons were programs of their own (before Backspin 2) and one after an add-on was uninstalled,
//! then uninstalls from the installed copy, which hands over to a copy in the temp folder
//! (`bsp_setup::handover`). Every step checks the
//! folder and the Uninstall entry under a registry root of the test's own
//! (`BSP_SETUP_REGISTRY_ROOT`) and a Start menu folder of its own (`BSP_SETUP_START_MENU`), so the
//! user's entries are never touched. Nothing it starts opens a window.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use backspin_contract::CONTRACT;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Contribution, Place};
use bsp_setup::host::Host;
use bsp_setup::layout::{RUN_VALUE, SETUP_EXE};
use bsp_setup::payload::tar::Builder;
use bsp_setup::platform::System;
use bsp_setup::registry::Value;
use flate2::Compression;
use flate2::write::GzEncoder;

const BASE: &[(&str, &[u8])] = &[
    ("Backspin.exe", b"the app"),
    ("Backspin Recorder.exe", b"the recorder"),
    ("Backspin Host.exe", b"the host"),
    ("THIRD-PARTY-NOTICES.txt", b"notices"),
];

/// The package `id`: one that keeps clips elsewhere, or another one.
fn manifest(id: &str, is_storage: bool) -> Vec<u8> {
    let place = Contribution::new("storage", Place::Storage, id);
    let contributions = if is_storage { vec![place] } else { Vec::new() };
    let package = Package {
        id: id.to_owned(),
        name: id.to_owned(),
        version: "1.0.0".to_owned(),
        contract: CONTRACT,
        setup: Setup { contributions, ..Setup::default() },
        ..Package::default()
    };
    serde_json::to_vec(&package).expect("a package is JSON")
}

/// The setup program with a payload of the fixtures appended (module doc).
fn setup_with_payload(at: &Path) -> PathBuf {
    let mut tar = Builder::new(Vec::new());
    for (path, body) in BASE {
        tar.append(path, body).expect("a fixture file joins the archive");
    }
    for (id, is_storage) in
        [("alpha", true), ("beta", true), ("network-share", true), ("cs2", false)]
    {
        tar.append(&format!("addons2/{id}/addon.json"), &manifest(id, is_storage))
            .expect("a manifest joins the archive");
        tar.append(&format!("addons2/{id}/pictures/icon.png"), id.as_bytes())
            .expect("a picture joins the archive");
    }
    let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
    let archive = tar.finish().expect("the archive ends");
    gzip.write_all(&archive).expect("gzip takes the archive");
    let payload = gzip.finish().expect("gzip ends");
    let mut bytes =
        std::fs::read(env!("CARGO_BIN_EXE_backspin-setup")).expect("cargo built the setup");
    bytes.extend_from_slice(&payload);
    bytes.extend_from_slice(format!("BSPSETUP{:016x}", payload.len()).as_bytes());
    let file = at.join(SETUP_EXE);
    std::fs::write(&file, bytes).expect("the temp folder takes the setup");
    file
}

struct World {
    root: PathBuf,
    registry_root: String,
}

impl World {
    /// Runs `exe` with `args` in the test's root folder.
    fn run(&self, exe: &Path, args: &[&str]) {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test driver waits for the setup it runs"
        )]
        let output = Command::new(exe)
            .args(args)
            .current_dir(&self.root)
            .env("BSP_SETUP_REGISTRY_ROOT", &self.registry_root)
            .env("BSP_SETUP_START_MENU", self.root.join("start"))
            .output()
            .expect("the setup starts");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{} {args:?} failed: {said}", exe.display());
    }

    fn uninstall_key(&self) -> String {
        format!(r"{}\Microsoft\Windows\CurrentVersion\Uninstall\Backspin", self.registry_root)
    }

    fn entry(&self, name: &str) -> Option<String> {
        System::default().registry().text(&self.uninstall_key(), name).expect("HKCU reads")
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _test_root_gone = System::default().registry().delete_key(&self.registry_root);
        if !std::thread::panicking() {
            let _removed = std::fs::remove_dir_all(&self.root);
        }
    }
}

fn put(file: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

fn assert_files(dir: &Path, present: &[&str], absent: &[&str]) {
    for file in present {
        assert!(dir.join(file).is_file(), "{file} is missing in {}", dir.display());
    }
    for file in absent {
        assert!(!dir.join(file).exists(), "{file} is still in {}", dir.display());
    }
}

/// Nobody picked any add-on: a first install has all of them.
#[test]
fn a_first_install_without_a_choice_has_every_add_on() {
    let pid = std::process::id();
    let root = std::env::temp_dir().join(format!("bsp-setup-all-{pid}"));
    let _fresh = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("download")).unwrap();
    let world = World { root, registry_root: format!(r"Software\BackspinSetupTestAll-{pid}") };
    let setup = setup_with_payload(&world.root.join("download"));
    world.run(&setup, &["--install-dir", "install", "--quiet"]);
    let all = ["alpha", "beta", "network-share", "cs2"];
    let all = all.map(|id| format!(r"addons2\{id}\addon.json"));
    assert_files(&world.root.join("install"), &all.each_ref().map(String::as_str), &[]);
}

#[test]
fn installs_two_add_ons_keeps_one_on_a_rerun_and_uninstalls_from_the_installed_copy() {
    let pid = std::process::id();
    let root = std::env::temp_dir().join(format!("bsp-setup-e2e-{pid}"));
    let _fresh = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("download")).unwrap();
    let world = World { root, registry_root: format!(r"Software\BackspinSetupTest-{pid}") };
    let setup = setup_with_payload(&world.root.join("download"));
    let dir = world.root.join("install");
    let dir_text = dir.display().to_string();

    // A folder given relative to the working folder is installed and registered as a full path.
    world.run(&setup, &["--install-dir", "install", "--addons", "alpha,beta", "--quiet"]);
    let alpha = r"addons2\alpha\pictures\icon.png";
    let beta = r"addons2\beta\pictures\icon.png";
    let game = r"addons2\cs2\pictures\icon.png";
    let share = r"addons2\network-share\pictures\icon.png";
    assert_files(&dir, &["Backspin.exe", "Backspin Recorder.exe", SETUP_EXE, alpha, beta], &[]);
    assert_files(&dir, &[r"addons2\alpha\addon.json"], &[".setup-new", ".setup-old"]);
    // `--addons` names exactly the ones that are there.
    assert_files(&dir, &["Backspin Host.exe"], &[game, share]);
    assert_eq!(std::fs::read(dir.join("Backspin.exe")).unwrap(), b"the app");
    assert_eq!(world.entry("InstallLocation"), Some(dir_text));
    assert_eq!(world.entry("DisplayVersion").as_deref(), Some(env!("CARGO_PKG_VERSION")));
    let uninstall = format!("\"{}\" --uninstall", dir.join(SETUP_EXE).display());
    assert_eq!(world.entry("UninstallString"), Some(uninstall));
    assert!(world.root.join(r"start\Backspin.lnk").is_file(), "no Start menu shortcut");

    // The downloaded setup again, without a folder: it finds the install by its entry.
    world.run(&setup, &["--addons", "alpha", "--quiet"]);
    assert_files(&dir, &["Backspin.exe", alpha], &[beta, r"addons2\beta"]);
    // The next one leaves out what it could have had.
    world.run(&setup, &["--quiet"]);
    assert_files(&dir, &[alpha], &[beta, game, share]);

    // An update of an install from before 0.8.0, which no setup wrote anything down for: it brings the
    // game, and of the storages the ones that were there. Its share from before Backspin 2 counts as
    // the add-on that came after it; what was uninstalled there stays away, and the old folders go. An
    // add-on that this version lacks goes; a storage that this setup lacks stays.
    let registry = System::default();
    registry.registry().delete_value(&world.uninstall_key(), "BackspinAddonsOffered").unwrap();
    for old in [r"addons\share\addon.json", r"addons\cloud-s3\addon.json.uninstalled"] {
        put(&dir.join(old), b"{}");
    }
    put(&dir.join(r"addons2\gone\addon.json"), &manifest("gone", false));
    let cloud = r"addons2\backspin-cloud\addon.json";
    put(&dir.join(cloud), &manifest("backspin-cloud", true));
    world.run(&setup, &["--quiet"]);
    let absent = ["addons", r"addons2\gone", r"addons2\s3-storage", r"addons2\beta"];
    assert_files(&dir, &[alpha, game, share, cloud], &absent);

    // Uninstalled in the app, a game stays away with the next update.
    bsp_store::packages::uninstall(&dir.join(r"addons2\cs2")).unwrap();
    world.run(&setup, &["--quiet"]);
    assert_files(&dir, &[alpha, share, cloud], &[game, r"addons2\cs2"]);

    let run_key = format!(r"{}\Microsoft\Windows\CurrentVersion\Run", world.registry_root);
    let autostart = format!("\"{}\" --autostart", dir.join("Backspin Recorder.exe").display());
    System::default().registry().set(&run_key, RUN_VALUE, &Value::Text(autostart)).unwrap();
    // The installed copy hands over to a copy in the temp folder and exits; that copy removes the
    // folder once the first has ended.
    world.run(&dir.join(SETUP_EXE), &["--uninstall", "--quiet"]);
    bsp_setup::platform::await_gone(&dir).unwrap();
    assert_eq!(world.entry("InstallLocation"), None);
    assert_eq!(System::default().registry().text(&run_key, RUN_VALUE).unwrap(), None);
    assert!(!world.root.join(r"start\Backspin.lnk").exists(), "the shortcut is still there");
    assert!(setup.is_file(), "the downloaded setup was touched");
}
