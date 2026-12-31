//! Sheets that are opened from sheets: each closes itself and no other. And what stands around the view of
//! one: its head, its foot, the ways on, its keys.
#![expect(
    clippy::unused_self,
    reason = "a method of an add-on takes `&self`, whether it needs it or not"
)]

use backspin::contract::op::{Op, SheetKind};
use backspin::contract::view::Kind;
use backspin::prelude::*;
use backspin::test::TestApp;

#[derive(Default)]
struct Boxes;

/// A sheet that opens another one from its handler.
struct Rules;

/// A small one that closes after a wait.
struct Pick;

impl Addon for Boxes {
    fn setup(app: &mut Setup<Self>) {
        app.command("Rules", Self::rules);
        app.command("Close", Self::close);
        app.command("Review", Self::review);
        app.command("Two cards", Self::two_cards);
    }
}

impl Boxes {
    fn rules(&self) {
        sheet::open("Rules", Rules);
    }

    fn close(&self) {
        sheet::close();
    }

    fn review(&self) {
        sheet::stage("Review", Review::default());
    }

    fn two_cards(&self) {
        sheet::stage("Two cards", TwoCards);
    }
}

impl Rules {
    fn pick(&self) {
        sheet::popup("Pick", Pick);
    }

    /// Opens one and closes itself, which was the one opened before.
    fn replace(&self) {
        sheet::popup("Pick", Pick);
        sheet::close();
    }

    fn close(&self) {
        sheet::close();
    }
}

impl Component for Rules {
    fn view(&self) -> View {
        column((
            text("The rules"),
            button("Pick").on_click(Self::pick),
            button("Replace").on_click(Self::replace),
            button("Done").on_click(Self::close),
        ))
    }
}

impl Sheet for Rules {}

impl Pick {
    async fn take(&self) -> Result {
        app::sleep(secs(1)).await?;
        sheet::close();
        Ok(())
    }
}

impl Component for Pick {
    fn view(&self) -> View {
        column((text("One of these"), button("Take").on_click(Self::take)))
    }
}

impl Sheet for Pick {}

/// A stage with everything a sheet can have around its view.
#[derive(Default)]
struct Review {
    round: State<u32>,
    note: State<String>,
}

impl Review {
    fn go_on(&self) {
        self.round.update(|round| *round += 1);
    }

    fn write_note(&self) {
        self.note.set("Smoke came late".to_owned());
    }

    fn save(&self) {
        self.note.set(String::new());
    }
}

impl Component for Review {
    fn view(&self) -> View {
        field(&self.note).hint("Write a note").into_view()
    }
}

impl Sheet for Review {
    fn head(&self) -> View {
        small(format!("{} of 24", self.round.get()))
    }

    fn foot(&self) -> View {
        button("Save").primary().on_click(Self::save)
    }

    fn next(&self) -> View {
        button("Next round").on_click(Self::go_on)
    }

    fn keys(&self) -> Vec<Entry> {
        vec![entry("New note", Self::write_note).key("N")]
    }

    fn unsaved(&self) -> Option<String> {
        (!self.note.get().is_empty()).then(|| "Your note is not saved.".to_owned())
    }
}

struct TwoCards;

impl Component for TwoCards {
    fn view(&self) -> View {
        row((surface("The film").grow(), surface("The notes").width(348.0)))
    }
}

impl Sheet for TwoCards {}

/// The titles of the open sheets, the first at the bottom.
fn open(app: &TestApp<Boxes>) -> Vec<&'static str> {
    let is_open =
        |name: &str| app.holds(|op| matches!(op, Op::Sheet { title, .. } if title == name));
    ["Rules", "Pick"].into_iter().filter(|name| is_open(name)).collect()
}

#[test]
fn a_sheet_closes_itself_and_the_one_below_it_can_still_be_closed() {
    let mut app = TestApp::<Boxes>::new();
    app.pick("Rules", []);
    app.sheet().click("Pick");
    assert_eq!(open(&app), ["Rules", "Pick"]);
    app.sheet().click("Take");
    app.passes(secs(1));
    assert_eq!(open(&app), ["Rules"], "also when it had to wait first");
    app.sheet().click("Done");
    assert_eq!(open(&app), [""; 0]);
}

#[test]
fn a_sheet_that_opened_another_one_closes_itself() {
    let mut app = TestApp::<Boxes>::new();
    app.pick("Rules", []);
    app.sheet().click("Replace");
    assert_eq!(open(&app), ["Pick"]);
    app.pick("Close", []);
    assert_eq!(open(&app), ["Pick"], "a command is in no sheet");
}

#[test]
fn what_stands_around_the_view_of_a_stage_is_its_own() {
    let mut app = TestApp::<Boxes>::new();
    app.pick("Review", []);
    assert!(app.holds(|op| matches!(op, Op::Sheet { kind: SheetKind::Stage, .. })));
    let mut stage = app.sheet();
    assert!(stage.sees("0 of 24"));
    stage.click("Next round");
    assert!(stage.sees("1 of 24"));
    assert_eq!(stage.unsaved(), None);
    stage.click("New note");
    assert_eq!(stage.unsaved(), Some("Your note is not saved."), "by the key it says");
    stage.click("Save");
    assert_eq!(stage.unsaved(), None);
}

/// What the app shows of a sheet hangs on its place in the tree.
#[test]
fn a_view_keeps_its_place_whatever_comes_around_it() {
    let mut app = TestApp::<Boxes>::new();
    app.pick("Review", []);
    let mut stage = app.sheet();
    let place = |stage: &backspin::test::Shown<'_, Boxes>| {
        let parts = &stage.tree().children;
        parts.iter().position(|part| matches!(part.kind, Kind::Surface))
    };
    let before = place(&stage);
    assert_eq!(before, Some(1), "a view without a card stands on one");
    stage.click("New note");
    assert_eq!(place(&stage), before);
}

#[test]
fn a_view_with_cards_of_its_own_stands_on_no_other() {
    let mut app = TestApp::<Boxes>::new();
    app.pick("Two cards", []);
    let stage = app.sheet();
    let view = &stage.tree().children[1];
    assert!(matches!(view.kind, Kind::Row), "{:?}", view.kind);
    assert_eq!(view.children.len(), 2);
}

#[test]
fn a_small_one_has_nothing_around_it() {
    let mut app = TestApp::<Boxes>::new();
    app.pick("Rules", []);
    assert!(matches!(app.sheet().tree().kind, Kind::Sheet(_)));
    app.sheet().click("Pick");
    assert!(matches!(app.sheet().tree().kind, Kind::Column));
}
