//! The examples of `regions.md`.

use backspin::prelude::*;
use backspin::region::{Others, Region};

type MatchId = u64;

struct Match {
    id: MatchId,
}

#[derive(Default)]
struct Coach {
    notes: SavedMap<String>,
}

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.wrap(area::PLAYER_CONTROLS, "Key guide", Self::keys);
        app.wrap(area::PLAYER, "Ace", Self::after_an_ace);
        app.replace(area::PLAYER, "Coach", Self::player);
        app.beside("league-of-legends/match", Self::tips);
        app.replace("league-of-legends/match", "Bracket", Self::bracket);
        app.replace(area::LIBRARY_CLIPS, "Table", Self::table);
        app.replace(area::PLAYER_DETAILS, "Details as tabs", Self::details);
        app.beside(area::PLAYER_DETAILS, Self::notes).title("Notes").when(Self::has_notes);
        app.opens("match");
        app.page("matches", "Matches", Self::matches);
    }
}

impl Coach {
    fn keys(&self) -> View {
        column((original(), small("Space plays, I and O set the ends")))
    }

    fn player(&self, clip: &Clip) -> View {
        row((
            column((self.notes(clip), region(area::PLAYER_DETAILS).grow())).width(300.0),
            column((region(area::PLAYER_PICTURE).grow(), region(area::PLAYER_TIMELINE))).grow(),
        ))
    }

    fn notes(&self, clip: &Clip) -> View {
        section("Notes", text(&clip.title))
    }

    fn after_an_ace(&self, clip: &Clip) -> Option<View> {
        let is_ace = clip.moments.iter().any(|own| own.is("ace"));
        is_ace.then(|| column((heading("Ace"), original().grow())))
    }

    fn has_notes(&self, clip: &Clip) -> bool {
        self.notes.get(clip.id.to_string()).is_some()
    }

    fn details(&self) -> View<Others> {
        added().with(original().titled("Clip")).arrange(Arrange::Tabs)
    }

    fn table(&self, wall: &OnWall) -> View {
        list(wall.count, 32.0, |at| wall.clip(at).map(|clip| self.line(&clip)))
    }

    fn line(&self, clip: &Clip) -> View {
        text(&clip.title)
    }

    fn matches(&self) -> View {
        column([self.own_match(&Match { id: 1 })])
    }

    fn own_match(&self, own: &Match) -> View<Region> {
        region("match").about(&own.id).or(self.scoreboard(own))
    }

    fn tabs(&self, own: &Match) -> View<Region> {
        region("match").about(&own.id).arrange(Arrange::Tabs)
    }

    fn columns(&self, own: &Match) -> View<Region> {
        region("match").about(&own.id).arrange(Self::two_columns)
    }

    fn two_columns(&self, parts: &Parts) -> View {
        grid(2, parts.iter().map(|part| column((heading(part.title()), part.view()))))
    }

    fn scoreboard(&self, own: &Match) -> View {
        text(format!("Match {}", own.id))
    }

    fn tips(&self, id: MatchId) -> View {
        text(format!("Tips for {id}"))
    }

    fn bracket(&self, id: MatchId) -> View {
        column((title(format!("Match {id}")), original()))
    }
}

#[test]
fn a_test_sees_what_stands_in_an_area() {
    let mut app = backspin::test::TestApp::<Coach>::new();
    let clip = app.clip(backspin::test::clip("cs2"));
    let player = app.replaced(area::PLAYER, clip);
    assert!(player.sees("Notes"));
    assert!(player.areas().contains(&"backspin/player/picture"));
    assert_eq!(player.leaves_out(), ["backspin/player/controls", "backspin/player/actions"]);
    let bracket = app.replaced("league-of-legends/match", &7);
    assert!(bracket.sees("Match 7"));
}
