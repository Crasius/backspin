//! Walkthroughs of the first-run and the maintenance page with kittest, on a fake runner whose
//! work runs inline. With `BSP_SHOTS` set each page is also shot (`ui_theme::test_support::shots`)
//! as `setup-<page>`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bsp_i18n::{LANGUAGES, set_language, t};
use bsp_model::settings::Theme;
use bsp_store::packages::groups::Group;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::clip_check::inspect;

use super::{Loaded, Page, Runner, Setup, Work, view};
use crate::install::{Progress, Request};
use crate::payload::{AddonPackage, Contents};
use crate::session::Existing;

/// The storages of the fake.
const SHARE: &str = "network-share";
const CLOUD: &str = "s3-storage";

/// The add-ons as they ship, in their own words.
const ENGLISH: [(Group, &str, &str, &str); 17] = [
    (Group::Games, "aimlab", "Aimlabs", "Auto clips of your highscores."),
    (Group::Games, "apex-legends", "Apex Legends", "Auto clips of your knocks and eliminations."),
    (Group::Games, "battlefield-6", "Battlefield 6", "Auto clips of your multi-kills."),
    (Group::Games, "cs2", "Counter-Strike 2", "Auto clips of your multi-kills and clutches."),
    (Group::Games, "deadlock", "Deadlock", "Auto clips of your kills."),
    (Group::Games, "dota-2", "Dota 2", "Auto clips of your multi-kills."),
    (Group::Games, "kovaaks", "KovaaK's", "Auto clips of your highscores."),
    (Group::Games, "league-of-legends", "League of Legends", "Auto clips of your multi-kills."),
    (Group::Games, "overwatch", "Overwatch", "Auto clips of your eliminations."),
    (Group::Games, "the-finals", "THE FINALS", "Auto clips of your multi-kills."),
    (Group::Games, "valorant", "VALORANT", "Auto clips of your kills, clutches and knife kills."),
    (Group::Overlays, "beside", "Pictures", "Lays your own pictures over a clip, such as a logo."),
    (
        Group::Overlays,
        "keyboard-overlay",
        "Key overlay",
        "Shows the keys you pressed over the clip.",
    ),
    (Group::Overlays, "mouse-overlay", "Mouse trail", "Draws how your mouse moved over the clip."),
    (
        Group::Storages,
        "network-share",
        "Network share (NAS)",
        "Keeps copies of your clips on a network share or NAS.",
    ),
    (
        Group::Storages,
        "s3-storage",
        "Private Cloud",
        "Uploads older clips to your own S3 storage and plays them from there.",
    ),
    (
        Group::Library,
        "organise",
        "Collections and tags",
        "Sorts your clips into collections and puts tags on them.",
    ),
];

