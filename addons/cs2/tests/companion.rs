//! A match of Counter-Strike 2, from the game's posts to what the user sees.

use backspin::prelude::*;
use backspin::test::{TestApp, clip};
use cs2::Cs2;
use kit_matches::{MatchEnded, Matches, Outcome};
use serde_json::json;

const GAME: &str = "cs2";
const BEGAN: Time = Time(1_798_000_000_000);

/// A post `minute` minutes in, about the account `who`; the user's is `me`.
fn post(
    app: &mut TestApp<Cs2>,
    minute: i64,
    phase: &str,
    (who, side): (&str, &str),
    kda: [i64; 3],
    (ct, t): (u32, u32),
) {
    let body = json!({
        "provider": { "appid": 730, "steamid": "me" },
        "map": { "mode": "competitive", "name": "de_dust2", "phase": phase,
                 "team_ct": { "score": ct }, "team_t": { "score": t } },
        "player": { "steamid": who, "team": side,
                    "match_stats": { "kills": kda[0], "deaths": kda[1], "assists": kda[2], "mvps": 1 } }
    });
    let at = BEGAN + mins(minute);
    app.now(at);
    app.addon(|cs2: &Cs2| cs2.said(body.to_string().as_bytes(), at));
}

fn cut(app: &mut TestApp<Cs2>, minute: i64) -> ClipId {
    app.now(BEGAN + mins(minute) + secs(30));
    app.saves_clip(Clip { created: BEGAN + mins(minute), ..clip(GAME) })
}

fn app() -> TestApp<Cs2> {
    let mut app = TestApp::<Cs2>::named(GAME);
    app.game_starts(GAME);
    app
}

#[test]
fn a_match_has_its_map_its_score_and_the_users_own_numbers() {
    let mut app = app();
    post(&mut app, 0, "warmup", ("me", "CT"), [9, 9, 9], (0, 0));
    assert!(!app.has_page("matches"), "nothing to look back at");
    post(&mut app, 1, "live", ("me", "CT"), [0, 0, 0], (0, 0));
    let first = cut(&mut app, 5);
    post(&mut app, 10, "live", ("me", "CT"), [11, 7, 2], (7, 5));
    // Dead, and watching somebody with other numbers on the other side.
    post(&mut app, 11, "live", ("friend", "T"), [30, 1, 0], (7, 6));
    post(&mut app, 15, "live", ("me", "T"), [14, 9, 2], (6, 9));
    let second = cut(&mut app, 18);
    post(&mut app, 24, "gameover", ("me", "T"), [21, 13, 4], (8, 13));
    // The last screen stays for a while.
    post(&mut app, 25, "gameover", ("me", "T"), [21, 13, 4], (8, 13));

    assert!(app.has_page("matches"));
    let wall = app.wall(GAME);
    assert_eq!(wall.len(), 1);
    assert_eq!(wall[0].clips, [second, first]);
    let heading = &wall[0].heading;
    assert_eq!(
        (heading.title.as_str(), heading.line.as_str()),
        ("Dust2", "21/13/4 · Competitive · 23 min")
    );
    assert_eq!(heading.chips[0].text, "Victory 13-8");
    assert_eq!(app.published::<MatchEnded>().len(), 1);

    // The match stays as it was written, and reads in the user's language.
    app.speaks("de");
    let heading = &app.wall(GAME)[0].heading;
    assert_eq!(heading.line, "21/13/4 · Wettkampf · 23 min");
    assert_eq!(heading.chips[0].text, "Sieg 13-8");
}

#[test]
fn the_same_map_again_is_another_match() {
    let mut app = app();
    post(&mut app, 1, "live", ("me", "CT"), [0, 0, 0], (0, 0));
    post(&mut app, 10, "gameover", ("me", "CT"), [12, 15, 3], (6, 13));
    post(&mut app, 13, "live", ("me", "CT"), [0, 0, 0], (0, 0));
    post(&mut app, 20, "live", ("me", "CT"), [4, 2, 0], (3, 1));
    app.game_ends(GAME);
    app.addon(|_| {
        let all = Matches::<Cs2>::own().all();
        let outcomes: Vec<Outcome> = all.iter().map(|of| of.outcome).collect();
        assert_eq!(outcomes, [Outcome::Unknown, Outcome::Lost]);
        assert_eq!(all[0].result().as_deref(), Some("3-1"), "left early, with its last score");
    });
}

#[test]
fn the_invented_matches_have_a_draw_and_a_mode_without_rounds() {
    let sample = cs2::sample::sample(BEGAN);
    let mut app = TestApp::<Cs2>::with_sample(GAME, sample, BEGAN);
    let results: Vec<Option<String>> = app
        .wall(GAME)
        .iter()
        .map(|group| group.heading.chips.first().map(|chip| chip.text.clone()))
        .collect();
    assert_eq!(results.len(), 8);
    for result in [Some("Victory 13-8"), Some("Defeat 11-13"), Some("Draw 15-15"), None] {
        assert!(results.iter().any(|own| own.as_deref() == result), "{result:?}");
    }
    assert!(app.page("matches").sees("8 matches"));
}
