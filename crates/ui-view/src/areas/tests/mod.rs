//! What always holds where add-ons stand around, beside and instead of a part of the app.

mod arranged;
mod composed;
mod measure;
mod painted;
mod regions;
mod town;

use backspin_contract::link::Condition;
use backspin_contract::place::{Content, Stands};
use backspin_contract::view::{Kind, Node};
use egui_kittest::kittest::Queryable;

use crate::Pick;
use crate::limits;
use crate::places::Around;
use crate::tests::bench::node;
use town::{
    CONTROLS, LOW, PLAYER, Page, TIMELINE, TOO_LONG, at, button, column, original, page, page_with,
    region, says, who, words,
};

/// A player of the coach's, with the app's timeline in it.
fn coach() -> Node {
    column(vec![button("Notes", 1), region(TIMELINE)])
}

/// The page with the coach's player on it.
fn coached() -> Page {
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER)]);
    page.state().shows("coach", coach());
    page.step();
    assert!(is_the_coachs(&page));
    page
}

/// Whether the player is the coach's; else it is the app's, whole and in its place.
fn is_the_coachs(page: &Page) -> bool {
    let is_coachs = says(page, "Notes");
    let own = page.state().drew(PLAYER);
    let whole = (!is_coachs).then(|| page.state().room);
    assert_eq!(own, whole, "one of the two stands there");
    is_coachs
}

#[test]
fn an_area_nobody_stands_in_is_drawn_as_it_is() {
    let page = page();
    assert!(!is_the_coachs(&page));
    assert_eq!(page.state().own.drawn.len(), 3, "each part once");
    assert!(!page.state().places.taken(PLAYER).has(PLAYER, Some("league")));
}

#[test]
fn until_the_add_on_has_answered_the_apps_own_stands_there() {
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER)]);
    for _ in 0..5 {
        assert!(!is_the_coachs(&page), "it is slow");
        page.step();
    }
    page.state().shows("coach", coach());
    page.step();
    assert!(is_the_coachs(&page));
    assert!(page.state().drew(TIMELINE).is_some(), "the app's part stands in it");
    assert_eq!(page.state().drew(CONTROLS), None);
}

#[test]
fn one_that_shows_nothing_or_too_much_leaves_the_apps_own() {
    let many = (0..=limits::NODES).map(|_| words("again")).collect();
    let newer = Content::View(node(Kind::Newer, Vec::new()));
    let empty = Content::View(node(Kind::Nothing, Vec::new()));
    for content in [Content::Nothing, empty, newer, Content::View(column(many))] {
        let mut page = coached();
        page.state().answers("coach", &content);
        page.step();
        assert!(!is_the_coachs(&page));
    }
}

#[test]
fn one_that_stopped_is_gone_in_the_same_frame_and_comes_back_with_a_new_answer() {
    let mut page = coached();
    for condition in [
        Condition::Stopped("crashed".to_owned()),
        Condition::Paused("crashed again".to_owned()),
        Condition::Cannot("built for another Backspin".to_owned()),
    ] {
        page.state().is_now("coach", &condition);
        page.step();
        assert!(!is_the_coachs(&page), "{condition:?}");
        page.state().is_now("coach", &Condition::Working);
        page.step();
        assert!(!is_the_coachs(&page), "what the one before said is not this one's");
        page.state().shows("coach", coach());
        page.step();
        assert!(is_the_coachs(&page), "it runs again");
    }
}

#[test]
fn without_a_host_and_switched_off_the_apps_own_is_there_at_once() {
    let mut page = coached();
    page.state().places.stand_in(Around { is_host_gone: true, ..Around::default() });
    page.step();
    assert!(!is_the_coachs(&page), "the host is gone");
    page.state().places.stand_in(Around::default());
    page.step();
    assert!(is_the_coachs(&page));
    page.state().places.switch("coach", false);
    page.step();
    assert!(!is_the_coachs(&page), "it is off");
    assert!(page.state().places.picks().is_empty(), "the area is free");
}

