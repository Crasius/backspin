//! Walkthroughs of the first-run and the maintenance page with kittest, on a fake runner whose
//! work runs inline. With `BSP_SHOTS` set each page is also shot (`ui_theme::test_support::shots`)
//! as `setup-<page>`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bsp_i18n::{LANGUAGES, set_language, t};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::clip_check::inspect;

use super::{Loaded, Page, Runner, Setup, Work, view};
use crate::install::{Progress, Request};
use crate::payload::{AddonPackage, Contents};
use crate::session::Existing;

/// What the fake was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    Install(Request),
    Uninstall(PathBuf),
    Start(PathBuf),
}

struct Fake {
    existing: Option<Existing>,
    asked: Mutex<Vec<Asked>>,
}

fn package(id: &str, name: &str, line: &str) -> (String, AddonPackage) {
    let package = AddonPackage {
        id: id.to_owned(),
        name: name.to_owned(),
        line: line.to_owned(),
        version: "0.1.0".to_owned(),
        bytes: 1,
    };
    (id.to_owned(), package)
}

impl Runner for Fake {
    fn load(&self) -> io::Result<Loaded> {
        let addons: BTreeMap<String, AddonPackage> = [
            package(
                "cloud-s3",
                "Private Cloud",
                "Keeps copies of your clips on S3-compatible storage.",
            ),
            package("share", "Network share (NAS)", "Keeps copies of your clips on Network share."),
        ]
        .into_iter()
        .collect();
        let base = vec!["Backspin.exe".into()];
        let contents = Contents { base, base_bytes: 1, addons, ..Contents::default() };
        let default_dir = PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin");
        Ok(Loaded { contents, existing: self.existing.clone(), default_dir })
    }

    fn install(&self, request: &Request, progress: &mut dyn FnMut(Progress)) -> io::Result<()> {
        progress(Progress::Copying(0.5));
        lock(&self.asked).push(Asked::Install(request.clone()));
        Ok(())
    }

    fn uninstall(&self, dir: &Path) -> io::Result<()> {
        lock(&self.asked).push(Asked::Uninstall(dir.to_owned()));
        Ok(())
    }

    fn start_app(&self, dir: &Path) -> io::Result<()> {
        lock(&self.asked).push(Asked::Start(dir.to_owned()));
        Ok(())
    }
}

/// The fake's lock; a poisoned one fails the test.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

fn harness(fake: &Arc<Fake>, asked_uninstall: bool) -> Harness<'static, Setup> {
    let runner: Arc<dyn Runner> = Arc::clone(fake) as Arc<dyn Runner>;
    Harness::builder()
        .with_size(view::SIZE)
        .with_theme(egui::Theme::Dark)
        .with_context_setup(|ctx| {
            ui_theme::test_support::install_with(ctx, bsp_model::settings::Theme::Dark);
            ui_widgets::install(ctx);
        })
        .build_ui_state(
            |ui, setup: &mut Setup| view::show(setup, ui),
            Setup::with(runner, asked_uninstall, None),
        )
}

fn click(harness: &mut Harness<'_, Setup>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).click();
    harness.run();
}

fn shot(harness: &mut Harness<'_, Setup>, name: &str) {
    ui_theme::test_support::shots::save(harness, &format!("setup-{name}")).unwrap();
}

