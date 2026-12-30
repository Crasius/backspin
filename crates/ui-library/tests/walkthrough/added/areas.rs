//! Add-ons beside, around and instead of the parts of the library page: the app's own hands work
//! where the parts stand now, and what frames them stays.

use backspin_contract::Blob;
use backspin_contract::clip::ClipId as Id;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::{Kind, Node, Space, TextStyle};
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Action;
use ui_library::logic::filter::Filter;
use ui_theme::test_support::shots;

use super::menu::choose_two;
use super::{BOARD, LEAGUE, host, only, stage_of, with_rail};
use crate::host::{Host, adds};
use crate::support::{App, Scratch, card_rect, cards, settle};

pub(super) const OWN: &str = "own";
const HIDE: &str = "Hide the sidebar (Ctrl+B)";
const SHOW: &str = "Show the sidebar (Ctrl+B)";

pub(super) type Shows = (Contribution, About, Node);
pub(super) type Stage = (Harness<'static, App>, Host, Scratch);

/// What the add-on has in the area `part` of the library, or in all of it.
pub(super) fn stands(stands: Stands, part: &str, about: About, view: Node) -> Shows {
    let place = Place::Region(format!("backspin/library{part}"));
    let title = format!("My {}", part.trim_start_matches('/'));
    (Contribution { stands, ..adds(&title, place, &title, None) }, about, view)
}

pub(super) fn text(words: &str) -> Node {
    Kind::text(words, TextStyle::Body).into()
}

pub(super) fn column(children: Vec<Node>) -> Node {
    let mut node = Node { children, ..Kind::Column.into() };
    node.look.gap = Some(Space::Small);
    node
}

fn row(children: Vec<Node>) -> Node {
    let mut node = Node { children, ..Kind::Row.into() };
    node.look.gap = Some(Space::Medium);
    node
}

pub(super) fn grows(mut node: Node) -> Node {
    node.look.grow = 1.0;
    node
}

fn part(name: &str) -> Node {
    Kind::Region { name: format!("backspin/library/{name}"), subject: Blob::default() }.into()
}

/// Words over what was there.
fn under(words: &str) -> Node {
    column(vec![text(words), grows(Kind::Original.into())])
}

/// The library with the add-on, which the user switched on, beside those of [`with_rail`] where
/// `has_lists` says so.
pub(super) fn with(all: Vec<Shows>, filter: Filter, has_lists: bool) -> Stage {
    let (host, mut addons) =
        if has_lists { with_rail(host()) } else { (Host::default(), Vec::new()) };
    let mut own = Vec::new();
    for (contribution, about, view) in all {
        host.show(OWN, &contribution.id, about, Content::View(view));
        own.push(contribution);
    }
    addons.push((OWN, own));
    let (mut harness, host, scratch) = stage_of((host, addons), filter, Theme::Dark, BOARD);
    harness.state().added.as_ref().unwrap().1.switch(OWN, true);
    settle(&mut harness);
    (harness, host, scratch)
}

fn at(harness: &Harness<'_, App>, words: &str) -> Rect {
    harness.get_by_label(words).rect()
}

pub(super) fn says(harness: &Harness<'_, App>, words: &str) -> bool {
    harness.query_by_label(words).is_some()
}

fn press(harness: &mut Harness<'_, App>, key: Key) {
    harness.key_press_modifiers(Modifiers::COMMAND, key);
    settle(harness);
}

fn click(harness: &mut Harness<'_, App>, button: &str) {
    harness.get_by_role_and_label(Role::Button, button).click();
    settle(harness);
}

fn clip(id: u128) -> About {
    About::Clip(Id(id))
}

#[test]
fn parts_stand_with_the_wall_its_row_and_its_list() {
    let (plain, _host, _scratch) = with(Vec::new(), Filter::default(), true);
    let shows = vec![
        stands(Stands::Beside, "/clips", About::Wall, text("Seven wins this week")),
        stands(Stands::Beside, "/filters", About::Wall, text("18 to look at")),
        stands(Stands::Beside, "/rail", About::Wall, text("Where next?")),
    ];
    let (mut harness, host, _scratch) = with(shows, Filter::default(), true);
    shots::save(&harness, "areas-library").unwrap();
    let (over, first) = (at(&harness, "Seven wins this week"), card_rect(&harness, 1));
    let (list, line) = (at(&harness, "Where next?"), at(&harness, "18 to look at"));
    assert!(line.bottom() <= over.top() && over.bottom() < first.top(), "{line:?} {over:?}");
    assert!((over.left() - first.left()).abs() < 1.0, "it stands over the tiles: {over:?}");
    let before = card_rect(&plain, 1);
    assert_eq!((first.left(), first.width()), (before.left(), before.width()));
    let all = harness.get_by_label_contains("All clips").rect();
    assert!(list.top() > all.bottom(), "{list:?} under {all:?}");
    assert!(list.right() < over.left());
    assert!(list.bottom() < BOARD.y - 5.0, "off the window's edge: {list:?}");
    let (told, all) = (host.wall().unwrap(), harness.state().library.entries().len());
    assert_eq!(told.clips.len(), all, "it knows what the wall shows");

    harness.get_by_label_contains("Round 1,").click();
    settle(&mut harness);
    let opened = |action: &Action| *action == Action::Open(ClipId::from_u128(1));
    assert!(harness.state_mut().take_actions().iter().any(opened), "its hands work there");

    press(&mut harness, Key::B);
    assert!(!says(&harness, "Where next?"), "Ctrl+B closes the list with all that is in it");
    press(&mut harness, Key::B);
    assert!(says(&harness, "Where next?"));
}

#[test]
fn a_list_of_an_add_ons_own_stands_under_its_own_title_with_the_way_to_close_it() {
    let list = stands(Stands::Instead, "/rail", About::Wall, text("Nothing but maps"));
    let (mut harness, _host, _scratch) = with(vec![list], Filter::default(), true);
    assert!(says(&harness, "My rail") && says(&harness, "Nothing but maps"));
    assert!(!says(&harness, "Collections"));
    assert!(harness.query_by_label_contains("All clips").is_none());
    click(&mut harness, HIDE);
    assert!(!says(&harness, "Nothing but maps"));
    assert!(harness.query_by_role_and_label(Role::Button, SHOW).is_some());
}

/// Nobody else has a list: that of the add-on is one.
#[test]
fn a_part_beside_no_list_opens_the_list() {
    let list = stands(Stands::Beside, "/rail", About::Wall, text("Where next?"));
    let (harness, _host, _scratch) = with(vec![list], Filter::default(), false);
    assert!(says(&harness, "Where next?"));
    assert!(harness.query_by_role_and_label(Role::Button, HIDE).is_some());
}

#[test]
fn a_wall_of_an_add_ons_own_stands_until_there_is_no_clip() {
    let shows = vec![
        stands(Stands::Instead, "/clips", About::Wall, text("A map of all matches")),
        stands(Stands::Around, "/empty", About::None, under("Nothing to map")),
    ];
    let (mut harness, _host, _scratch) = with(shows, only(LEAGUE), true);
    assert!(says(&harness, "A map of all matches"));
    assert_eq!(cards(&harness), [], "no tile of the app is there");
    assert!(!harness.state().library.has_rail(), "nor the dates beside them");
    press(&mut harness, Key::F);
    harness.event(egui::Event::Text("no clip is called so".to_owned()));
    settle(&mut harness);
    assert!(!says(&harness, "A map of all matches") && says(&harness, "Nothing to map"));
    click(&mut harness, "Clear search");
    assert!(says(&harness, "A map of all matches"));
}

#[test]
fn a_part_of_the_details_is_about_the_clip_they_show() {
    let about = [1, 2].map(|id| {
        let words = text(&format!("Notes to round {id}"));
        stands(Stands::Beside, "/details", clip(id), words)
    });
    let (mut harness, host, _scratch) = with(about.into(), Filter::default(), false);
    let open = |harness: &mut Harness<'_, App>| {
        harness.state_mut().library.open_details(ClipId::from_u128(1));
        settle(harness);
    };
    open(&mut harness);
    assert!(says(&harness, "Notes to round 1"));
    harness.key_press(Key::ArrowDown);
    settle(&mut harness);
    assert!(says(&harness, "Notes to round 2") && !says(&harness, "Notes to round 1"));
    assert!(harness.get_by_role_and_label(Role::Button, "Next clip").rect().top() > 0.0);
    click(&mut harness, "Close details");
    assert!(!host.is_asked("My details", &clip(2)), "it is closed with them");
}

