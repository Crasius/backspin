//! The clips an add-on draws its own way are clips to the page: opened, picked, dragged and with
//! their menu and their keys as the app's own tiles are.

use backspin_contract::clip::ClipId as Id;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Stands};
use backspin_contract::view::{Kind, MenuEntry, Node, Picture};
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Key, Modifiers, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Action;
use ui_library::logic::filter::Filter;
use ui_theme::test_support::shots;
use ui_view::Carried;

use super::areas::{OWN, Shows, column, grows, says, stands, text, with};
use super::{LEAGUE, only};
use crate::support::{App, Clip, cards, settle, wheel};

/// The clips in the wall's order, as far as these tests go.
const FIRST: [u128; 6] = [1, 2, 3, 4, 5, 6];

fn line(id: u128) -> Node {
    let mut picture = Node::from(Kind::Picture(Picture::Clip(Id(id))));
    (picture.look.width, picture.look.height) = (Some(40.0), Some(22.0));
    let mut line = Node { children: vec![picture, text(&format!("Row {id}"))], ..Kind::Row.into() };
    line.look.clip = Some(Id(id));
    line
}

/// A list of so many lines, those of `ids` made.
pub(super) fn list(count: u128, high: f32, ids: impl IntoIterator<Item = u128>) -> Node {
    let children = ids.into_iter().map(line).collect();
    let count = u32::try_from(count).unwrap();
    Node { children, ..Kind::list(count, high, 0).into() }
}

fn table(ids: impl IntoIterator<Item = u128>) -> Node {
    column(ids.into_iter().map(line).collect())
}

/// `view` in place of the wall.
pub(super) fn wall(view: Node) -> Vec<Shows> {
    vec![stands(Stands::Instead, "/clips", About::Wall, view)]
}

/// The buttons that are rows: what a screen reader finds of them.
fn row<'h>(harness: &'h Harness<'_, App>, id: u128) -> egui_kittest::Node<'h> {
    let label = format!("Row {id}");
    harness.get_by(move |own| own.role() == Role::Button && own.label().as_ref() == Some(&label))
}

fn click(harness: &mut Harness<'_, App>, id: u128, modifiers: Modifiers) {
    row(harness, id).click_modifiers(modifiers);
    settle(harness);
}

