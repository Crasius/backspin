//! The layout audit of the page's screens in German, whose words are longer: nothing is cut
//! without its full wording on hover, nothing overlaps or leaves the window. Each frame also runs
//! `ui_theme`'s accessibility check. With `BSP_SHOTS` set each screen is kept as a shot.

use bsp_model::collection::filter::EventRule;
use bsp_model::collection::{ClipFilter, Collections};
use bsp_model::game::GameId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_store::AppPaths;
use bsp_store::collections::{self as store, CollectionWrites};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::clip_audit::{self, WINDOWS};
use ui_theme::test_support::shots;

use crate::German;
use crate::support::{self, App, Clip, HeldWrites, NOW_MS, Scratch, WINDOW, settle};

/// The window a popup is opened in, at both densities: another size moves the button it hangs on.
const OPENED_AT: [clip_audit::Window; 2] = [WINDOWS[2], WINDOWS[3]];

/// One screen of the page, set up on a settled page.
type Scene = fn(&mut Harness<'static, App>);

fn click(harness: &mut Harness<'static, App>, name: &str) {
    harness.get_by_role_and_label(Role::Button, name).click();
    harness.run();
    harness.run();
}

fn no_match(harness: &mut Harness<'static, App>) {
    harness.get_by_role(Role::TextInput).focus();
    harness.run();
    harness.get_by_role(Role::TextInput).type_text("ein ganzer eingefügter Satz als Suche");
    settle(harness);
}

fn pick(harness: &mut Harness<'static, App>, name: &str) {
    let start = format!("{name}, ");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(harness);
    harness
        .query_all_by_role(Role::TreeItem)
        .find(|row| row.accesskit_node().label().is_some_and(|label| label.starts_with(&start)))
        .expect("the collection's row")
        .click();
    settle(harness);
}

fn collection(harness: &mut Harness<'static, App>) {
    pick(harness, "Aces");
}

/// A collection filled by hand, with the switch for its sub-collections.
fn by_hand(harness: &mut Harness<'static, App>) {
    pick(harness, "Highlights");
}

fn empty_collection(harness: &mut Harness<'static, App>) {
    pick(harness, "Funny");
}

fn moments(harness: &mut Harness<'static, App>) {
    collection(harness);
    click(harness, "Moment");
}

fn add_rule(harness: &mut Harness<'static, App>) {
    collection(harness);
    click(harness, "Regel");
}

fn selection(harness: &mut Harness<'static, App>) {
    for id in [1, 2, 3] {
        // A grown overlay of the tile clicked last would take the next click.
        harness.remove_cursor();
        harness.run();
        harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
    harness.remove_cursor();
    settle(harness);
}

fn quick_add(harness: &mut Harness<'static, App>) {
    selection(harness);
    harness.key_press(Key::C);
    harness.run();
    harness.run();
}

fn delete(harness: &mut Harness<'static, App>) {
    selection(harness);
    click(harness, "Die 3 ausgewählten Clips löschen");
    assert!(harness.query_by_label("3 Clips löschen?").is_some(), "the question stands");
}

fn details(harness: &mut Harness<'static, App>) {
    harness.get_by_label_contains("Round 1,").focus();
    harness.run();
    harness.key_press(Key::I);
    settle(harness);
}

fn filter(harness: &mut Harness<'static, App>) {
    click(harness, "Filter");
}

fn menu(harness: &mut Harness<'static, App>) {
    harness.get_by_label_contains("Round 1,").click_secondary();
    harness.run();
    harness.run();
}

/// What stands at every window.
const SCREENS: [(&str, Scene); 7] = [
    ("wall", settle),
    ("no-match", no_match),
    ("collection", collection),
    ("by-hand", by_hand),
    ("empty-collection", empty_collection),
    ("selection", selection),
    ("details", details),
];

/// What opens over the page.
const OPENED: [(&str, Scene); 6] = [
    ("filter", filter),
    ("moments", moments),
    ("add-rule", add_rule),
    ("quick-add", quick_add),
    ("delete", delete),
    ("menu", menu),
];

/// A collection with a rule under one filled by hand, an empty one, and clips of every kind of card: titled by the user
/// and by their events, a favourite and one that cannot play.
fn write_library(paths: &AppPaths) {
    let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(NOW_MS));
    let mut held = Collections::default();
    let highlights = held.create(&clock, "Highlights", None).unwrap();
    let aces = held.create(&clock, "Aces", Some(highlights)).unwrap();
    let rule = ClipFilter {
        games: vec![GameId::new("cs2")],
        events: vec![EventRule { kind: "headshot".to_owned(), at_least: 1 }],
        ..ClipFilter::default()
    };
    held.set_filter(aces, Some(rule)).unwrap();
    held.create(&clock, "Funny", None).unwrap();
    store::DiskWrites::new(paths).save_definitions(&held).unwrap();
    for id in 1..=4 {
        Clip::new(id).with(&["headshot"; 3]).in_collection(highlights.as_u128()).write(paths);
    }
    Clip::new(5).titled(None).with(&["headshot"; 9]).favourite().write(paths);
    Clip::new(6).cut_short().write(paths);
    Clip::new(7).of("the-finals").titled(None).with(&["revive", "assist"]).write(paths);
    support::write_clips(paths, 8..=12);
}

fn staged(scene: Scene) -> (Harness<'static, App>, Scratch) {
    let scratch = Scratch::new("language-audit");
    write_library(&scratch.paths());
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    scene(&mut harness);
    (harness, scratch)
}

#[test]
fn every_screen_holds_in_german() {
    let _turn = German::turn();
    German::speak();
    let empty = Scratch::new("language-audit-empty");
    let mut harness = support::harness(App::new(&empty, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    let mut findings = clip_audit::audit(&mut harness, "no clips yet", &WINDOWS);
    for (screens, windows) in [(&SCREENS[..], &WINDOWS[..]), (&OPENED[..], &OPENED_AT[..])] {
        for (name, scene) in screens {
            let (mut harness, _scratch) = staged(*scene);
            shots::save(&mut harness, &format!("library-de-{name}")).unwrap();
            findings.extend(clip_audit::audit(&mut harness, name, windows));
        }
    }
    assert_eq!(findings, Vec::<String>::new());
}
