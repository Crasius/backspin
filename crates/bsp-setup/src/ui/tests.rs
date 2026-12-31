//! Walkthroughs of the first-run and the maintenance page with kittest, on a fake runner whose
//! work runs inline. With `BSP_SHOTS` set each page is also shot (`ui_theme::test_support::shots`)
//! as `setup-<page>`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bsp_i18n::{LANGUAGES, set_language, t};
use bsp_model::settings::Theme;
use bsp_store::packages::{groups::Group, is_reserved};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::Value;
use ui_theme::test_support::clip_check::inspect;
use ui_theme::test_support::painted;

use super::{Loaded, Page, Runner, Setup, Unread, Work, view};
use crate::install::{Progress, Request};
use crate::payload::{AddonPackage, Contents};
use crate::session::Existing;

/// The storages of the fake.
const SHARE: &str = "network-share";
const CLOUD: &str = "s3-storage";

/// Our add-ons by their groups, the ones of the setup without Backspin Cloud first.
const OURS: [(Group, &str); 18] = [
    (Group::Games, "aimlab"),
    (Group::Games, "apex-legends"),
    (Group::Games, "battlefield-6"),
    (Group::Games, "cs2"),
    (Group::Games, "deadlock"),
    (Group::Games, "dota-2"),
    (Group::Games, "kovaaks"),
    (Group::Games, "league-of-legends"),
    (Group::Games, "overwatch"),
    (Group::Games, "the-finals"),
    (Group::Games, "valorant"),
    (Group::Overlays, "beside"),
    (Group::Overlays, "keyboard-overlay"),
    (Group::Overlays, "mouse-overlay"),
    (Group::Storages, SHARE),
    (Group::Storages, CLOUD),
    (Group::Library, "organise"),
    (Group::Storages, "backspin-cloud"),
];

/// Where they lie in this repository.
fn addons() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../addons")
}

/// The add-on with its name and its line as they ship, in the language in use.
fn package((group, id): (Group, &str)) -> (String, AddonPackage) {
    let read = |file: &str| -> Option<Value> {
        serde_json::from_slice(&fs::read(addons().join(id).join(file)).ok()?).ok()
    };
    let language = bsp_i18n::language().tag;
    let (name, line) = if let Some(words) = read(&format!("locales/{language}.json")) {
        (words["addon"]["name"].clone(), words["addon"]["description"].clone())
    } else {
        let own = read("addon.json").expect("one without code is a package as it lies there");
        let line = own["translations"][language]["description"].clone();
        (own["name"].clone(), if line.is_null() { own["description"].clone() } else { line })
    };
    let text = |own: Value| own.as_str().expect("each says its name and what it is for").to_owned();
    let package = AddonPackage {
        id: id.to_owned(),
        name: text(name),
        line: text(line),
        group,
        version: "0.1.0".to_owned(),
        bytes: 1,
    };
    (id.to_owned(), package)
}

/// What the fake was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    Install(Request),
    Uninstall(PathBuf),
    Start(PathBuf),
}

#[derive(Default)]
struct Fake {
    existing: Option<Existing>,
    /// The clips that are only at the network share.
    only_there: u32,
    /// The setup is the one with Backspin Cloud.
    has_our_cloud: bool,
    /// The folder of the installed Backspin does not open.
    is_locked: bool,
    asked: Mutex<Vec<Asked>>,
}

impl Fake {
    fn with(existing: Existing) -> Arc<Self> {
        Arc::new(Self { existing: Some(existing), ..Self::default() })
    }
}

impl Runner for Fake {
    fn load(&self) -> Result<Loaded, Unread> {
        if self.is_locked {
            return Err(Unread::Installed(io::ErrorKind::PermissionDenied.into()));
        }
        let count = if self.has_our_cloud { OURS.len() } else { OURS.len() - 1 };
        let addons: BTreeMap<_, _> = OURS.into_iter().take(count).map(package).collect();
        let contents = Contents { base: vec!["Backspin.exe".into()], base_bytes: 1, addons };
        let default_dir = PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin");
        Ok(Loaded { contents, existing: self.existing.clone(), default_dir })
    }

