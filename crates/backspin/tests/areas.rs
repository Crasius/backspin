//! An add-on beside, around and instead of an area of the app, and of a region of another add-on.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "views are methods that take what they are handed, as in any add-on"
)]

use backspin::contract::place::Stands;
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[data]
struct MatchId(String);

/// A player of its own, a line around the controls, and a button in them.
#[derive(Default)]
struct Coach;

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.replace(area::PLAYER, "Coach", Self::player);
        app.wrap(area::PLAYER_CONTROLS, "Key guide", Self::keys);
        app.beside(area::PLAYER_CONTROLS, Self::again);
        app.wrap(area::QUICK, "Greeting", Self::greeting);
        app.replace(area::LIBRARY, "List", Self::list);
        app.wrap(area::LIBRARY_SELECTION, "Length", Self::length);
        app.replace("league-of-legends/match", "Bracket", Self::bracket);
    }
}

impl Coach {
    fn player(&self, clip: &Clip) -> Option<View> {
        let is_long = clip.length > secs(5);
        is_long.then(|| {
            row((
                text(format!("Notes on {}", clip.title)),
                column((region(area::PLAYER_PICTURE).grow(), region("backspin/player/timeline"))),
            ))
        })
    }

    fn keys(&self) -> View {
        column((original(), small("Space plays")))
    }

    fn again(&self, clip: &Clip) -> View {
        text(format!("Again: {}", clip.title))
    }

    fn greeting(&self) -> View {
        column(("Good evening", original()))
    }

    fn list(&self, wall: &OnWall) -> View {
        let head = text(format!("{} of {} clips", wall.count, wall.all));
        column((head, list(wall.count, 20.0, |at| wall.clip(at).map(|clip| text(&*clip.title)))))
    }

    fn length(&self, clips: &[Clip]) -> View {
        column((text(format!("{} picked", clips.len())), original()))
    }

    fn bracket(&self, id: MatchId) -> View {
        column((text(format!("Bracket of {}", id.0)), original()))
    }
}

/// The same by the names of the areas.
#[derive(Default)]
struct ByName;

impl Addon for ByName {
    fn setup(app: &mut Setup<Self>) {
        app.replace("backspin/player", "Own", Self::player);
        app.wrap(format!("backspin/{}", "quick"), "Own", Self::quick);
    }
}

impl ByName {
    fn player(&self, clip: &Clip) -> View {
        text(clip.title.clone())
    }

    fn quick(&self) -> View {
        original()
    }
}

/// Puts areas where they cannot stand.
#[derive(Default)]
struct Lost;

impl Addon for Lost {
    fn setup(app: &mut Setup<Self>) {
        app.replace(area::PLAYER, "Lost", Self::player);
        app.wrap(area::PLAYER_CONTROLS, "Rude", Self::rude);
        app.wrap(area::PLAYER, "Twice", Self::twice);
        app.page("page", "Page", Self::page);
        app.page("closed", "Closed", Self::closed);
        app.opens("cs2/match");
    }
}

impl Lost {
    fn player(&self) -> View {
        column((
            region(area::LIBRARY_RAIL),
            region("backspin/player/pictures"),
            region(area::PLAYER_DETAILS).about(&7).or("Mine"),
        ))
    }

    fn page(&self) -> View {
        column((original(), region(area::PLAYER_PICTURE), "Page"))
    }

    fn closed(&self) -> View {
        region("notes").or("Notes").into_view()
    }

    fn rude(&self) -> View {
        text("Me")
    }

    fn twice(&self) -> View {
        column((original(), region(area::PLAYER_ACTIONS)))
    }
}

/// Puts things into its views more than once.
#[derive(Default)]
struct Echo;

impl Addon for Echo {
    fn setup(app: &mut Setup<Self>) {
        app.replace(area::PLAYER, "Two pictures", Self::player);
        app.wrap(area::QUICK, "Two originals", Self::quick);
    }
}

impl Echo {
    fn player(&self) -> View {
        column((region(area::PLAYER_PICTURE), region(area::PLAYER_PICTURE)))
    }

    fn quick(&self) -> View {
        column((original(), original()))
    }
}

#[derive(Default)]
struct League;

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.opens("match");
        app.page("match", "Match", Self::own_match);
    }
}

impl League {
    fn own_match(&self) -> View {
        region("match").about(&MatchId("EUW1_7".into())).or("Scoreboard").into_view()
    }
}

#[test]
fn a_replacement_puts_the_parts_of_the_area_where_it_wants_them() {
    let mut app = TestApp::<Coach>::new();
    let ace = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });
    let player = app.replaced(area::PLAYER, ace);
    assert!(player.sees("Notes on Ace"));
    assert_eq!(player.areas(), ["backspin/player/picture", "backspin/player/timeline"]);
    let left = ["backspin/player/controls", "backspin/player/details", "backspin/player/actions"];
    assert_eq!(player.leaves_out(), left);
    assert!(!player.has_original());

    let short = app.clip(Clip { length: secs(3), ..clip("cs2") });
    assert!(app.replaced(area::PLAYER, short).is_empty(), "the app's own stands there then");
}

