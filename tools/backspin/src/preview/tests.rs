//! The window as its user has it, with the other thread played by the test.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use backspin_contract::Blob;
use backspin_contract::drawing::Color;
use backspin_contract::place::{Contribution, Place};
use backspin_contract::view::{
    Cond, Fill, Kind, Node, On, Paint, Reaction, State, TextStyle, Weight, When,
};
use bsp_model::settings::Theme;
use bsp_model::time::{Clock as _, ManualClock, TimeSpan};
use egui::accesskit::Role;
use egui::{Pos2, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use ui_theme::test_support::{self, clip_check, shots};

use super::desk::Desk;
use super::work::{News, Of};
use super::{LEAST, SIZE};
use crate::shot::{Pose, View};
use crate::stand::Author;
use backspin::test::OnIt;

/// Where the row and the button of [`ranks`] are made.
const ROW: &str = "src/lib.rs:42";
const SAVE: &str = "src/lib.rs:50";
const BROKEN: &str = "error[E0425]: cannot find value `rank` in this scope\n  --> src/lib.rs:42:9";

fn text(words: &str) -> Node {
    Node { source: "src/lib.rs:40".into(), ..Kind::text(words, TextStyle::Label).into() }
}

/// A view of an author: words, a row that looks another way under the pointer, and a button.
fn ranks(title: &str) -> Node {
    let mut row = Node { children: vec![text("Ahri")], source: ROW.into(), ..Kind::Row.into() };
    row.on = vec![Reaction { on: On::Click, action: 1 }];
    let fill = |own| Paint { fill: Some(vec![Fill::Color(own)]), ..Paint::default() };
    row.look.paint = Some(Box::new(fill(Color::Line)));
    let on = Cond::Is(State::Hover);
    row.look.when = vec![When { on, paint: fill(Color::HOVER), ..When::default() }];
    let label = "Save".into();
    let save = Kind::Button { label, icon: None, weight: Weight::Normal, is_busy: false };
    let on = vec![Reaction { on: On::Click, action: 2 }];
    let save = Node { on, source: SAVE.into(), ..save.into() };
    Node { children: vec![text(title), row, save], ..Kind::Column.into() }
}

fn view(name: &str, node: Node) -> View {
    View {
        name: name.into(),
        own: Contribution::new("page", Place::Page, "A page"),
        node,
        pose: Pose::default(),
    }
}

struct Window {
    harness: Harness<'static, Desk>,
    told: Sender<News>,
    clock: ManualClock,
}

impl Window {
    /// The window of one add-on, which has shown nothing yet.
    fn new(size: egui::Vec2, theme: Theme) -> Self {
        Self::of(&["Ranks"], size, theme)
    }

    fn of(names: &[&str], size: egui::Vec2, theme: Theme) -> Self {
        let (told, news) = channel();
        let clock = ManualClock::default();
        let author = |name: &&str| {
            let (id, name) = (name.to_lowercase(), (*name).to_owned());
            Author { id, name, folder: PathBuf::new() }
        };
        let authors = names.iter().map(author).collect();
        let is_light = theme == Theme::Light;
        let desk = Desk::new(authors, None, news, Arc::new(clock.clone()), is_light);
        let base = if is_light { egui::Theme::Light } else { egui::Theme::Dark };
        let harness = Harness::builder()
            .with_size(size)
            .with_theme(base)
            .with_context_setup(move |ctx| {
                test_support::install_with(ctx, theme);
                ui_widgets::install(ctx);
            })
            .build_ui_state(
                |ui, desk: &mut Desk| {
                    // As in the window: without what kittest leaves free.
                    let all = ui.ctx().content_rect();
                    ui_widgets::within(ui, all, |ui| {
                        ui.set_clip_rect(all);
                        desk.show(ui);
                    });
                },
                desk,
            );
        Self { harness, told, clock }
    }

    /// The same with two views.
    fn with_views() -> Self {
        let mut own = Self::new(SIZE, Theme::Dark);
        own.hears(News::Builds);
        own.built(vec![view("empty", ranks("No ranks")), view("ranks", ranks("All ranks"))], None);
        own.hears(News::Rests);
        own
    }

    fn hears(&mut self, news: News) {
        self.told.send(news).unwrap();
        self.harness.run();
    }

    fn built(&mut self, views: Vec<View>, trouble: Option<&str>) {
        self.built_of(0, views, trouble);
    }

    fn built_of(&mut self, addon: usize, views: Vec<View>, trouble: Option<&str>) {
        let trouble = trouble.map(str::to_owned);
        let saved = Some(self.clock.now());
        self.hears(News::Built { of: Of::Addon(addon), views, trouble, saved });
    }

    fn sees(&self, words: &str) -> bool {
        self.harness.query_all_by_label(words).next().is_some()
    }

    /// Whether something says these words among others.
    fn says(&self, words: &str) -> bool {
        self.harness.query_all_by_label_contains(words).next().is_some()
    }

    fn click(&mut self, role: Role, name: &str) {
        self.harness.get_by_role_and_label(role, name).click();
        self.harness.run();
    }

    fn points_at(&mut self, at: Pos2) {
        self.harness.hover_at(at);
        self.harness.run();
    }

    fn center(&self, words: &str) -> Pos2 {
        self.harness.get_by_role_and_label(Role::Button, words).rect().center()
    }

    /// Where the node the inspector is about was made.
    fn source(&self) -> Option<String> {
        self.harness.query_by_label("Copy source")?.accesskit_node().value()
    }

    /// Where the right edge of the view stands.
    fn edge(&self) -> f32 {
        self.harness.get_by_label("Width").rect().center().x
    }

    fn left(&self) -> f32 {
        self.harness.get_by_label("All ranks").rect().left()
    }
}

#[test]
fn the_views_of_the_tests_stand_beside_the_gallery_and_one_is_chosen() {
    let mut own = Window::new(SIZE, Theme::Dark);
    assert!(own.sees("Building"), "nothing has come yet");
    own.built(vec![view("empty", ranks("No ranks")), view("ranks", ranks("All ranks"))], None);
    assert!(own.sees("No ranks") && !own.sees("All ranks"), "the first is open");
    own.click(Role::ListItem, "ranks");
    assert!(own.sees("All ranks") && !own.sees("No ranks"));
    own.click(Role::ListItem, "drawing-area");
    assert!(!own.sees("All ranks"), "a building block of the SDK");
}

#[test]
fn every_state_that_applies_stands_beside_the_others() {
    let mut own = Window::with_views();
    own.click(Role::ListItem, "ranks");
    own.click(Role::Button, "States");
    for state in ["rest", "hover", "pressed", "focus", "disabled", "busy"] {
        let heads = own.harness.query_all_by_role_and_label(Role::Heading, state).count();
        assert_eq!(heads, 1, "{state}");
    }
    assert!(!own.sees("renaming"), "nothing here can be renamed");
    let views = own.harness.query_all_by_label("All ranks").count();
    assert!(views >= 6, "one view for each: {views}");
    own.click(Role::Button, "States");
    assert_eq!(own.harness.query_all_by_label("All ranks").count(), 1);
}

#[test]
fn a_view_is_as_wide_as_a_common_place_or_as_the_hand_pulls_it() {
    let mut own = Window::with_views();
    own.click(Role::ListItem, "ranks");
    let widest = own.edge();
    own.click(Role::RadioButton, "620");
    let common = own.edge();
    own.click(Role::RadioButton, "380");
    assert!((common - own.edge() - 240.0).abs() < 1.0);
    let handle = own.harness.get_by_label("Width").rect().center();
    own.harness.drag_at(handle);
    own.harness.run();
    own.harness.hover_at(handle + vec2(70.0, 0.0));
    own.harness.run();
    own.harness.drop_at(handle + vec2(70.0, 0.0));
    own.harness.run();
    assert!((common - own.edge() - 170.0).abs() < 2.0, "{} of {common}", own.edge());
    own.click(Role::RadioButton, "Fill");
    assert!((own.edge() - widest).abs() < 1.0);
}

#[test]
fn a_view_has_the_room_and_the_pointer_its_test_gave_it() {
    let mut own = Window::new(SIZE, Theme::Dark);
    let pose = Pose {
        size: Some(vec2(300.0, 400.0)),
        hovered: Some(OnIt { name: "Ahri".into(), at: None }),
        ..Pose::default()
    };
    own.built(vec![View { pose, ..view("narrow", ranks("All ranks")) }], None);
    // The page's own margin at its right.
    let wide = own.edge() - own.left();
    assert!((wide - 320.0).abs() < 1.0, "{wide}");
    own.click(Role::Button, "Inspect");
    own.points_at(own.center("Ahri"));
    assert!(own.sees("hover"), "without a hand on it: the inspector keeps it away");
    assert!(own.sees("fill: when(Hover), over base"));
    own.click(Role::RadioButton, "620");
    let wide = own.edge() - own.left();
    assert!((wide - 600.0).abs() < 1.0, "until a width is chosen: {wide}");
}

#[test]
fn the_inspector_says_where_a_node_is_made_and_holds_one() {
    let mut own = Window::with_views();
    own.click(Role::ListItem, "ranks");
    let (row, save) = (own.center("Ahri"), own.center("Save"));
    own.harness.key_press(egui::Key::F12);
    own.harness.run();
    assert!(own.says("Point at something"));
    // In the row, beside its words.
    own.points_at(row + vec2(60.0, 0.0));
    assert_eq!((own.sees("Row"), own.source()), (true, Some(ROW.into())), "the pointer is on it");
    own.points_at(save);
    assert_eq!((own.sees("Button"), own.source()), (true, Some(SAVE.into())));
    own.harness.drag_at(save);
    own.harness.drop_at(save);
    own.harness.run();
    own.points_at(row);
    assert_eq!(own.source().as_deref(), Some(SAVE), "a click holds it");
    assert!(!own.says("Click on"), "and does nothing in the view");
    own.harness.key_press(egui::Key::F12);
    own.harness.run();
    assert_eq!(own.source(), None);
}

#[test]
fn the_inspector_reads_a_state_beside_the_others() {
    let mut own = Window::with_views();
    own.click(Role::ListItem, "ranks");
    own.click(Role::Button, "States");
    own.click(Role::Button, "Inspect");
    let head = own.harness.get_by_role_and_label(Role::Heading, "hover").rect();
    let rows = own.harness.query_all_by_role_and_label(Role::Button, "Ahri");
    let rows: Vec<_> = rows.map(|own| own.rect()).collect();
    let row = rows.iter().find(|own| own.left() > head.left() && own.top() > head.top());
    own.points_at(row.unwrap().center());
    assert!(own.sees("fill: when(Hover), over base"), "{rows:?} {head:?}");
}

#[test]
fn a_hand_on_a_view_says_what_the_add_on_would_hear() {
    let mut own = Window::with_views();
    own.click(Role::Button, "Save");
    let told = format!("Click on \"Save\"   {SAVE}");
    assert!(own.harness.query_by_value(&told).is_some(), "at the foot");
}

#[test]
fn what_another_add_on_has_in_a_region_stands_there_and_follows_its_saves() {
    let mut own = Window::of(&["League", "Notes"], SIZE, Theme::Dark);
    let region = Kind::Region { name: "league/match".into(), subject: Blob::default() };
    let page = Node { children: vec![text("Match 7"), region.into()], ..Kind::Column.into() };
    own.built_of(0, vec![view("a match", page)], None);
    assert!(own.sees("Match 7") && !own.sees("Too early"));
    let notes = |title| {
        let place = Place::Region("league/match".into());
        View { own: Contribution::new("notes", place, ""), ..view("notes", ranks(title)) }
    };
    own.built_of(1, vec![notes("Too early")], None);
    assert!(own.sees("Match 7") && own.sees("Too early"), "both in the view of the first");
    own.click(Role::Button, "Save");
    assert!(own.says("Click in the view"), "a hand in it is nothing the first one hears of");
    own.click(Role::Button, "States");
    assert!(own.sees("Too early"), "in every state of it");
    own.click(Role::Button, "States");
    own.built_of(1, vec![notes("Too greedy")], None);
    assert!(own.sees("Too greedy") && !own.sees("Too early"));
}

#[test]
fn a_build_that_fails_says_why_over_the_last_good_view() {
    let mut own = Window::with_views();
    own.click(Role::ListItem, "ranks");
    own.hears(News::Builds);
    assert!(own.sees("Building") && own.sees("All ranks"), "the old view stands meanwhile");
    own.built(Vec::new(), Some(BROKEN));
    own.hears(News::Rests);
    let alert = own.harness.get_by_role(Role::Alert);
    assert_eq!(alert.accesskit_node().label().as_deref(), Some(BROKEN));
    assert!(own.sees("All ranks"));
    // The next save is good, and drawn 1.5 s after it.
    let saved = Some(own.clock.now());
    own.clock.advance(TimeSpan::from_millis(1500));
    let views = vec![view("ranks", ranks("Best ranks"))];
    own.hears(News::Built { of: Of::Addon(0), views, trouble: None, saved });
    own.hears(News::Rests);
    assert!(own.harness.query_by_role(Role::Alert).is_none());
    assert!(own.sees("Best ranks") && own.sees("1.5 s after the save"));
}

#[test]
fn at_rest_no_frame_is_asked_for() {
    let mut own = Window::with_views();
    for button in ["Inspect", "States"] {
        own.click(Role::Button, button);
        own.harness.run_steps(8);
        let output = &own.harness.output().viewport_output[&ViewportId::ROOT];
        let asked = test_support::repaint_sources(&own.harness.ctx);
        assert_eq!(output.repaint_delay, Duration::MAX, "{button}: {asked:?}");
    }
}

/// Nothing lies over something else in the smallest window; with `BSP_SHOTS`, pictures to look at.
#[test]
fn everything_has_its_place_in_every_window() {
    let sizes =
        [("", SIZE, Theme::Dark), ("light-", SIZE, Theme::Light), ("small-", LEAST, Theme::Dark)];
    for (name, size, theme) in sizes {
        let mut own = Window::new(size, theme);
        own.built(vec![view("empty", ranks("No ranks")), view("ranks", ranks("All ranks"))], None);
        own.hears(News::Rests);
        let looks = |own: &mut Window, what: &str| {
            let found = clip_check::inspect(&mut own.harness);
            assert_eq!(found, Vec::<String>::new(), "{name}{what}");
            shots::save(&own.harness, &format!("preview-{name}{what}")).unwrap();
        };
        own.click(Role::ListItem, "drawing-area");
        looks(&mut own, "gallery");
        own.click(Role::ListItem, "ranks");
        own.click(Role::RadioButton, "380");
        own.click(Role::Button, "States");
        looks(&mut own, "states");
        own.click(Role::Button, "States");
        own.click(Role::RadioButton, "Fill");
        own.click(Role::Button, "Inspect");
        own.points_at(own.center("Ahri") + vec2(60.0, 0.0));
        looks(&mut own, "inspect");
        own.click(Role::Button, "Inspect");
        own.built(Vec::new(), Some(BROKEN));
        looks(&mut own, "broken");
    }
}