#[test]
fn over_the_next_clip_the_view_of_the_one_before_stands_and_hears_nothing() {
    let mut page = coached();
    page.state_mut().goes_to(2, "league");
    page.step();
    assert!(is_the_coachs(&page), "no other layout in between");
    page.get_by_label("Notes").click();
    page.step();
    assert!(page.state().acts().is_empty(), "it is not about this clip");
    for _ in 0..TOO_LONG {
        page.step();
    }
    assert!(!is_the_coachs(&page), "it takes too long");
    page.state().shows("coach", coach());
    page.step();
    assert!(is_the_coachs(&page));
    page.get_by_label("Notes").click();
    page.step();
    assert_eq!(page.state().acts(), [1]);
}

/// The add-on crashes and is there again before the page draws the next clip: what the run that ended
/// showed of the clip before is nobody's any more.
#[test]
fn over_the_next_clip_nothing_stands_of_a_run_that_ended() {
    let mut page = coached();
    page.state_mut().goes_to(2, "league");
    page.state().is_now("coach", &Condition::Stopped("crashed".to_owned()));
    page.state().is_now("coach", &Condition::Working);
    page.step();
    assert!(!is_the_coachs(&page));
}

#[test]
fn of_two_rivals_the_user_has_one() {
    let rivals =
        || vec![who("coach", Stands::Instead, PLAYER), who("rival", Stands::Instead, PLAYER)];
    let mut page = page_with(rivals());
    page.state().shows("coach", coach());
    page.step();
    assert!(is_the_coachs(&page), "the first one has it");
    assert!(!page.state().is_asked("rival"), "the second one waits");
    let rival = Pick {
        area: PLAYER.to_owned(),
        addon: "rival".to_owned(),
        contribution: "own".to_owned(),
        game: None,
    };
    page.state().places.pick(rival.clone());
    page.step();
    assert_eq!(*page.state().places.picks(), [rival]);
    page.state().shows("rival", words("Mine"));
    page.step();
    assert!(says(&page, "Mine") && !says(&page, "Notes"));
    page.state().places.unpick(PLAYER, None);
    page.step();
    assert!(!says(&page, "Mine") && !is_the_coachs(&page), "everything as in Backspin");
}

/// Who has the page's player, each with the game that is for.
fn holders(page: &Page) -> Vec<(String, Option<String>)> {
    let picks = page.state().places.picks();
    picks.iter().map(|own| (own.addon.clone(), own.game.clone())).collect()
}

fn has_the_player(page: &Page, addon: &str) -> bool {
    holders(page) == [(addon.to_owned(), None)]
}

/// Regression: the second one waited on when the first one was switched off, until the user switched it
/// off and on as well.
#[test]
fn an_area_that_becomes_free_goes_to_the_next_one_that_waits() {
    let instead = |id| who(id, Stands::Instead, PLAYER);
    let mut page = page_with(vec![instead("coach"), instead("rival"), instead("third")]);
    page.state().shows("coach", coach());
    page.step();
    assert!(is_the_coachs(&page));
    page.state().places.switch("coach", false);
    page.step();
    assert!(has_the_player(&page, "rival"), "the first one in the user's order");
    assert!(page.state().is_asked("rival") && !page.state().is_asked("third"), "in this frame");
    page.state().shows("rival", words("Mine"));
    page.step();
    assert!(says(&page, "Mine"));

    page.state().places.switch("coach", true);
    page.step();
    assert!(says(&page, "Mine"), "who has it keeps it while it is on");
    page.state().hides("coach", "own");
    page.step();
    page.state().places.switch("rival", false);
    page.step();
    assert!(has_the_player(&page, "third"), "what the user hid waits for nothing");

    page.state().places.switch("third", false);
    page.step();
    assert_eq!(*page.state().places.picks(), [] as [Pick; 0]);
    assert!(!says(&page, "Mine"));
    assert!(page.state().drew(PLAYER).is_some(), "nobody is left: the page's own");
}