fn ids(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn first_run_installs_the_base_with_the_add_ons_switched_on_and_starts_the_app() {
    let fake = Arc::new(Fake { existing: None, asked: Mutex::new(Vec::new()) });
    let mut harness = harness(&fake, false);
    harness.run();
    assert_eq!(harness.state().page(), &Page::Choose);
    harness.get_by_label("Install Backspin");
    assert!(harness.state().rows.iter().all(|row| !row.is_on), "a first run switches no add-on on");
    click(&mut harness, Role::Switch, "Private Cloud");
    click(&mut harness, Role::Switch, "Network share (NAS)");
    shot(&mut harness, "first-run");
    click(&mut harness, Role::Button, "Install");
    let dir = PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin");
    let request = Request { dir: dir.clone(), addons: ids(&["cloud-s3", "share"]) };
    assert_eq!(fake.asked.lock().unwrap().clone(), vec![Asked::Install(request)]);
    assert_eq!(harness.state().page(), &Page::Done(Work::Install));
    shot(&mut harness, "done");
    click(&mut harness, Role::Button, "Start Backspin");
    assert_eq!(fake.asked.lock().unwrap().last(), Some(&Asked::Start(dir)));
    assert!(harness.state().wants_close);
}

#[test]
fn maintenance_shows_the_installed_add_ons_on_and_applies_a_removal() {
    let dir = PathBuf::from(r"D:\Apps\Backspin");
    let existing = Existing {
        dir: dir.clone(),
        version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        addons: ids(&["cloud-s3", "share"]),
    };
    let fake = Arc::new(Fake { existing: Some(existing), asked: Mutex::new(Vec::new()) });
    let mut harness = harness(&fake, false);
    harness.run();
    harness.get_by_label("Backspin is installed");
    let on: Vec<(String, bool)> =
        harness.state().rows.iter().map(|row| (row.package.id.clone(), row.is_on)).collect();
    let expected = [("cloud-s3", true), ("share", true)];
    assert_eq!(on, expected.map(|(id, is_on)| (id.to_owned(), is_on)));
    click(&mut harness, Role::Switch, "Network share (NAS)");
    shot(&mut harness, "maintenance");
    click(&mut harness, Role::Button, "Apply");
    let request = Request { dir, addons: ids(&["cloud-s3"]) };
    assert_eq!(fake.asked.lock().unwrap().clone(), vec![Asked::Install(request)]);
    assert_eq!(harness.state().page(), &Page::Done(Work::Change));

    click(&mut harness, Role::Button, "Close");
    assert!(harness.state().wants_close);
}

#[test]
fn maintenance_uninstalls_only_after_asking() {
    let dir = PathBuf::from(r"D:\Apps\Backspin");
    let existing = Existing { dir: dir.clone(), version: None, addons: ids(&["share"]) };
    let fake = Arc::new(Fake { existing: Some(existing), asked: Mutex::new(Vec::new()) });
    let mut harness = harness(&fake, false);
    harness.run();
    click(&mut harness, Role::Button, "Uninstall");
    assert!(fake.asked.lock().unwrap().is_empty(), "Uninstall asks first");
    assert_eq!(harness.state().page(), &Page::ConfirmUninstall);
    harness.get_by_label("Uninstall Backspin?");
    shot(&mut harness, "confirm-uninstall");
    click(&mut harness, Role::Button, "Uninstall");
    assert_eq!(fake.asked.lock().unwrap().last(), Some(&Asked::Uninstall(dir)));
    assert_eq!(harness.state().page(), &Page::Done(Work::Uninstall));
}

#[test]
fn a_start_from_apps_and_features_opens_on_the_uninstall_question_and_cancel_closes() {
    let existing = Existing {
        dir: PathBuf::from(r"D:\Apps\Backspin"),
        version: None,
        addons: BTreeSet::new(),
    };
    let fake = Arc::new(Fake { existing: Some(existing), asked: Mutex::new(Vec::new()) });
    let mut harness = harness(&fake, true);
    harness.run();
    assert_eq!(harness.state().page(), &Page::ConfirmUninstall);
    click(&mut harness, Role::Button, "Cancel");
    assert!(harness.state().wants_close);
    assert!(fake.asked.lock().unwrap().is_empty());
}

/// In German every page fits its words into the window, whose size is fixed.
#[test]
fn every_page_holds_its_german_words() {
    let [english, german, ..] = &LANGUAGES;
    set_language(german);
    let existing = |version: &str| Existing {
        dir: PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin"),
        version: Some(version.to_owned()),
        addons: ids(&["cloud-s3"]),
    };
    let mut findings = Vec::new();
    for found in [None, Some(existing(env!("CARGO_PKG_VERSION"))), Some(existing("0.1.0"))] {
        let fake = Arc::new(Fake { existing: found, asked: Mutex::new(Vec::new()) });
        let mut harness = harness(&fake, false);
        harness.run();
        let asked = t!("refusal.foreign_folder", folder = r"D:\Apps");
        for page in [
            Page::Choose,
            Page::ConfirmUninstall,
            Page::Broken(t!("archive.damaged").to_owned()),
            Page::Working(Work::Install, Progress::Copying(0.5)),
            Page::Working(Work::Change, Progress::Stopping),
            Page::Working(Work::Uninstall, Progress::Finishing),
            Page::Done(Work::Install),
            Page::Done(Work::Change),
            Page::Done(Work::Uninstall),
            Page::Failed(Work::Install, asked.clone()),
            Page::Failed(Work::Uninstall, asked),
        ] {
            let name = format!("{page:?}");
            harness.state_mut().page = page;
            harness.run();
            let found = inspect(&mut harness);
            findings.extend(found.into_iter().map(|finding| format!("{name}: {finding}")));
        }
    }
    set_language(english);
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}