/// Without the panel nothing says which clip they are about but a click on it.
#[test]
fn the_details_on_a_page_of_an_add_ons_own_follow_a_click_on_a_clip() {
    let mut details = part("details");
    details.look.width = Some(300.0);
    let page = row(vec![grows(part("clips")), details]);
    let page = stands(Stands::Instead, "", About::Wall, grows(page));
    let (mut harness, _host, _scratch) = with(vec![page], Filter::default(), false);
    let name = |harness: &Harness<'_, App>| {
        let field = harness.get_by_role_and_label(Role::TextInput, "Clip name");
        field.accesskit_node().value()
    };
    assert_eq!(name(&harness).as_deref(), Some("Round 1"), "the first one's");
    harness.get_by_label_contains("Round 2,").click();
    settle(&mut harness);
    assert_eq!(name(&harness).as_deref(), Some("Round 2"));
    assert_eq!(harness.state_mut().take_edits(), [], "it is not opened");
}

#[test]
fn a_part_of_the_selections_bar_is_about_the_clips_picked() {
    let about = About::Clips(vec![Id(1), Id(2)]);
    let bar = stands(Stands::Beside, "/selection", about.clone(), text("Both on Mirage"));
    let (mut harness, host, _scratch) = with(vec![bar], Filter::default(), false);
    choose_two(&mut harness);
    assert!(says(&harness, "Both on Mirage"));
    let delete = at(&harness, "Delete the 2 clips selected");
    assert!(delete.right() < at(&harness, "Both on Mirage").left(), "at the end of the line");
    harness.key_press(Key::Escape);
    settle(&mut harness);
    assert!(!host.is_asked("My selection", &about));
}