/// It was removed, switched off by another program or has none any more: only the host's word says so.
#[test]
fn an_area_goes_on_by_the_hosts_word_too() {
    let instead = |id| who(id, Stands::Instead, PLAYER);
    let both = || vec![instead("coach"), instead("rival")];
    let without_one = || vec![who("coach", Stands::Around, PLAYER), instead("rival")];
    for (all, off) in [(vec![instead("rival")], ""), (both(), "coach"), (without_one(), "")] {
        let mut page = page_with(both());
        // The host has kept both switches by now.
        page.state().there_are(both());
        page.step();
        assert!(has_the_player(&page, "coach"));
        page.state().there_are_but_off(all, &[off]);
        page.step();
        assert!(has_the_player(&page, "rival"));
        page.state().there_are(both());
        page.step();
        assert!(has_the_player(&page, "rival"), "the one before it comes back and waits");
    }
}

#[test]
fn what_waited_behind_one_for_all_games_gets_its_own_game() {
    let coach = who("coach", Stands::Instead, PLAYER);
    let of_the_game = who("league-coach", Stands::Instead, PLAYER).for_game("league");
    let mut page = page_with(vec![coach, of_the_game]);
    assert!(has_the_player(&page, "coach"));
    page.state().places.switch("coach", false);
    page.step();
    assert_eq!(holders(&page), [("league-coach".to_owned(), Some("league".to_owned()))]);
}

/// The user took the app's own back: a list of the host or another add-on that goes changes nothing.
#[test]
fn an_area_the_user_gave_back_goes_to_nobody_by_itself() {
    let both =
        || vec![who("coach", Stands::Instead, PLAYER), who("rival", Stands::Instead, PLAYER)];
    let mut page = page_with(both());
    page.state().places.unpick(PLAYER, None);
    page.state().there_are(both());
    page.step();
    page.state().places.switch("coach", false);
    page.step();
    assert_eq!(*page.state().places.picks(), [] as [Pick; 0]);
}

#[test]
fn one_switched_on_before_the_app_knows_it_gets_its_area_when_it_does() {
    let mut page = page();
    page.state().places.switch("coach", true);
    page.state().there_are(vec![who("coach", Stands::Instead, PLAYER)]);
    page.step();
    page.state().shows("coach", coach());
    page.step();
    assert!(is_the_coachs(&page));
}

#[test]
fn an_update_that_brings_a_replacement_takes_nothing() {
    let mut page = page_with(vec![who("coach", Stands::Around, PLAYER)]);
    page.state().there_are(vec![who("coach", Stands::Instead, PLAYER)]);
    page.step();
    assert!(page.state().places.picks().is_empty());
    assert!(!is_the_coachs(&page));
}

#[test]
fn an_area_this_backspin_does_not_have_is_not_picked() {
    let page = page_with(vec![who("cutter", Stands::Instead, "backspin/of-a-newer-one")]);
    assert!(page.state().places.picks().is_empty());
}

#[test]
fn each_game_has_its_own_player_and_one_for_all_stands_for_the_rest() {
    let mut page = page_with(vec![
        who("league-coach", Stands::Instead, PLAYER).for_game("league"),
        who("cs-coach", Stands::Instead, PLAYER).for_game("cs2"),
        who("coach", Stands::Instead, PLAYER),
    ]);
    assert_eq!(page.state().places.picks().len(), 3, "none is in the way of another");
    page.state().shows("league-coach", words("League"));
    page.step();
    assert!(says(&page, "League"));
    page.state_mut().goes_to(2, "cs2");
    page.step();
    page.state().shows("cs-coach", words("Counter-Strike"));
    page.step();
    assert!(says(&page, "Counter-Strike") && !says(&page, "League"));
    page.state_mut().goes_to(3, "apex");
    page.step();
    page.state().shows("coach", words("Any game"));
    page.step();
    assert!(says(&page, "Any game") && !says(&page, "Counter-Strike"));
}

