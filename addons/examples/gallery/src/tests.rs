//! Every specimen stands where it belongs, and is handed over for a picture.

use backspin::contract::op::Op;
use backspin::contract::place::Place;
use backspin::contract::view::{Behaviour, Kind, On};
use backspin::prelude::*;
use backspin::test::{Shown, TestApp, clip};

use super::{Alone, CHAPTERS, Gallery};

type Page<'a> = Shown<'a, Alone>;
/// What a hand does before the picture is taken.
type Pose = fn(&mut Page<'_>);

/// What a hand has done to a specimen in another picture of it, by its name and what that shows.
/// Every state that is a look (`Hover`, `Pressed`) has its pictures without a word here.
const POSED: &[(&str, &str, Pose)] = &[
    ("widget-button-icon-alone", "hover", |page| _ = page.in_picture("Reload", PointerOver)),
    ("widget-menu", "open", |page| _ = page.in_picture("More", Click)),
    ("widget-select", "open", |page| _ = page.in_picture("Device", Click)),
    ("widget-list", "hover", |page| _ = page.in_picture("Match 9999", PointerOver)),
    ("widget-item", "hover", |page| _ = page.in_picture("Aces", PointerOver)),
    ("component-note-rows", "open", |page| _ = page.click("Edit")),
    ("component-note-in-a-dialog", "open", |page| _ = page.click("Open the note")),
    ("dialog-stage", "open", |page| _ = page.click("Look at a round")),
    ("dialog-smallest-stage", "open", |page| _ = page.click("Show the score")),
    ("dialog-foot", "open", |page| _ = page.click("New folder")),
    ("kit-chart", "hover", |page| _ = page.hovers_at("Clips a day", [0.66, 0.4])),
    ("kit-chart-lines", "hover", |page| _ = page.hovers_at("Kills and deaths", [0.4, 0.4])),
    ("kit-bars", "hover", |page| _ = page.in_picture("Tue", PointerOver)),
    ("kit-tiles", "hover", |page| _ = page.hovers("Small")),
    ("kit-swatches", "hover", |page| _ = page.hovers("Red")),
    ("kit-foldout", "open", |page| _ = page.by_hand("Details", Click)),
    ("kit-compare", "turned", |page| _ = page.turns("Before and after", 25.0)),
    ("state-within-card", "hover", |page| _ = page.hovers("Last stand at the harbor")),
    ("state-anywhere-else", "hover", |page| _ = page.hovers("Tide")),
    ("state-joined", "hover", |page| _ = page.hovers("Old Mill")),
    ("hand-pickable", "hover", |page| _ = page.hovers("Fast")),
    ("hand-hint", "hover", |page| _ = page.in_picture("Send", PointerOver)),
    ("hand-tip", "hover", |page| _ = page.hovers("Harbor")),
    ("hand-opens", "open", |page| _ = page.click("Filter")),
    ("hand-opens-at", "open", |page| _ = page.click("Result")),
    ("hand-context-menu", "open", |page| _ = page.in_picture("Right click", Click.right())),
    ("hand-entries", "open", |page| _ = page.in_picture("Back up", Click)),
    ("hand-tools", "hover", |page| _ = page.in_picture("Aces", PointerOver)),
    ("hand-on-rename", "renaming", |page| _ = page.in_picture("Aces", DoubleClick)),
    ("hand-takes-order", "dragged", |page| _ = page.drags_over("Skyline", Spot::Before, "Harbor")),
    ("hand-takes-items", "dragged", |page| _ = page.drags_over("Old Mill", Spot::On, "Saturday")),
    ("hand-refuses", "refused", |page| _ = page.drags_over("Harbor", Spot::On, "Sunday")),
    ("hand-flag", "open", |page| _ = page.click("Details")),
    ("hand-value", "turned", |page| _ = page.turns("Gain", 85.0)),
    ("hand-place", "turned", |page| _ = page.points("Sun", [0.3, 0.8])),
    ("hand-pointer", "hover", |page| _ = page.hovers_at("Kills a day", [0.7, 0.5])),
    ("widget-toggle", "film", |page| _ = page.in_picture("Sound", Click).films(millis(800))),
    ("widget-button-busy", "film", |page| _ = page.films(secs(1))),
    ("widget-skeleton", "film", |page| _ = page.films(secs(2))),
    ("widget-flash", "film", |page| _ = page.films(millis(2600))),
    ("kit-foldout", "film", |page| _ = page.in_picture("Details", Click).films(millis(900))),
    ("player-own-player", "film", |page| _ = page.in_picture("Play", Click).films(secs(2))),
    ("player-timeline", "film", |page| _ = page.in_picture("Play", Click).films(secs(2))),
    ("player-scenes", "film", |page| _ = page.in_picture("Push", Click).films(secs(4))),
    ("motion-eases", "film", |page| _ = page.in_picture("Harbor", PointerOver).films(millis(800))),
    ("motion-spring", "film", |page| _ = page.in_picture("Harbor", PointerOver).films(secs(1))),
    ("motion-appears", "film", |page| _ = page.films(millis(900))),
    ("motion-appears-after", "film", |page| _ = page.films(millis(1200))),
    ("motion-folds", "film", |page| _ = page.in_picture("Details", Click).films(secs(1))),
    ("motion-pulse", "film", |page| _ = page.films(millis(1200))),
    ("motion-spinner", "film", |page| _ = page.films(secs(1))),
    ("motion-along", "film", |page| _ = page.films(secs(2))),
    ("motion-countdown", "film", |page| _ = page.films(secs(3))),
    ("motion-drawn", "film", |page| _ = page.films(secs(2))),
];

/// `backspin preview` runs this one after a save in the SDK too.
#[test]
fn every_specimen_is_handed_over() {
    let mut app = TestApp::<Alone>::new();
    // The one the players show.
    app.clip(clip("cs2"));
    let mut posed = 0;
    for chapter in CHAPTERS {
        for specimen in chapter.all {
            let id = specimen.id(chapter);
            let [width, height] = specimen.room;
            app.page(&id).sized(width, height).shot(&id);
            for (_, what, does) in POSED.iter().filter(|pose| pose.0 == id) {
                // The user comes back to it, so nothing is open from the picture before.
                app.leaves(&Place::Page);
                let mut page = app.page(&id);
                does(page.sized(width, height));
                page.shot(&format!("{id}--{what}"));
                if app.holds(|op| matches!(op, Op::Sheet { .. })) {
                    // The picture is of the dialog the hand opened.
                    app.sheet().sized(width, height).shot(&format!("{id}--{what}"));
                    app.close_sheet();
                }
                posed += 1;
            }
        }
    }
    assert_eq!(posed, POSED.len(), "one of the names in `POSED` is no specimen");
    app.assert_no_failure();
}

#[test]
fn a_page_for_each_chapter_shows_all_of_it() {
    let mut app = TestApp::<Gallery>::new();
    for chapter in CHAPTERS {
        let page = app.page(chapter.id);
        for specimen in chapter.all {
            assert!(page.sees(specimen.title), "{} misses {}", chapter.id, specimen.title);
        }
    }
    app.assert_no_failure();
}

/// Whatever a hand can do something with has words for a screen reader and is reached with the
/// keyboard: the app gives both to a click, a behaviour and its own controls, and to nothing else.
#[test]
fn what_can_be_used_can_be_named_and_reached() {
    let mut app = TestApp::<Alone>::new();
    for chapter in CHAPTERS {
        for specimen in chapter.all {
            let id = specimen.id(chapter);
            app.page(&id).tree().each(&mut |node| {
                let does = node.look.does.as_deref();
                let is_group = matches!(does, Some(Behaviour::Walk { .. }));
                let is_used = does.is_some() || !node.look.hands.is_empty();
                if !is_used || is_group {
                    return;
                }
                let is_named = !node.look.said().is_empty()
                    || node.words().iter().any(|word| !word.is_empty());
                assert!(is_named, "{id}: {} has no words for a screen reader", node.source);
                let is_reached = does.is_some()
                    || node.action(On::Click).is_some()
                    || !matches!(
                        node.kind,
                        Kind::Row | Kind::Column | Kind::Stack | Kind::Grid { .. }
                    );
                assert!(is_reached, "{id}: {} answers a hand and no key", node.source);
            });
        }
    }
}
