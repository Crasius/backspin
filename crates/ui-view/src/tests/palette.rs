//! A finder over lines of any kind, as an add-on writes one: a palette of commands.

use backspin::prelude::*;
use backspin::test::TestApp;
use backspin_contract::view::On;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{bench, done, press};

/// Heads, lines with keys behind them, and one that cannot be used.
#[derive(Default)]
struct Palette {
    typed: State<String>,
}

impl Addon for Palette {
    fn setup(app: &mut Setup<Self>) {
        app.page("palette", "Palette", Self::page);
    }
}

impl Palette {
    fn page(&self) -> View {
        let head = |own: &'static str| small(own).strong().pad(Pads::of(10.0, 6.0));
        let line = |name: &'static str, key: &str| {
            let face = row((label(name).grow(), kit::keycaps(key))).pad(Pads::of(10.0, 7.0));
            pressable(name, face).on_click(|| {})
        };
        let lines = (
            head("Recording"),
            line("Save the last minute", "F9"),
            line("Set a mark", "F10").disabled("Nothing is recorded"),
            head("Clips"),
            line("Cut", "T"),
            line("Export", "Ctrl+E"),
        );
        column(finder(&self.typed, lines).placeholder("Type a command"))
    }
}

#[test]
fn a_finder_shows_lines_of_any_kind_and_walks_those_that_do_something() {
    let mut app = TestApp::<Palette>::new();
    let tree = app.page("palette").tree().clone();
    let action = |name: &str| {
        let line = tree.children[0].children.iter().find(|line| line.look.name == name);
        line.and_then(|own| own.action(On::Click)).expect("it is a line of the finder")
    };
    let [save, export] = ["Save the last minute", "Export"].map(action);
    let mut harness = bench(tree);
    shots::save(&mut harness, "finder-any-dark").expect("the shot is written");
    assert!(harness.query_by_label("Recording").is_some(), "a head");
    let heard = |harness: &_| done(harness).into_iter().map(|own| own.0).collect::<Vec<_>>();
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::Enter);
    assert_eq!(heard(&harness), [export], "past the head and the one that cannot be used");
    harness.get_all_by_label("Save the last minute").next().expect("it is there").click();
    harness.run();
    assert_eq!(heard(&harness), [save]);
}
