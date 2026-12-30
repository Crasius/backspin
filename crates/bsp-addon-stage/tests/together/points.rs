//! The timeline of a match, drawn by the add-on of the game from what others give to it: marks from
//! two that know neither each other nor who reads them.

use backspin::prelude::*;

use crate::page::Page;

#[data]
struct MatchId(u64);

#[data]
struct Mark {
    at: u32,
    says: String,
}

/// In a crate of its own everywhere else; all three here stand for add-ons that use it.
#[point("league.match-marks/1")]
type MatchMarks = fn(MatchId) -> Vec<Mark>;

#[derive(Default)]
struct League {
    of: State<u64>,
}

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Self::page);
    }
}

impl League {
    fn page(&self) -> View {
        let own = MatchId(self.of.get());
        let lane = |gift: &Gift<Vec<Mark>>| {
            let marks = gift.value().map_or(&[][..], Vec::as_slice);
            let marks = marks.iter().map(|mark| text(format!("{} at {}", mark.says, mark.at)));
            row((text(gift.addon()), row(marks)))
        };
        let next = button("Next match").on_click(Self::next);
        column((next, column(gifts::<MatchMarks>(&own).iter().map(lane))))
    }

    fn next(&self) {
        self.of.update(|own| *own += 1);
    }
}

#[derive(Default)]
struct Tips;

impl Addon for Tips {
    fn setup(app: &mut Setup<Self>) {
        app.gives::<MatchMarks>(Self::marks);
    }
}

impl Tips {
    fn marks(&self, id: MatchId) -> Vec<Mark> {
        vec![Mark { at: 60, says: format!("Boots of {}", id.0) }]
    }
}

#[derive(Default)]
struct Notes;

impl Addon for Notes {
    fn setup(app: &mut Setup<Self>) {
        app.gives::<MatchMarks>(Self::marks);
    }
}

impl Notes {
    fn marks(&self, id: MatchId) -> Vec<Mark> {
        // It wrote something down about the first match alone.
        (id.0 == 0).then(|| Mark { at: 300, says: "Too early".to_owned() }).into_iter().collect()
    }
}

fn page() -> Page {
    Page::open(|stage| {
        stage
            .with::<League>("league", "League", "trophy")
            .with::<Notes>("notes", "Notes", "note")
            .with::<Tips>("tips", "Build tips", "star")
    })
}

#[test]
fn a_timeline_has_a_lane_for_each_that_knows_something_of_the_match() {
    let mut page = page();
    assert!(page.says("Too early at 300") && page.says("Boots of 0 at 60"));
    let (tips, notes) = (page.at("Build tips").center(), page.at("Notes").center());
    assert!(notes.y < tips.y, "in the order the app lists them");

    page.click("Next match");
    assert!(page.says("Boots of 1 at 60") && !page.says("Boots of 0 at 60"));
    assert!(!page.says("Too early at 300") && page.says("Notes"), "it has nothing on this one");
}

#[test]
fn the_lane_of_one_that_is_switched_off_goes_and_comes_back() {
    let mut page = page();
    page.switch("tips", false);
    assert!(!page.says("Build tips") && page.says("Too early at 300"));
    page.switch("tips", true);
    assert!(page.says("Build tips") && page.says("Boots of 0 at 60"));
}