fn press(harness: &mut Harness<'_, App>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

/// The rows that say they are selected.
fn selected(harness: &Harness<'_, App>, ids: &[u128]) -> Vec<u128> {
    let is_selected = |id: &u128| row(harness, *id).accesskit_node().is_selected() == Some(true);
    ids.iter().copied().filter(is_selected).collect()
}

fn edits(harness: &mut Harness<'_, App>) -> Vec<Action> {
    harness.state_mut().take_edits()
}

fn clip(id: u128) -> ClipId {
    ClipId::from_u128(id)
}

#[test]
fn a_row_opens_its_clip_and_has_its_menu_and_its_keys() {
    let (mut harness, _host, _scratch) = with(wall(table(FIRST)), Filter::default(), false);
    assert!(cards(&harness).is_empty(), "no tile of the app's stands there");
    click(&mut harness, 2, Modifiers::NONE);
    assert_eq!(edits(&mut harness), [Action::Open(clip(2))]);
    row(&harness, 3).focus();
    settle(&mut harness);
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert_eq!(edits(&mut harness), [Action::Open(clip(3))]);

    row(&harness, 3).click_secondary();
    settle(&mut harness);
    shots::save(&harness, "areas-library-table").unwrap();
    harness.get_by_role_and_label(Role::MenuItem, "Trim").click();
    settle(&mut harness);
    assert_eq!(edits(&mut harness), [Action::Trim(clip(3))]);

    row(&harness, 4).focus();
    settle(&mut harness);
    press(&mut harness, Modifiers::NONE, Key::F);
    assert!(edits(&mut harness).contains(&Action::Favourite(clip(4), true)));
    press(&mut harness, Modifiers::NONE, Key::F2);
    let name = harness.get_by_role_and_label(Role::TextInput, "Clip name");
    assert!(name.is_focused(), "its name can be typed");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(row(&harness, 4).is_focused(), "the row has the keyboard again");

    click(&mut harness, 5, Modifiers::NONE);
    assert_eq!(edits(&mut harness), [], "beside the details it is shown there");
    let name = harness.get_by_role_and_label(Role::TextInput, "Clip name");
    assert_eq!(name.accesskit_node().value().as_deref(), Some("Round 5"));
}

#[test]
fn rows_are_picked_as_tiles_are() {
    let (mut harness, _host, _scratch) = with(wall(table(FIRST)), Filter::default(), false);
    let picked = |harness: &Harness<'_, App>| selected(harness, &FIRST);
    click(&mut harness, 2, Modifiers::COMMAND);
    click(&mut harness, 4, Modifiers::SHIFT);
    assert_eq!(picked(&harness), [2, 3, 4]);
    assert!(says(&harness, "Delete the 3 clips selected"), "the bar stands in the head");
    click(&mut harness, 3, Modifiers::NONE);
    assert_eq!(picked(&harness), [2, 4], "a click picks while clips are picked");
    assert_eq!(edits(&mut harness), []);
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert_eq!(picked(&harness), [0_u128; 0]);

    row(&harness, 3).focus();
    settle(&mut harness);
    press(&mut harness, Modifiers::NONE, Key::Space);
    assert_eq!((picked(&harness), edits(&mut harness)), (vec![3], vec![]), "Space opens nothing");
    press(&mut harness, Modifiers::SHIFT, Key::ArrowDown);
    press(&mut harness, Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!(picked(&harness), [3, 4, 5]);
    assert!(row(&harness, 5).is_focused());
}

/// Whoever sorts by kills and picks from one line to another one means the lines between them.
#[test]
fn a_range_runs_as_the_lines_stand_whatever_order_the_wall_has() {
    let sorted = [5, 2, 6, 1, 3, 4];
    let (mut harness, _host, _scratch) = with(wall(table(sorted)), Filter::default(), false);
    let picked = |harness: &Harness<'_, App>| selected(harness, &sorted);
    click(&mut harness, 2, Modifiers::COMMAND);
    click(&mut harness, 3, Modifiers::SHIFT);
    assert_eq!(picked(&harness), [2, 6, 1, 3]);
    assert!(says(&harness, "Delete the 4 clips selected"), "and nothing that is not there");
    click(&mut harness, 5, Modifiers::SHIFT);
    assert_eq!(picked(&harness), [5, 2], "from where it began");
    press(&mut harness, Modifiers::NONE, Key::Escape);

    row(&harness, 6).focus();
    settle(&mut harness);
    press(&mut harness, Modifiers::SHIFT, Key::ArrowDown);
    press(&mut harness, Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!(picked(&harness), [6, 1, 3]);
    press(&mut harness, Modifiers::SHIFT, Key::ArrowUp);
    assert_eq!(picked(&harness), [6, 1]);
}

#[test]
fn a_range_from_a_tile_to_a_line_runs_in_the_walls_order() {
    let view = column(vec![table([4, 2, 1]), grows(Kind::Original.into())]);
    let around = vec![stands(Stands::Around, "/clips", About::Wall, view)];
    let (mut harness, _host, _scratch) = with(around, Filter::default(), false);
    harness.get_by_label_contains("Round 1,").click_modifiers(Modifiers::COMMAND);
    settle(&mut harness);
    assert_eq!(selected(&harness, &[4, 2, 1]), [1]);
    click(&mut harness, 4, Modifiers::SHIFT);
    assert!(says(&harness, "Delete the 4 clips selected"), "1 to 4 of the wall");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    click(&mut harness, 1, Modifiers::COMMAND);
    click(&mut harness, 4, Modifiers::SHIFT);
    assert!(says(&harness, "Delete the 3 clips selected"), "all three lines");
}

/// The add-on makes the rows near the ones that are seen; those it made before count too, those the
/// user never came to do not.
#[test]
fn a_range_runs_over_rows_that_were_scrolled_away_and_over_none_that_never_came() {
    let sorted = [5, 2, 6, 1, 3, 4, 12, 11, 10, 9, 8, 7_u128];
    let made = |rows: std::ops::Range<usize>| {
        let mut own = list(12, 200.0, sorted[rows.clone()].iter().copied());
        let Kind::List { first, .. } = &mut own.kind else { unreachable!() };
        *first = u32::try_from(rows.start).unwrap();
        own
    };
    for (then, said) in
        [(4..12, "Delete the 9 clips selected"), (7..12, "Delete the 1 clip selected")]
    {
        let (mut harness, host, _scratch) = with(wall(made(0..6)), Filter::default(), false);
        click(&mut harness, 2, Modifiers::COMMAND);
        harness.hover_at(row(&harness, 2).rect().center());
        wheel(&mut harness, egui::MouseWheelUnit::Point, 4_000.0);
        host.show(OWN, "My clips", About::Wall, Content::View(made(then)));
        settle(&mut harness);
        click(&mut harness, 9, Modifiers::SHIFT);
        assert!(says(&harness, said), "{said}");
    }
}

#[test]
fn ctrl_a_picks_the_lines_that_stand_in_place_of_the_wall() {
    let all = |view| {
        let (mut harness, _host, _scratch) = with(wall(view), Filter::default(), false);
        press(&mut harness, Modifiers::COMMAND, Key::A);
        let count = harness.state().library.entries().len();
        (2..=count).find(|own| says(&harness, &format!("Delete the {own} clips selected")))
    };
    let count =
        with(wall(table(FIRST)), Filter::default(), false).0.state().library.entries().len();
    assert_eq!(all(table([5, 2, 6])), Some(3), "it shows no others");
    let sorted = list(count as u128, 200.0, [5, 2, 6]);
    assert_eq!(all(sorted), Some(count), "it has a line for each");
}

#[test]
fn a_picked_row_carries_all_that_are_picked() {
    let (mut harness, _host, _scratch) = with(wall(table(FIRST)), Filter::default(), false);
    let carried = |harness: &Harness<'_, App>| {
        let own = egui::DragAndDrop::payload::<Carried>(&harness.ctx)?;
        match &*own {
            Carried::Clips(clips) => Some(clips.iter().map(|own| own.0).collect::<Vec<_>>()),
            Carried::Item { .. } => None,
        }
    };
    let drag = |harness: &mut Harness<'_, App>, id: u128| {
        let from = row(harness, id).rect().center();
        harness.drag_at(from);
        harness.step();
        harness.hover_at(from + vec2(20.0, 30.0));
        harness.step();
        let all = carried(harness);
        harness.drop_at(from + vec2(20.0, 30.0));
        settle(harness);
        all
    };
    assert_eq!(drag(&mut harness, 5), Some(vec![5]));
    click(&mut harness, 2, Modifiers::COMMAND);
    click(&mut harness, 4, Modifiers::COMMAND);
    assert_eq!(drag(&mut harness, 4), Some(vec![2, 4]));
}

/// The list draws what is seen of it: the keyboard goes on past that.
#[test]
fn shift_and_an_arrow_go_on_where_the_rows_scroll() {
    let all = 1..=12_u128;
    let list = list(12, 200.0, all.clone());
    let (mut harness, _host, _scratch) = with(wall(list), Filter::default(), false);
    row(&harness, 1).focus();
    settle(&mut harness);
    for _ in all.skip(1) {
        press(&mut harness, Modifiers::SHIFT, Key::ArrowDown);
    }
    assert!(row(&harness, 12).is_focused(), "it came into view");
    assert!(says(&harness, "Delete the 12 clips selected"));
}

#[test]
fn a_clip_that_is_not_on_the_wall_opens_and_is_not_picked() {
    // 1 is of another game.
    let (mut harness, _host, _scratch) = with(wall(table([1, 2, 3])), only(LEAGUE), false);
    let picked = |harness: &Harness<'_, App>| selected(harness, &[1, 2, 3]);
    click(&mut harness, 2, Modifiers::COMMAND);
    click(&mut harness, 1, Modifiers::COMMAND);
    assert_eq!((picked(&harness), edits(&mut harness)), (vec![2], vec![]));
    click(&mut harness, 1, Modifiers::NONE);
    assert_eq!((picked(&harness), edits(&mut harness)), (vec![2], vec![Action::Open(clip(1))]));
}

#[test]
fn what_a_row_has_itself_stands_in_place_of_the_clips() {
    let mut own = line(2);
    own.look.menu = vec![MenuEntry { label: "Take it out".into(), ..MenuEntry::default() }];
    own.look.drags = Some("two".into());
    let table = column(vec![line(1), own]);
    let (mut harness, _host, _scratch) = with(wall(table), Filter::default(), false);
    row(&harness, 2).click_secondary();
    settle(&mut harness);
    let items = harness.get_all_by_role(Role::MenuItem);
    let items: Vec<_> = items.filter_map(|item| item.accesskit_node().label()).collect();
    assert_eq!(items, ["Take it out"]);
}

/// What the add-on shows follows the wall, and a clip that comes in above would push another one
/// under the hand.
#[test]
fn a_clip_that_arrives_waits_while_the_hand_is_on_a_row() {
    let (mut harness, host, scratch) = with(wall(table(FIRST)), Filter::default(), false);
    let count = |harness: &mut Harness<'_, App>| {
        settle(harness);
        host.wall().unwrap().clips.len()
    };
    let before = count(&mut harness);
    row(&harness, 2).hover();
    settle(&mut harness);
    Clip::new(60).at(1).write(&scratch.paths());
    harness.state_mut().refresh();
    assert_eq!(count(&mut harness), before);
    harness.hover_at(pos2(4.0, 890.0));
    assert_eq!(count(&mut harness), before + 1);
}

/// The app's own pictures in a view are the same clips.
#[test]
fn a_picture_the_app_draws_in_a_view_is_picked_with_the_rows() {
    let clips = Kind::Clips { clips: vec![Id(1), Id(2), Id(99)], in_one_line: true };
    let view = column(vec![clips.into(), table([3])]);
    let (mut harness, _host, _scratch) = with(wall(view), Filter::default(), false);
    assert!(!says(&harness, "Round 99"), "a clip that is gone has no picture");
    harness.get_by_label("Round 1").click_modifiers(Modifiers::COMMAND);
    settle(&mut harness);
    click(&mut harness, 3, Modifiers::SHIFT);
    let two = harness.get_by_label("Round 2").accesskit_node().is_selected();
    assert_eq!(two, Some(true), "the range runs over the pictures");
    assert!(says(&harness, "Delete the 3 clips selected"));
}