#[test]
fn the_one_for_the_game_goes_before_one_for_all_whichever_came_first() {
    let of_the_game = || who("league-coach", Stands::Instead, PLAYER).for_game("league");
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER), of_the_game()]);
    page.state().shows("coach", words("Any game"));
    page.step();
    assert!(says(&page, "Any game"), "it has the area for all games");
    page.state().places.pick(Pick::of(&of_the_game().added()).expect("it replaces something"));
    page.step();
    assert!(!is_the_coachs(&page), "until it answers the app's own, not somebody else's");
    assert!(!says(&page, "Any game"));
    page.state().shows("league-coach", words("League"));
    page.step();
    assert!(says(&page, "League") && !says(&page, "Any game"));
}

#[test]
fn a_wrap_stands_in_the_wrap_of_the_add_on_after_it() {
    let around = |id| who(id, Stands::Around, PLAYER);
    let mut page = page_with(vec![around("inner"), around("outer")]);
    page.state().shows("inner", column(vec![words("Inner"), original()]));
    page.state().shows("outer", column(vec![words("Outer"), original()]));
    page.step();
    let own = page.state().drew(PLAYER).expect("it is held");
    let (outer, inner) = (at(&page, "Outer"), at(&page, "Inner"));
    assert!(outer.bottom() <= inner.top() && inner.bottom() <= own.top());
    assert_eq!(own.bottom(), page.state().room.bottom(), "it takes the room there is");
    page.state().hides("outer", "own");
    page.step();
    assert!(!says(&page, "Outer") && says(&page, "Inner"), "one of them is hidden");
}

#[test]
fn a_wrap_that_holds_no_original_would_hide_it_and_is_not_there() {
    let mut page = page_with(vec![who("rude", Stands::Around, PLAYER)]);
    page.state().shows("rude", words("Me, me"));
    page.step();
    assert!(!says(&page, "Me, me") && !is_the_coachs(&page));
}

#[test]
fn a_replacement_stands_in_a_replacement_and_a_wrap_around_it() {
    let mut page = page_with(vec![
        who("coach", Stands::Instead, PLAYER),
        who("strip", Stands::Instead, TIMELINE),
        who("guide", Stands::Around, PLAYER),
    ]);
    page.state().shows("coach", coach());
    page.state().shows("strip", button("Strip", 7));
    page.state().shows("guide", column(vec![original(), words("Guide")]));
    page.step();
    assert!(says(&page, "Notes") && says(&page, "Guide"));
    let (notes, strip) = (at(&page, "Notes"), at(&page, "Strip"));
    assert!(strip.top() >= notes.bottom() && strip.bottom() <= at(&page, "Guide").top());
    assert!(page.state().own.drawn.is_empty(), "nothing of the app's own is left");
    page.state().is_now("coach", &Condition::Stopped("crashed".to_owned()));
    page.step();
    let own = page.state().drew(PLAYER).expect("the app's player");
    assert!(own.contains_rect(at(&page, "Strip")), "in the app's own it stands too");
}

/// `inside` under so many columns.
fn deep(levels: usize, inside: Node) -> Node {
    (0..levels).fold(inside, |inside, _| column(vec![inside]))
}

#[test]
fn a_view_too_deep_in_the_one_around_it_leaves_the_apps_own() {
    let half = limits::LEVELS / 2;
    let mut page = page_with(vec![
        who("coach", Stands::Instead, PLAYER),
        who("guide", Stands::Around, PLAYER),
    ]);
    page.state().shows("coach", deep(half, button("Notes", 1)));
    page.state().shows("guide", deep(half, original()));
    page.step();
    assert!(!is_the_coachs(&page), "together they are too deep");
    page.state().shows("guide", original());
    page.step();
    assert!(is_the_coachs(&page));
}

#[test]
fn a_replacement_may_hold_the_original() {
    let mut page = page_with(vec![who("banner", Stands::Instead, PLAYER)]);
    page.state().shows("banner", column(vec![words("Banner"), original(), region(TIMELINE)]));
    page.step();
    let own = page.state().drew(PLAYER).expect("it is held");
    assert!(own.top() >= at(&page, "Banner").bottom());
    assert!(own.contains_rect(page.state().drew(TIMELINE).expect("once, in the original")));
}

#[test]
fn an_area_stands_once_wherever_a_view_puts_it() {
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER)]);
    let foreign = region("league/match");
    page.state().shows("coach", column(vec![region(TIMELINE), foreign, region(TIMELINE)]));
    page.step();
    assert!(page.state().drew(TIMELINE).is_some());
}

