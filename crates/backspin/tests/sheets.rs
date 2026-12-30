//! Sheets that are opened from sheets: each closes itself and no other.
#![expect(
    clippy::unused_self,
    reason = "a method of an add-on takes `&self`, whether it needs it or not"
)]

use backspin::contract::op::Op;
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
    }
}

impl Boxes {
    fn rules(&self) {
        sheet::open("Rules", Rules);
    }

    fn close(&self) {
        sheet::close();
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