    fn only_there(&self) -> BTreeMap<String, u32> {
        BTreeMap::from([(SHARE.to_owned(), self.only_there)])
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
        // The harness keeps 8 around the page, which the window does not have.
        .with_size(view::SIZE + egui::Vec2::splat(16.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(|ctx| {
            ui_theme::test_support::install_with(ctx, Theme::Dark);
            ui_widgets::install(ctx);
        })
        .build_ui_state(
            |ui, setup: &mut Setup| view::show(setup, ui),
            Setup::with(runner, asked_uninstall, None),
        )
}

fn click(harness: &mut Harness<'_, Setup>, role: Role, label: &str) {
    // The add-ons scroll, and a click goes where the pointer can.
    harness.get_by_role_and_label(role, label).scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(role, label).click();
    harness.run();
}

/// Writes the page as it stands in both looks, under a name with the language in use.
fn shoot(harness: &mut Harness<'_, Setup>, name: &str) {
    let name = format!("setup-{name}-{}", bsp_i18n::language().tag);
    for (theme, look) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        ui_theme::theme::activate(&harness.ctx, theme);
        harness.run();
        ui_theme::test_support::shots::save(harness, &format!("{name}-{look}")).unwrap();
    }
}

fn ids(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

/// All that the setup without Backspin Cloud carries, but the ones in `without`.
fn all_but(without: &[&str]) -> BTreeSet<String> {
    let all = OURS[..OURS.len() - 1].iter().map(|(_, id)| *id);
    all.filter(|id| !without.contains(id)).map(str::to_owned).collect()
}

/// The add-ons that are switched off.
fn off(harness: &Harness<'_, Setup>) -> Vec<String> {
    let rows = harness.state().rows.iter().filter(|row| !row.is_on);
    rows.map(|row| row.package.id.clone()).collect()
}

/// What the fake was asked to install last.
fn installed(fake: &Fake) -> BTreeSet<String> {
    match lock(&fake.asked).last() {
        Some(Asked::Install(request)) => request.addons.clone(),
        other => unreachable!("{other:?}"),
    }
}

#[test]
fn a_first_run_installs_every_add_on_the_user_leaves_on_and_starts_the_app() {
    let fake = Arc::new(Fake::default());
    let mut harness = harness(&fake, false);
    harness.run();
    assert_eq!(harness.state().page(), &Page::Choose);
    harness.get_by_label("Install Backspin");
    assert_eq!(off(&harness), [""; 0]);
    click(&mut harness, Role::Switch, "Aimlabs");
    harness.get_by_label("10 of 11");
    // The first click on the switch of a group that is not whole has all of it on.
    click(&mut harness, Role::Switch, "Games");
    assert_eq!(off(&harness), [""; 0]);
    click(&mut harness, Role::Switch, "Games");
    assert_eq!(off(&harness).len(), 11);
    click(&mut harness, Role::Switch, "Counter-Strike 2");
    click(&mut harness, Role::Button, "Install");
    let dir = PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin");
    let without: Vec<String> = off(&harness);
    let without: Vec<&str> = without.iter().map(String::as_str).collect();
    let addons = all_but(&without);
    assert!(addons.contains("cs2") && !addons.contains("aimlab") && addons.contains(SHARE));
    let request = Request { dir: dir.clone(), addons };
    assert_eq!(fake.asked.lock().unwrap().clone(), vec![Asked::Install(request)]);
    assert_eq!(harness.state().page(), &Page::Done(Work::Install));
    click(&mut harness, Role::Button, "Start Backspin");
    assert_eq!(fake.asked.lock().unwrap().last(), Some(&Asked::Start(dir)));
    assert!(harness.state().wants_close);
}

/// What an update ends with is `plan::usual`'s; the page shows it, and what this setup does not carry
/// stays although no row shows it.
#[test]
fn maintenance_shows_what_an_update_ends_with_and_applies_a_removal() {
    let dir = PathBuf::from(r"D:\Apps\Backspin");
    let offered = all_but(&["beside"]);
    let addons = &all_but(&["beside", "kovaaks"]) | &ids(&["their-cloud"]);
    let version = Some(env!("CARGO_PKG_VERSION").to_owned());
    let fake = Fake::with(Existing { dir, version, addons, offered: Some(offered) });
    let mut harness = harness(&fake, false);
    harness.run();
    harness.get_by_label("Backspin is installed");
    assert_eq!(off(&harness), ["kovaaks"], "it was uninstalled; `beside` is new");
    click(&mut harness, Role::Switch, "Private Cloud");
    click(&mut harness, Role::Button, "Apply");
    assert_eq!(installed(&fake), &all_but(&["kovaaks", CLOUD]) | &ids(&["their-cloud"]));
    assert_eq!(harness.state().page(), &Page::Done(Work::Change));

    click(&mut harness, Role::Button, "Close");
    assert!(harness.state().wants_close);
}

/// The clips there play no more without the add-on, so it goes only after a yes; a storage without such
/// clips goes at once.
#[test]
fn a_storage_with_clips_that_are_nowhere_else_goes_after_a_yes() {
    let fake = Arc::new(Fake { only_there: 12, ..Fake::default() });
    let mut harness = harness(&fake, false);
    harness.run();
    click(&mut harness, Role::Switch, "Storage");
    harness.get_by_label("Leave out Network share (NAS)?");
    let said = "12 clips are only there. They stay there, but Backspin can't play them without the \
                add-on.";
    harness.get_by_label(said);
    click(&mut harness, Role::Button, "Cancel");
    assert_eq!(off(&harness), [CLOUD], "Cancel has it on again");

    click(&mut harness, Role::Switch, "Network share (NAS)");
    click(&mut harness, Role::Button, "Leave out");
    assert_eq!(off(&harness), [SHARE, CLOUD]);
    click(&mut harness, Role::Button, "Install");
    assert_eq!(installed(&fake), all_but(&[SHARE, CLOUD]));
}

/// A big library takes a moment to read: until then nobody can take a storage out by mistake.
#[test]
fn the_page_waits_for_the_count_before_a_storage_goes() {
    let fake = Arc::new(Fake { only_there: 1, ..Fake::default() });
    let mut harness = harness(&fake, false);
    harness.run();
    harness.state_mut().leaving.count_anew();
    click(&mut harness, Role::Switch, "Aimlabs");
    click(&mut harness, Role::Switch, "Network share (NAS)");
    harness.get_by_label("Looking for clips that are only there…");
    click(&mut harness, Role::Button, "Install");
    assert!(lock(&fake.asked).is_empty());
    let counts = fake.only_there();
    harness.state().sender.send(super::Message::Counted(counts)).unwrap();
    harness.run();
    harness.get_by_label("Leave out Network share (NAS)?");
}

#[test]
fn maintenance_uninstalls_only_after_asking() {
    let dir = PathBuf::from(r"D:\Apps\Backspin");
    let fake = Fake::with(Existing { dir: dir.clone(), ..Existing::default() });
    let mut harness = harness(&fake, false);
    harness.run();
    click(&mut harness, Role::Button, "Uninstall");
    assert!(fake.asked.lock().unwrap().is_empty(), "Uninstall asks first");
    assert_eq!(harness.state().page(), &Page::ConfirmUninstall);
    harness.get_by_label("Uninstall Backspin?");
    click(&mut harness, Role::Button, "Uninstall");
    assert_eq!(fake.asked.lock().unwrap().last(), Some(&Asked::Uninstall(dir)));
    assert_eq!(harness.state().page(), &Page::Done(Work::Uninstall));
}

#[test]
fn a_start_from_apps_and_features_opens_on_the_uninstall_question_and_cancel_closes() {
    let dir = PathBuf::from(r"D:\Apps\Backspin");
    let fake = Fake::with(Existing { dir, ..Existing::default() });
    let mut harness = harness(&fake, true);
    harness.run();
    assert_eq!(harness.state().page(), &Page::ConfirmUninstall);
    click(&mut harness, Role::Button, "Cancel");
    assert!(harness.state().wants_close);
    assert!(fake.asked.lock().unwrap().is_empty());
}

/// Regression: a folder that Windows does not open was told as a damaged setup, to be downloaded again.
#[test]
fn an_installed_backspin_that_does_not_open_is_not_called_a_damaged_setup() {
    let fake = Arc::new(Fake { is_locked: true, ..Fake::default() });
    let mut harness = harness(&fake, false);
    harness.run();
    let Page::Unread(why) = harness.state().page().clone() else { panic!("another page") };
    assert!(why.starts_with("The Backspin on this PC cannot be read."), "{why}");
}

/// Every page but the one with the choice, by the name of its picture.
fn other_pages() -> [(&'static str, Page); 11] {
    let denied =
        t!("broken.unread", error = io::Error::from(io::ErrorKind::PermissionDenied).to_string());
    let refused = t!("refusal.foreign_folder", folder = r"D:\Apps");
    let runs = t!("failed.still_running", program = r"D:\Apps\Backspin\Backspin.exe");
    [
        ("asks-uninstall", Page::ConfirmUninstall),
        ("broken", Page::Broken),
        ("unread", Page::Unread(denied)),
        ("installs", Page::Working(Work::Install, Progress::Copying(0.5))),
        ("changes", Page::Working(Work::Change, Progress::Stopping)),
        ("uninstalls", Page::Working(Work::Uninstall, Progress::Finishing)),
        ("installed", Page::Done(Work::Install)),
        ("changed", Page::Done(Work::Change)),
        ("removed", Page::Done(Work::Uninstall)),
        ("not-installed", Page::Failed(Work::Install, refused)),
        ("not-removed", Page::Failed(Work::Uninstall, runs)),
    ]
}

/// The window is as high as the choice needs. From page to page the title and what the foot holds, the
/// buttons or the progress, stay where they are there.
#[test]
fn the_title_and_the_foot_of_every_page_stand_where_the_choice_has_them() {
    let fake = Fake::with(Existing { addons: all_but(&[]), ..Existing::default() });
    let mut harness = harness(&fake, false);
    harness.run();
    let title = |harness: &Harness<'_, Setup>| harness.get_by_role(Role::Heading).rect().left_top();
    let place = title(&harness);
    let line = harness.get_by_role_and_label(Role::Button, "Apply").rect().center().y;
    for (name, page) in other_pages() {
        let is_working = matches!(page, Page::Working(..));
        harness.state_mut().page = page;
        harness.run();
        assert_eq!(title(&harness), place, "{name}");
        let role = if is_working { Role::ProgressIndicator } else { Role::Button };
        let foot: Vec<f32> =
            harness.get_all_by_role(role).map(|own| own.rect().center().y).collect();
        assert!(foot.iter().all(|own| (own - line).abs() < 0.5), "{name}: {foot:?}, not {line}");
    }
}

/// The words are the add-ons' own, and the app has more room for them.
#[test]
fn every_add_on_of_ours_has_its_name_and_its_line_whole_in_every_language() {
    let names = fs::read_dir(addons()).unwrap().map(|own| own.unwrap().file_name());
    let names = names.map(|name| name.into_string().unwrap()).filter(|name| is_reserved(name));
    assert_eq!(names.collect::<BTreeSet<_>>(), ids(&OURS.map(|(_, id)| id)), "none is left out");
    let mut cut = Vec::new();
    for language in &LANGUAGES {
        set_language(language);
        let fake = Arc::new(Fake { has_our_cloud: true, ..Fake::default() });
        let mut harness = harness(&fake, false);
        harness.run();
        let texts = painted::frame(&mut harness).texts;
        for own in harness.state().rows.iter().map(|row| &row.package) {
            let is_painted = |words: &String| texts.iter().any(|text| text.text == *words);
            assert!(is_painted(&own.name) && is_painted(&own.line), "{}", own.id);
        }
        cut.extend(texts.into_iter().filter(|text| text.is_elided).map(|text| text.text));
    }
    set_language(&LANGUAGES[0]);
    assert_eq!(cut, [""; 0]);
}

/// In German every page fits its words into the window, whose size is fixed.
#[test]
fn every_page_holds_its_german_words() {
    let [english, german, ..] = &LANGUAGES;
    set_language(german);
    let existing = |version: &str| Existing {
        dir: PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin"),
        version: Some(version.to_owned()),
        addons: all_but(&[]),
        offered: None,
    };
    let mut findings = Vec::new();
    for found in [None, Some(existing(env!("CARGO_PKG_VERSION"))), Some(existing("0.1.0"))] {
        let fake = Arc::new(Fake { existing: found, only_there: 12, ..Fake::default() });
        let mut harness = harness(&fake, false);
        harness.run();
        click(&mut harness, Role::Switch, Group::Storages.title());
        findings.extend(inspect(&mut harness).into_iter().map(|own| format!("question: {own}")));
        click(&mut harness, Role::Button, "Weglassen");
        for (name, page) in [("choice", Page::Choose)].into_iter().chain(other_pages()) {
            harness.state_mut().page = page;
            harness.run();
            let found = inspect(&mut harness);
            findings.extend(found.into_iter().map(|finding| format!("{name}: {finding}")));
        }
    }
    set_language(english);
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[test]
#[ignore = "shots: only writes the setup's pages; run with BSP_SHOTS set and --ignored"]
fn the_pages_in_both_looks() {
    let [english, german, ..] = &LANGUAGES;
    for language in [english, german] {
        set_language(language);
        let mut first = harness(&Arc::new(Fake::default()), false);
        first.run();
        shoot(&mut first, "first-run");
        click(&mut first, Role::Switch, "KovaaK's");
        click(&mut first, Role::Switch, "Aimlabs");
        shoot(&mut first, "some-games");
        first.get_by_role_and_label(Role::Switch, Group::Library.title()).scroll_to_me();
        first.run();
        shoot(&mut first, "the-rest");

        // As 0.7.3 leaves it: the share was never picked, the pictures are new, nothing is written down.
        let (offered, addons) = (None, all_but(&[SHARE, "beside"]));
        let dir = PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin");
        let version = Some("0.7.3".to_owned());
        let found = Existing { dir, version, addons, offered };
        let mut update = harness(&Fake::with(found.clone()), false);
        update.run();
        shoot(&mut update, "update");
        update.get_by_role_and_label(Role::Switch, Group::Library.title()).scroll_to_me();
        update.run();
        shoot(&mut update, "update-the-rest");

        // The same where the share was in use, and the user has it go.
        let found = Existing { addons: all_but(&["beside"]), ..found };
        let fake = Fake { existing: Some(found), only_there: 12, ..Fake::default() };
        let mut goes = harness(&Arc::new(fake), false);
        goes.run();
        click(&mut goes, Role::Switch, &package((Group::Storages, SHARE)).1.name);
        shoot(&mut goes, "storage-goes");
        for (name, page) in other_pages() {
            update.state_mut().page = page;
            shoot(&mut update, name);
        }
    }
    set_language(english);
}