/// The coach's player without the controls, in which `id` has something.
fn left_out(id: &'static str) -> Page {
    let mut page =
        page_with(vec![who("coach", Stands::Instead, PLAYER), who(id, Stands::Beside, CONTROLS)]);
    let asked = page.state().is_asked(id);
    assert!(asked, "the app's own is there until the coach answers");
    page.state().shows(id, words("Seven"));
    page.state().shows("coach", coach());
    page.step();
    page.step();
    page
}

#[test]
fn what_a_replacement_leaves_out_of_others_is_behind_more() {
    let mut page = left_out("counter");
    assert!(says(&page, "Notes") && !says(&page, "Seven"));
    page.get_by_label("More").click();
    page.run();
    page.get_by_label("The counter").click();
    page.run();
    assert!(says(&page, "Seven"), "it opens over the button");
    page.key_press(egui::Key::Escape);
    page.run();
    assert!(!says(&page, "Seven"));
}

#[test]
fn nothing_left_out_of_others_means_no_more() {
    let page = coached();
    assert!(!says(&page, "More"), "only the app's own parts are missing");
    let mut page = left_out("counter");
    page.state().shows("coach", column(vec![button("Notes", 1), region(CONTROLS)]));
    page.step();
    assert!(says(&page, "Seven") && !says(&page, "More"), "it holds them");
    page.state().shows("counter", node(Kind::Nothing, Vec::new()));
    page.state().shows("coach", coach());
    page.step();
    assert!(!says(&page, "More"), "the other one shows nothing");

    let coach_and_more = who("coach", Stands::Instead, PLAYER).also(Stands::Beside, CONTROLS);
    let mut page = page_with(vec![coach_and_more]);
    page.state().shows("coach/also", words("Seven"));
    page.state().shows("coach", coach());
    page.step();
    page.step();
    assert!(says(&page, "Notes") && !says(&page, "More"), "it left out its own");
}

#[test]
fn what_a_tree_draws_later_lies_over_the_original_for_the_pointer() {
    let mut page = page_with(vec![who("draws", Stands::Around, PLAYER)]);
    let mut over = button("Over", 3);
    over.look.width = Some(120.0);
    page.state().shows("draws", node(Kind::Stack, vec![original(), over]));
    page.step();
    let own = page.state().drew(PLAYER).expect("it is held");
    assert_eq!(own, page.state().room, "as large as without it");
    let over = at(&page, "Over");
    assert!(own.contains_rect(over));
    click(&mut page, over.center());
    assert_eq!(page.state().acts(), [3]);
    assert!(page.state().own.clicked.is_empty(), "the click went to what lies over it");
    click(&mut page, own.left_top() + egui::vec2(4.0, own.height() / 2.0));
    assert_eq!(page.state().own.clicked, [PLAYER], "beside it the app's own hears");
}

fn click(page: &mut Page, at: egui::Pos2) {
    page.hover_at(at);
    page.step();
    for pressed in [true, false] {
        let modifiers = egui::Modifiers::NONE;
        let button = egui::PointerButton::Primary;
        page.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
        page.step();
    }
}

#[test]
fn what_stands_beside_an_area_gets_its_side() {
    let mut page = page_with(vec![
        who("below", Stands::Beside, TIMELINE),
        who("line", Stands::Beside, CONTROLS),
    ]);
    let before = page.state().drew(CONTROLS).expect("it is there");
    page.state().shows("below", words("Below"));
    page.state().shows("line", button("Loop", 2));
    page.step();
    let (timeline, controls) = (page.state().drew(TIMELINE), page.state().drew(CONTROLS));
    let (timeline, controls) = (timeline.expect("the timeline"), controls.expect("the controls"));
    assert!(timeline.bottom() <= at(&page, "Below").top());
    assert!(controls.right() < at(&page, "Loop").left(), "at the end of the line");
    assert_eq!(controls.left(), before.left());
    assert_eq!(before.height(), LOW);
}
