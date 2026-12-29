//! What a place shows, and under which name.

use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[derive(Default)]
struct Adds;

impl Addon for Adds {
    fn setup(app: &mut Setup<Self>) {
        app.player_panel("Moments", Self::panel);
        app.clip_menu("Make a video", Self::video);
        app.group_menu("Make a video", Self::video);
        app.every_wall("By map", Self::map, Self::heading);
        app.wall("kovaaks", "By scenario", Self::scenario, Self::heading);
    }
}

impl Adds {
    fn panel(&self, clip: &Clip) -> Option<View> {
        (!clip.moments.is_empty()).then(|| heading("Moments"))
    }

    fn video(&self, _: Vec<Clip>) {}

    fn map(&self, clip: &Clip) -> Option<String> {
        clip.session("map").map(str::to_owned)
    }

    fn scenario(&self, clip: &Clip) -> Option<String> {
        clip.session("scenario").map(str::to_owned)
    }

    fn heading(&self, clips: &[&Clip]) -> Heading {
        Heading::new(format!("{} clips", clips.len()))
    }
}

fn played(game: &str, what: &str, own: &str) -> Clip {
    Clip { session: [(what.to_owned(), own.to_owned())].into(), ..clip(game) }
}

#[test]
fn a_view_that_is_none_leaves_the_place_empty() {
    let mut app = TestApp::<Adds>::new();
    let quiet = app.clip(clip("cs2"));
    let loud = app.clip(Clip { moments: vec![Moment::default()], ..clip("cs2") });
    assert!(app.player_panel(quiet).is_empty());
    assert!(app.player_panel(loud).sees("Moments"));
}

#[test]
fn the_same_words_in_two_places_are_two_contributions() {
    let ids = TestApp::<Adds>::new().setup().contributions.into_iter().map(|own| own.id);
    let ids: Vec<_> = ids.collect();
    assert_eq!(ids, ["moments", "make-a-video", "make-a-video-groupmenu", "by-map", "by-scenario"]);
}

#[test]
fn a_wall_for_every_game_steps_back_for_the_one_of_a_game() {
    let mut app = TestApp::<Adds>::new();
    app.clip(played("cs2", "map", "de_nuke"));
    app.clip(played("kovaaks", "scenario", "Popcorn"));
    assert_eq!(app.wall("cs2")[0].key, "de_nuke");
    assert_eq!(app.wall("kovaaks")[0].key, "Popcorn");
    assert!(app.wall_as("By map", "kovaaks").is_empty());
}
