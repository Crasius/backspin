//! An add-on puts whoever stands in its place where it wants them, by what they are called, and
//! never learns more about them.

use backspin::prelude::*;

use crate::page::Page;

#[derive(Default)]
struct League;

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.opens("match");
        app.page("matches", "Matches", Self::page);
    }
}

impl League {
    fn page(&self) -> View {
        let own = region("match").about(&7_u64).or(text("Ahri, 12 kills"));
        column((own.arrange(Self::two_columns), text("The next match")))
    }

    fn two_columns(&self, parts: &Parts) -> View {
        let part = |part: &Part| column((heading(part.title()), part.view()));
        column((text(format!("With {}", parts.len())), grid(2, parts.iter().map(part))))
    }
}

#[derive(Default)]
struct Tips;

impl Addon for Tips {
    fn setup(app: &mut Setup<Self>) {
        app.beside("league/match", Self::tips).title("Build tips");
    }
}

impl Tips {
    fn tips(&self, id: u64) -> View {
        text(format!("Buy boots in match {id}"))
    }
}

#[derive(Default)]
struct Notes {
    is_empty: State<bool>,
}

impl Addon for Notes {
    fn setup(app: &mut Setup<Self>) {
        app.beside("league/match", Self::notes).title("Notes");
    }
}

impl Notes {
    fn notes(&self) -> Option<View> {
        let clear = button("Clear them").on_click(Self::clear);
        (!self.is_empty.get()).then(|| column((text("Ward the river"), clear)))
    }

    fn clear(&self) {
        self.is_empty.set(true);
    }
}

fn page() -> Page {
    Page::open(|stage| {
        stage
            .with::<League>("league", "League", "trophy")
            .with::<Notes>("notes", "Notes", "note")
            .with::<Tips>("tips", "Tips", "star")
    })
}

#[test]
fn who_comes_and_goes_has_a_place_in_what_the_add_on_makes_of_them() {
    let mut page = page();
    assert!(page.says("With 2") && page.says("Ahri, 12 kills"));
    let [boots, river] = ["Buy boots in match 7", "Ward the river"].map(|own| page.at(own));
    assert!(river.right() < boots.left() && boots.y_range().contains(river.center().y));
    assert!(page.at("Build tips").bottom() <= boots.top());

    page.switch("tips", false);
    assert!(page.says("With 1") && page.says("Ward the river"));
    assert!(!page.says("Build tips") && !page.says("Buy boots in match 7"));
    page.switch("tips", true);
    assert!(page.says("With 2") && page.says("Buy boots in match 7"));
}

#[test]
fn a_heading_goes_with_the_one_it_is_for_and_nobody_is_asked_for_that() {
    let mut page = page();
    page.click("Clear them");
    assert!(!page.says("Notes"), "there is nothing to stand under it");
    assert!(page.says("With 2"), "the add-on does not hear that one has nothing to say");
    assert!(page.says("Build tips"));
}
