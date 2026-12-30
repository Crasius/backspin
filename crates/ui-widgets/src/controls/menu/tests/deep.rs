//! Sub menus in sub menus: the keys, the pointer's way to them, and a menu that stays where it is.

use std::cell::RefCell;
use std::rc::Rc;

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Pos2, Rect, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::theme::icons;

use super::super::{Entry, Menu, Pick, show, toggle_below};
use crate::controls::buttons::Button;

/// What the entry of the test menu that is still on its way says by now, and what was picked.
#[derive(Default)]
struct Told {
    late: RefCell<String>,
    picked: RefCell<Option<Pick>>,
}

/// Uploads with Backups and its two targets below each other, Share with five, and two entries
/// without any.
fn deep(late: &str) -> Menu<'_> {
    let backups = Menu::new([Entry::item("Daily"), Entry::item("Weekly")]);
    let uploads = Menu::new([Entry::item("NAS"), Entry::item("Backups").submenu(backups)]);
    let share = ["Discord", "Mail", "Chat", "Forum", "Group"].map(Entry::item);
    Menu::new([
        Entry::item("Play"),
        Entry::item("Uploads").submenu(uploads),
        Entry::item("Share").submenu(Menu::new(share)),
        Entry::item(late),
    ])
}

fn opened() -> (Harness<'static>, Rc<Told>) {
    let told = Rc::new(Told { late: RefCell::new("Late".to_owned()), ..Told::default() });
    let shared = Rc::clone(&told);
    let mut harness = Harness::builder()
        .with_size(vec2(1100.0, 500.0))
        .with_context_setup(|ctx| {
            ui_theme::test_support::install(ctx);
            crate::install(ctx);
        })
        .build_ui(move |ui| {
            let row = Rect::from_min_size(pos2(300.0, 20.0), vec2(120.0, 34.0));
            let owner =
                crate::within(ui, row, |ui| Button::icon(icons::DOTS_THREE, "More").show(ui));
            if owner.clicked() {
                toggle_below(ui, &owner);
            }
            if let Some(pick) = show(ui, &owner, &deep(&shared.late.borrow())) {
                shared.picked.replace(Some(pick));
            }
        });
    harness.run();
    harness.get_by_label("More").click();
    harness.run();
    (harness, told)
}

fn press(harness: &mut Harness<'_>, keys: &[Key]) {
    for key in keys {
        harness.key_press(*key);
        harness.run();
    }
}

fn row(harness: &Harness<'_>, label: &str) -> Rect {
    harness.get_by_role_and_label(Role::MenuItem, label).rect()
}

fn is_there(harness: &Harness<'_>, label: &str) -> bool {
    harness.query_by_role_and_label(Role::MenuItem, label).is_some()
}

/// The pointer is at `to` in the next frame.
fn moves(harness: &mut Harness<'_>, to: Pos2) {
    harness.event(Event::PointerMoved(to));
    harness.step();
}

#[test]
fn the_keys_go_as_deep_as_the_menus_and_a_pick_says_the_whole_way() {
    let (mut harness, told) = opened();
    press(&mut harness, &[Key::ArrowDown, Key::ArrowRight, Key::ArrowDown, Key::ArrowRight]);
    let (outer, inner) = (row(&harness, "Backups"), row(&harness, "Daily"));
    assert!(inner.left() > outer.center().x && (inner.top() - outer.top()).abs() < 0.5);
    press(&mut harness, &[Key::ArrowLeft]);
    assert!(is_there(&harness, "NAS") && !is_there(&harness, "Daily"), "Left closes the deepest");
    press(&mut harness, &[Key::Enter, Key::ArrowDown, Key::Enter]);
    assert_eq!(*told.picked.borrow(), Some(Pick(vec![1, 1, 1])), "Uploads, Backups, Weekly");
    assert!(!is_there(&harness, "Play"), "and the whole menu is closed");
}

#[test]
fn escape_closes_one_menu_after_the_other() {
    let (mut harness, _) = opened();
    press(&mut harness, &[Key::ArrowDown, Key::ArrowRight, Key::ArrowDown, Key::ArrowRight]);
    for left in [["Daily", "NAS"], ["NAS", "Play"]] {
        let [closes, stays] = left;
        assert!(is_there(&harness, closes));
        press(&mut harness, &[Key::Escape]);
        assert!(!is_there(&harness, closes) && is_there(&harness, stays), "{closes}");
    }
    press(&mut harness, &[Key::Escape]);
    assert!(!is_there(&harness, "Play"));
}

/// The way from Uploads down to the last entry beside it crosses Share, which has a menu itself.
#[test]
fn what_lies_on_the_pointers_way_to_a_sub_menu_does_not_open_unless_it_stays_there() {
    let (mut harness, _) = opened();
    let from = row(&harness, "Uploads").right_center() - vec2(60.0, 0.0);
    moves(&mut harness, from);
    harness.run();
    let to = row(&harness, "Backups").left_center() + vec2(8.0, 0.0);
    let share = row(&harness, "Share");
    let crossed = |part: f32| from + (to - from) * part;
    let on_share = (0_u8..=20).map(|at| crossed(f32::from(at) / 20.0));
    let on_share: Vec<Pos2> = on_share.filter(|at| share.contains(*at)).collect();
    assert!(on_share.len() > 1, "the way leads over Share: {share:?}");
    for at in &on_share {
        moves(&mut harness, *at);
    }
    assert!(is_there(&harness, "Backups") && !is_there(&harness, "Discord"), "on its way");
    // It rests there: the entry under it is what the user means.
    harness.run_steps(3);
    assert!(is_there(&harness, "Discord") && !is_there(&harness, "Backups"));
    // Back on Uploads and away from its menu: at once.
    moves(&mut harness, from);
    harness.run();
    assert!(is_there(&harness, "Backups"));
    moves(&mut harness, pos2(share.left() + 20.0, share.center().y));
    harness.step();
    assert!(is_there(&harness, "Discord"), "no way to the menu beside it leads left");
}

#[test]
fn an_open_menu_stays_where_it_is_whatever_its_words_become() {
    let (mut harness, told) = opened();
    harness.get_by_role_and_label(Role::MenuItem, "Uploads").hover();
    harness.run();
    let at = |harness: &Harness<'_>| (row(harness, "Play"), row(harness, "NAS").min);
    let first = at(&harness);
    let long = "Upload the clip to the storage in the cellar, which was asleep until now";
    told.late.replace(long.to_owned());
    harness.run();
    let grown = at(&harness);
    assert_eq!((grown.0.min, grown.1), (first.0.min, first.1), "every row where it was");
    assert!(row(&harness, long).width() > first.0.width() + 100.0, "with room for the words");
    told.late.replace("NAS is off".to_owned());
    harness.run();
    assert_eq!(at(&harness), grown, "it does not shrink under the pointer either");
}

/// The menu comes up under the pointer: it did not choose the row that happens to be there.
#[test]
fn a_menu_that_opens_under_a_resting_pointer_opens_nothing_beside_it() {
    let (mut harness, _) = opened();
    let uploads = row(&harness, "Uploads").center();
    press(&mut harness, &[Key::Escape]);
    moves(&mut harness, uploads);
    harness.get_by_label("More").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    harness.run();
    assert!(is_there(&harness, "Uploads") && !is_there(&harness, "NAS"));
    moves(&mut harness, uploads + vec2(2.0, 0.0));
    harness.run();
    assert!(is_there(&harness, "NAS"), "it moved: now it means the row");
}