/// The clips under the add-on's own words, its list at the right.
pub(super) fn board() -> Node {
    let mut list = column(vec![text("My board"), grows(part("rail"))]);
    list.look.width = Some(260.0);
    grows(row(vec![grows(part("clips")), list]))
}

#[test]
fn a_page_of_an_add_ons_own_puts_the_parts_where_it_likes_and_the_apps_hands_work_there() {
    let page = stands(Stands::Instead, "", About::Wall, board());
    let (mut harness, host, _scratch) = with(vec![page], Filter::default(), true);
    shots::save(&harness, "areas-library-board").unwrap();
    let (words, first) = (at(&harness, "My board"), card_rect(&harness, 1));
    assert!(first.left() < 60.0 && words.left() > 1100.0, "{first:?} {words:?}");
    for button in [SHOW, HIDE] {
        assert!(harness.query_by_role_and_label(Role::Button, button).is_none(), "{button}");
    }
    let line = harness.get_by_label_contains("Aces");
    assert!(line.rect().left() > words.left() - 1.0);
    line.click();
    settle(&mut harness);
    assert_eq!(cards(&harness).len(), 2, "the line shows its clips");
    harness.get_by_label_contains("Round 2,").click();
    settle(&mut harness);
    let opened = |action: &Action| *action == Action::Open(ClipId::from_u128(2));
    assert!(harness.state_mut().take_actions().iter().any(opened));

    let App { library, added, .. } = harness.state_mut();
    library.left(&added.as_ref().unwrap().1);
    assert!(!host.is_asked("My ", &About::Wall), "the app shows another page");
}
