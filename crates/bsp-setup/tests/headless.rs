//! End to end through the built program: a copy of `backspin-setup.exe` with a
//! payload of small fixture files appended, as `ci/pack-setup.sh` appends the real one, installs
//! headless into a temp folder with two add-ons, runs again keeping one, then uninstalls from the
//! installed copy, which hands over to a copy in the temp folder (`bsp_setup::handover`). Every step checks
//! the folder and the Uninstall entry under a registry root of the test's own
//! (`BSP_SETUP_REGISTRY_ROOT`) and a Start menu folder of its own (`BSP_SETUP_START_MENU`), so the
//! user's entries are never touched. Nothing it starts opens a window.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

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
    ("THIRD-PARTY-NOTICES.txt", b"notices"),
];

fn manifest(id: &str, name: &str) -> Vec<u8> {
    format!(
        r#"{{"id":"{id}","name":"{name}","version":"1.0.0","contract":1,"exe":"Backspin {name}.exe"}}"#
    )
    .into_bytes()
}

/// The setup program with a payload of the fixtures appended (module doc).
fn setup_with_payload(at: &Path) -> PathBuf {
    let mut tar = Builder::new(Vec::new());
    for (path, body) in BASE {
        tar.append(path, body).expect("a fixture file joins the archive");
    }
    for (id, name) in [("alpha", "Alpha"), ("beta", "Beta")] {
        tar.append(&format!("addons/{id}/addon.json"), &manifest(id, name))
            .expect("a manifest joins the archive");
        tar.append(&format!("addons/{id}/Backspin {name}.exe"), name.as_bytes())
            .expect("a program joins the archive");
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

fn assert_files(dir: &Path, present: &[&str], absent: &[&str]) {
    for file in present {
        assert!(dir.join(file).is_file(), "{file} is missing in {}", dir.display());
    }
    for file in absent {
        assert!(!dir.join(file).exists(), "{file} is still in {}", dir.display());
    }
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
    let alpha = r"addons\alpha\Backspin Alpha.exe";
    let beta = r"addons\beta\Backspin Beta.exe";
    assert_files(&dir, &["Backspin.exe", "Backspin Recorder.exe", SETUP_EXE, alpha, beta], &[]);
    assert_files(&dir, &[r"addons\alpha\addon.json"], &[".setup-new", ".setup-old"]);
    assert_eq!(std::fs::read(dir.join("Backspin.exe")).unwrap(), b"the app");
    assert_eq!(world.entry("InstallLocation"), Some(dir_text));
    assert_eq!(world.entry("DisplayVersion").as_deref(), Some(env!("CARGO_PKG_VERSION")));
    let uninstall = format!("\"{}\" --uninstall", dir.join(SETUP_EXE).display());
    assert_eq!(world.entry("UninstallString"), Some(uninstall));
    assert!(world.root.join(r"start\Backspin.lnk").is_file(), "no Start menu shortcut");

    // The downloaded setup again, without a folder: it finds the install by its entry.
    world.run(&setup, &["--addons", "alpha", "--quiet"]);
    assert_files(&dir, &["Backspin.exe", alpha], &[beta, r"addons\beta"]);

    let run_key = format!(r"{}\Microsoft\Windows\CurrentVersion\Run", world.registry_root);
    let autostart = format!("\"{}\" --autostart", dir.join("Backspin Recorder.exe").display());
    System::default().registry().set(&run_key, RUN_VALUE, &Value::Text(autostart)).unwrap();
    // The installed copy hands over to a copy in the temp folder and exits; that copy removes the
    // folder once the first has let go of its file.
    world.run(&dir.join(SETUP_EXE), &["--uninstall", "--quiet"]);
    // Woken by each change of the folder's parent; 30 s without one is the hang guard.
    let gone = bsp_setup::platform::await_gone(&dir, Duration::from_secs(30)).unwrap();
    assert!(gone, "{} is still there 30 s after the last change", dir.display());
    assert_eq!(world.entry("InstallLocation"), None);
    assert_eq!(System::default().registry().text(&run_key, RUN_VALUE).unwrap(), None);
    assert!(!world.root.join(r"start\Backspin.lnk").exists(), "the shortcut is still there");
    assert!(setup.is_file(), "the downloaded setup was touched");
}