/// The same in German.
const GERMAN: [(Group, &str, &str, &str); 17] = [
    (Group::Games, "aimlab", "Aimlabs", "Auto-Clips deiner Highscores."),
    (Group::Games, "apex-legends", "Apex Legends", "Auto-Clips deiner Knocks und Eliminierungen."),
    (Group::Games, "battlefield-6", "Battlefield 6", "Auto-Clips deiner Multi-Kills."),
    (Group::Games, "cs2", "Counter-Strike 2", "Auto-Clips deiner Multi-Kills und Clutches."),
    (Group::Games, "deadlock", "Deadlock", "Auto-Clips deiner Kills."),
    (Group::Games, "dota-2", "Dota 2", "Auto-Clips deiner Multi-Kills."),
    (Group::Games, "kovaaks", "KovaaK's", "Auto-Clips deiner Highscores."),
    (Group::Games, "league-of-legends", "League of Legends", "Auto-Clips deiner Multi-Kills."),
    (Group::Games, "overwatch", "Overwatch", "Auto-Clips deiner Eliminierungen."),
    (Group::Games, "the-finals", "THE FINALS", "Auto-Clips deiner Multi-Kills."),
    (Group::Games, "valorant", "VALORANT", "Auto-Clips deiner Kills, Clutches und Messer-Kills."),
    (
        Group::Overlays,
        "beside",
        "Bilder",
        "Legt deine eigenen Bilder über einen Clip, etwa ein Logo.",
    ),
    (
        Group::Overlays,
        "keyboard-overlay",
        "Tasten-Overlay",
        "Zeigt über dem Clip die Tasten, die du gedrückt hast.",
    ),
    (
        Group::Overlays,
        "mouse-overlay",
        "Mausspur",
        "Zeichnet über dem Clip, wie sich deine Maus bewegt hat.",
    ),
    (
        Group::Storages,
        "network-share",
        "Netzwerkfreigabe (NAS)",
        "Bewahrt Kopien deiner Clips auf einer Netzwerkfreigabe oder einem NAS auf.",
    ),
    (
        Group::Storages,
        "s3-storage",
        "Private Cloud",
        "Lädt ältere Clips in deinen eigenen S3-Speicher hoch und spielt sie von dort ab.",
    ),
    (
        Group::Library,
        "organise",
        "Sammlungen und Tags",
        "Ordnet deine Clips in Sammlungen und gibt ihnen Tags.",
    ),
];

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
    asked: Mutex<Vec<Asked>>,
}

impl Fake {
    fn with(existing: Existing) -> Arc<Self> {
        Arc::new(Self { existing: Some(existing), ..Self::default() })
    }
}

fn package((group, id, name, line): (Group, &str, &str, &str)) -> (String, AddonPackage) {
    let package = AddonPackage {
        id: id.to_owned(),
        name: name.to_owned(),
        line: line.to_owned(),
        group,
        version: "0.1.0".to_owned(),
        bytes: 1,
    };
    (id.to_owned(), package)
}

impl Runner for Fake {
    fn load(&self) -> io::Result<Loaded> {
        let is_german = bsp_i18n::language().tag == "de";
        let words = if is_german { GERMAN } else { ENGLISH };
        let addons: BTreeMap<_, _> = words.into_iter().map(package).collect();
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

/// All that the fake's setup carries, but the ones in `without`.
fn all_but(without: &[&str]) -> BTreeSet<String> {
    let all = ENGLISH.iter().map(|(_, id, ..)| (*id).to_owned());
    all.filter(|id| !without.contains(&id.as_str())).collect()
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

#[test]
#[ignore = "shots: only writes the setup's pages; run with BSP_SHOTS set and --ignored"]
fn the_pages_in_both_looks() {
    let [english, german, ..] = &LANGUAGES;
    for language in [english, german] {
        set_language(language);
        let mut first = harness(&Arc::new(Fake { only_there: 12, ..Fake::default() }), false);
        first.run();
        shoot(&mut first, "first-run");
        click(&mut first, Role::Switch, "KovaaK's");
        click(&mut first, Role::Switch, "Aimlabs");
        shoot(&mut first, "some-games");
        first.get_by_role_and_label(Role::Switch, Group::Library.title()).scroll_to_me();
        first.run();
        shoot(&mut first, "the-rest");
        let share = first.state().rows.iter().find(|row| row.package.id == SHARE).unwrap();
        let share = share.package.name.clone();
        click(&mut first, Role::Switch, &share);
        shoot(&mut first, "storage-goes");

        // As 0.7.3 leaves it: the share was never picked, the pictures are new, nothing is written down.
        let (offered, addons) = (None, all_but(&[SHARE, "beside"]));
        let dir = PathBuf::from(r"C:\Users\you\AppData\Local\Programs\Backspin");
        let version = Some("0.7.3".to_owned());
        let mut update = harness(&Fake::with(Existing { dir, version, addons, offered }), false);
        update.run();
        shoot(&mut update, "update");
        update.get_by_role_and_label(Role::Switch, Group::Library.title()).scroll_to_me();
        update.run();
        shoot(&mut update, "update-the-rest");
    }
    set_language(english);
}