#[test]
fn a_wrap_has_the_original_in_it_and_leaves_nothing_out() {
    let mut app = TestApp::<Coach>::new();
    let clip = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });
    let keys = app.wrapped(area::PLAYER_CONTROLS, clip);
    assert!(keys.has_original() && keys.sees("Space plays"));
    assert_eq!(keys.leaves_out(), [""; 0]);
    assert!(app.beside(area::PLAYER_CONTROLS, clip).sees("Again: Ace"));
}

#[test]
fn a_method_takes_what_its_area_is_about() {
    let mut app = TestApp::<Coach>::new();
    let clips = [app.clip(clip("cs2")), app.clip(clip("cs2"))];
    assert!(app.wrapped(area::QUICK, ()).sees("Good evening"));
    assert!(app.replaced(area::LIBRARY, "cs2").sees("2 of 2 clips"));
    assert!(app.wrapped(area::LIBRARY_SELECTION, clips).sees("2 picked"));

    let mut app = TestApp::<ByName>::new();
    let ace = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });
    assert!(app.replaced("backspin/player", ace).sees("Ace"));
    assert!(app.wrapped("backspin/quick", ()).has_original());
}

#[test]
fn a_region_of_another_add_on_has_what_stands_there_by_itself() {
    let mut league = TestApp::<League>::named("league-of-legends");
    let page = league.page("match").tree().clone();
    assert_eq!(page.words(), ["Scoreboard"]);
    let mut coach = TestApp::<Coach>::new();
    let bracket = coach.fills(&page).expect("it replaces the match");
    assert!(bracket.sees("Bracket of EUW1_7") && bracket.has_original());
}

#[test]
fn what_an_add_on_adds_says_how_it_stands_there() {
    let app = TestApp::<Coach>::new();
    let setup = app.setup();
    assert_eq!(setup.problems(), [""; 0]);
    let added: Vec<_> =
        setup.contributions.iter().map(|own| (own.id.as_str(), own.stands)).collect();
    assert_eq!(added[0], ("replace-backspin-player-player", Stands::Instead));
    assert_eq!(added[1], ("wrap-backspin-player-controls-keys", Stands::Around));
    assert_eq!(added[2], ("beside-backspin-player-controls-again", Stands::Beside));
}

#[test]
fn an_area_stands_only_in_what_it_lies_in() {
    let mut app = TestApp::<Lost>::new();
    let clip = app.clip(clip("cs2"));
    let player = app.replaced(area::PLAYER, clip);
    assert_eq!(player.areas(), ["backspin/player/details"]);
    assert_eq!(player.text(), "");
    assert_eq!(app.page("page").text(), "Page");
    assert_eq!(app.page("closed").text(), "Notes");
    app.wrapped(area::PLAYER_CONTROLS, clip);
    app.wrapped(area::PLAYER, clip);
    let said: Vec<&str> = app.logged().iter().map(|(_, line)| line.as_str()).collect();
    for (at, words) in [
        "`cs2/match` is a place of `cs2`",
        "`backspin/library/rail` does not lie in `backspin/player`",
        "`backspin/player/pictures` is no area of Backspin",
        "`backspin/player/details` belongs to whoever opens it, and `.about(..)`",
        "`original()` is what an area showed before",
        "`backspin/player/picture` is a place of `backspin`",
        "`notes` is not opened to others, who cannot stand in it: write `app.opens(\"notes\")`",
        "`backspin/player/controls` is wrapped by a view without `original()`",
        "`backspin/player/actions` stands in `original()` already",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(said.get(at).is_some_and(|own| own.starts_with(words)), "{words}: {said:#?}");
    }
}

#[test]
fn what_stands_in_a_view_twice_is_said_to_the_author() {
    let mut app = TestApp::<Echo>::new();
    let clip = app.clip(clip("cs2"));
    app.replaced(area::PLAYER, clip);
    app.wrapped(area::QUICK, ());
    let said: Vec<&str> = app.logged().iter().map(|(_, line)| line.as_str()).collect();
    let twice = "stands in this view twice, and only the first one is shown";
    let told = [format!("`backspin/player/picture` {twice}"), format!("`original()` {twice}")];
    assert_eq!(said, told);
}

#[test]
fn a_region_of_another_add_on_is_looked_at_by_what_that_says_it_is_about() {
    let mut app = TestApp::<Coach>::new();
    let id = MatchId("EUW1_7".into());
    assert!(app.replaced("league-of-legends/match", &id).sees("Bracket of EUW1_7"));
}
