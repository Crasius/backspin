//! A League player's evening, from the game's own answers to what they see. The answers have the
//! form of Riot's documented samples; the players and numbers are invented.

use backspin::contract::op::{ClipOp, Op, Target};
use backspin::contract::place::{Place, Subject};
use backspin::contract::view::{Kind, Value};
use backspin::prelude::*;
use backspin::test::{TestApp, clip};
use kit_matches::{InMatch, Kda, MatchEnded, MatchStarted, Matches, Outcome};
use league_of_legends::{League, Prefs};
use serde_json::{Value as Json, json};

const GAME: &str = "league-of-legends";
const BEGAN: Time = Time(1_798_000_000_000);

/// A list of two against two: the user, a friend and two enemies.
fn players(kills: u32, minions: u32) -> Json {
    let one = |champion: &str, name: &str, team: &str, kda: [u32; 3], minions: u32| {
        json!({
            "championName": if champion == "MonkeyKing" { "Wukong" } else { champion },
            "rawChampionName": format!("game_character_displayname_{champion}"),
            "riotId": format!("{name}#EUW"), "summonerName": format!("{name}#EUW"),
            "team": team, "position": "", "level": 9, "isBot": false,
            "scores": { "kills": kda[0], "deaths": kda[1], "assists": kda[2],
                        "creepScore": minions, "wardScore": 3.5 },
            "items": [
                { "itemID": 3340, "displayName": "Stealth Ward", "slot": 6, "consumable": false },
                { "itemID": 3089, "displayName": "Rabadon's Deathcap", "slot": 1, "consumable": false },
                { "itemID": 6655, "displayName": "Luden's Echo", "slot": 0, "consumable": false },
                { "itemID": 2003, "displayName": "Health Potion", "slot": 2, "consumable": true }
            ]
        })
    };
    json!([
        one("Zed", "Enemy One", "ORDER", [2, 5, 0], 90),
        one("MonkeyKing", "Enemy Two", "ORDER", [1, 3, 1], 80),
        one("Ahri", "Me Myself", "CHAOS", [kills, 1, 4], minions),
        one("Jinx", "A Friend", "CHAOS", [4, 2, 6], 120),
    ])
}

fn kill(at: f64, killer: &str, victim: &str, helpers: &[&str]) -> Json {
    json!({ "EventID": 1, "EventName": "ChampionKill", "EventTime": at, "KillerName": killer,
            "VictimName": victim, "Assisters": helpers })
}

fn end(at: f64, result: &str) -> Json {
    json!({ "EventID": 99, "EventName": "GameEnd", "EventTime": at, "Result": result })
}

/// The game answers a round at `second` of the match.
fn round(app: &mut TestApp<League>, second: i64, players: &Json, events: &[Json]) {
    let at = BEGAN + secs(second);
    app.now(at);
    let answers = [
        ("/liveclientdata/activeplayername", json!("Me Myself#EUW")),
        ("/liveclientdata/playerlist", players.clone()),
        ("/liveclientdata/eventdata", json!({ "Events": events })),
        ("/liveclientdata/gamestats", json!({ "gameMode": "CLASSIC", "gameTime": second })),
    ];
    app.addon(|league: &League| {
        for (path, body) in answers {
            league.said(path, body.to_string().as_bytes(), at);
        }
    });
}

/// A clip the recorder cuts at `second` of the match, with moments at these seconds of it.
fn cut(app: &mut TestApp<League>, second: i64, moments: &[(&str, i64)]) -> ClipId {
    app.now(BEGAN + secs(second));
    let from = secs(second - 30);
    let moment = |(kind, at): &(&str, i64)| Moment {
        kind: (*kind).to_owned(),
        at: secs(*at) - from,
        ..Moment::default()
    };
    app.saves_clip(Clip {
        created: BEGAN + from,
        length: secs(30),
        moments: moments.iter().map(moment).collect(),
        ..clip(GAME)
    })
}

fn app() -> TestApp<League> {
    let mut app = TestApp::<League>::named(GAME);
    app.game_starts(GAME);
    app
}

/// Plays one match of ten minutes with a triple kill and leaves its two clips.
fn a_match(app: &mut TestApp<League>, result: &str) -> [ClipId; 2] {
    let mut events = Vec::new();
    round(app, 5, &players(0, 0), &events);
    let quiet = cut(app, 100, &[]);
    events.push(kill(301.0, "Me Myself", "Enemy One", &[]));
    events.push(kill(306.0, "Me Myself", "Enemy Two", &["A Friend"]));
    round(app, 307, &players(2, 40), &events);
    let fight = cut(app, 315, &[("kill", 301), ("kill", 306), ("kill", 314)]);
    // The third is told only after the clip was cut.
    events.push(kill(314.0, "Me Myself", "Enemy One", &[]));
    round(app, 316, &players(3, 41), &events);
    events.push(end(600.0, result));
    round(app, 600, &players(3, 75), &events);
    app.addon(|league: &League| league.said("", b"", BEGAN + secs(602)));
    app.game_ends(GAME);
    [quiet, fight]
}

#[test]
fn the_clips_of_a_match_stand_together_under_champion_score_and_result() {
    let mut app = app();
    let clips = a_match(&mut app, "Win");
    let stranger = app.clip(Clip { created: BEGAN + secs(5_000), ..clip(GAME) });

    let wall = app.wall(GAME);

    assert_eq!(wall.len(), 1, "a clip of no match stays out of it");
    assert!(wall[0].clips.contains(&clips[0]) && wall[0].clips.contains(&clips[1]));
    assert!(!wall[0].clips.contains(&stranger));
    let heading = &wall[0].heading;
    assert_eq!(heading.title, "Ahri");
    assert_eq!(heading.line, "3/1/4 · Summoner's Rift · 10 min");
    assert_eq!((heading.chips[0].text.as_str(), heading.chips[0].tone), ("Victory", Tone::Good));
    assert_eq!(heading.picture, Some(letters("Ahri")), "until its picture is here");
    assert!(heading.pictures.is_empty(), "no letters for items");
    assert!(app.card(stranger).is_none());
}

#[test]
fn a_clip_keeps_the_numbers_of_its_cut_when_the_match_goes_on() {
    let mut app = app();
    let [quiet, fight] = a_match(&mut app, "Win");
    let line = |app: &mut TestApp<League>, clip| app.card(clip).unwrap().line;
    assert_eq!(line(&mut app, quiet), "Ahri 0/1/4 · Victory");
    assert_eq!(line(&mut app, fight), "Ahri 2/1/4 after 5 min · Victory");
    let own = app.clip_now(fight).fact::<InMatch>().unwrap();
    assert_eq!((own.cut.unwrap().kda, own.of.kda), (Kda::new(2, 1, 4), Kda::new(3, 1, 4)));
}

#[test]
fn a_run_of_kills_has_its_name_and_tells_who_fell() {
    let mut app = app();
    let [quiet, fight] = a_match(&mut app, "Win");

    let card = app.card(fight).unwrap();
    assert_eq!(card.title, "Triple kill");
    assert_eq!(app.card(quiet).unwrap().title, "", "nothing to call it by");

    let marks = app.moments(fight);
    let labels: Vec<&str> = marks.iter().map(|mark| mark.moment.label.as_str()).collect();
    assert_eq!(labels, ["Killed Zed", "Double kill", "Triple kill"]);
    let rows = |at: usize| marks[at].detail.as_ref().unwrap().children.clone();
    assert_eq!(rows(0).len(), 1);
    let said: Vec<String> = rows(2).iter().map(|row| row.look.hint.clone()).collect();
    assert_eq!(said, ["Ahri killed Zed", "Ahri killed Wukong", "Ahri killed Zed"]);
}

#[test]
fn a_clip_that_was_cut_without_the_add_on_is_found_by_its_time() {
    let mut app = app();
    // Saved while the add-on was off, and one saved right after the end.
    let early = app.clip(Clip { created: BEGAN + secs(160), length: secs(40), ..clip(GAME) });
    a_match(&mut app, "Lose");
    app.now(BEGAN + secs(630));
    let late = app.saves_clip(Clip { created: BEGAN + secs(585), length: secs(40), ..clip(GAME) });

    let of = |id| app.clip_now(id).fact::<InMatch>().map(|own| own.of.outcome);
    assert_eq!(of(early), Some(Outcome::Lost));
    assert_eq!(of(late), Some(Outcome::Lost));
}

#[test]
fn others_hear_once_that_a_match_began_and_ended() {
    let mut app = app();
    a_match(&mut app, "Win");
    // The game shows its end for a while.
    let events = [end(600.0, "Win")];
    round(&mut app, 600, &players(3, 75), &events);

    assert_eq!(app.published::<MatchStarted>().len(), 1);
    let ended = app.published::<MatchEnded>();
    assert_eq!(ended.len(), 1);
    assert_eq!((ended[0].game.as_str(), ended[0].of.outcome), (GAME, Outcome::Won));
}

#[test]
fn a_pause_or_a_lost_connection_does_not_split_a_match() {
    let mut app = app();
    round(&mut app, 100, &players(0, 10), &[]);
    let kills = [kill(150.0, "Me Myself", "Enemy One", &[])];
    round(&mut app, 151, &players(1, 12), &kills);
    let clip = cut(&mut app, 155, &[("kill", 150)]);
    // Three minutes of pause: the clock of the match stands still, the one on the wall does not.
    for second in [200, 250, 300] {
        app.now(BEGAN + secs(second));
        let at = BEGAN + secs(second);
        app.addon(|league: &League| {
            let stats = json!({ "gameMode": "CLASSIC", "gameTime": 152 }).to_string();
            league.said("/liveclientdata/gamestats", stats.as_bytes(), at);
        });
    }
    // The connection drops and comes back.
    app.addon(|league: &League| league.said("", b"", BEGAN + secs(310)));
    app.now(BEGAN + secs(330));
    round(&mut app, 330, &players(1, 14), &kills);

    app.addon(|_| assert_eq!(Matches::<League>::own().all().len(), 1));
    assert_eq!(app.moments(clip)[0].moment.label, "Killed Zed", "the kill kept its time");
}

#[test]
fn a_match_that_was_left_has_no_result() {
    let mut app = app();
    round(&mut app, 100, &players(0, 10), &[]);
    let clip = cut(&mut app, 160, &[]);
    app.game_ends(GAME);
    assert_eq!(app.wall(GAME)[0].heading.chips, []);
    assert_eq!(app.card(clip).unwrap().line, "Ahri 0/1/4");
}

#[test]
fn the_head_of_the_wall_says_how_the_day_went_once_there_is_more_than_one_match() {
    let head = |app: &mut TestApp<League>| {
        let shown = app.place(&Place::WallHead, Subject::Game(GAME.to_owned()));
        shown.tree().words().join(" ")
    };
    let mut app = app();
    a_match(&mut app, "Win");
    assert_eq!(head(&mut app), "", "its own heading says it");
    let mut app = with_sample();
    assert_eq!(head(&mut app), "Today 2 won, 1 lost All matches");
    app.place(&Place::WallHead, Subject::Game(GAME.to_owned())).click("All matches");
    assert!(app.did().iter().any(|op| matches!(op, Op::Open(Target::Page(id)) if id == "matches")));
}

/// The add-on with the invented fortnight.
fn with_sample() -> TestApp<League> {
    let now = BEGAN;
    let sample = league_of_legends::sample::sample(now);
    TestApp::<League>::with_sample(GAME, sample, now)
}

#[test]
fn the_history_is_searched_narrowed_and_opened() {
    let mut app = with_sample();
    let mut page = app.page("matches");
    assert!(page.sees("14 matches"));
    let first = |tree: &backspin::contract::view::Node| {
        fn list(node: &backspin::contract::view::Node) -> Option<usize> {
            match node.kind {
                Kind::List { .. } => Some(node.children.len()),
                _ => node.children.iter().find_map(list),
            }
        }
        list(tree).unwrap_or(0)
    };
    assert_eq!(first(page.tree()), 14);
    page.types("ahri ranked");
    assert_eq!(first(page.tree()), 2);
    page.types("");
    page.set("Mode", Value::Index(2));
    assert_eq!(first(page.tree()), 1, "ARAM: Mayhem");
    page.set("Mode", Value::Index(0));
    page.types("jinx flex");
    page.click("Jinx");
    for words in ["52 min", "Red team", "Blue team", "Backspin Player", "Kill participation"] {
        assert!(page.sees(words), "{words}");
    }
    page.types("nothing like this");
    assert!(page.sees("No match like this"));
}

#[test]
fn a_match_reads_in_the_users_language_down_to_its_numbers() {
    let mut app = with_sample();
    assert!(app.page("matches").sees("7.7"));
    app.speaks("de");
    let page = app.page("matches");
    for words in ["7,7", "CS pro Minute", "Blaues Team", "14 Matches"] {
        assert!(page.sees(words), "{words}");
    }
}

#[test]
fn the_page_is_one_with_the_matches_of_every_other_game() {
    let app = app();
    let setup = app.setup();
    let page = setup.contributions.iter().find(|own| own.place == Place::Page).unwrap();
    assert_eq!(
        (page.title.as_str(), &page.group),
        ("Matches", &Some(Topic::Named("matches".into())))
    );
}

#[test]
fn a_clip_and_a_heading_lead_to_their_match() {
    let mut app = with_sample();
    let wall = app.wall(GAME);
    app.pick_entry("Show the match", [wall[2].clips[0]]);
    assert!(app.did().iter().any(|op| matches!(op, Op::Open(Target::Page(id)) if id == "matches")));
    let title = wall[2].heading.title.clone();
    assert!(app.page("matches").sees(&title));
    app.pick_in_group(GAME, &wall[0].key, "Copy the result");
    let copied = app.did().iter().rev().find_map(|op| match op {
        Op::Copy(text) => Some(text.as_str()),
        _ => None,
    });
    assert_eq!(copied, Some("Ahri 12/3/9 · Victory · Ranked Solo · 31 min"));
}

#[test]
fn the_invented_fortnight_has_every_way_a_match_can_end() {
    let mut app = with_sample();
    let wall = app.wall(GAME);
    let results: Vec<String> = wall
        .iter()
        .filter_map(|group| group.heading.chips.first())
        .map(|chip| chip.text.clone())
        .collect();
    for result in ["Victory", "Defeat", "2nd place", "7th place"] {
        assert!(results.iter().any(|own| own == result), "{result}");
    }
    app.addon(|_| {
        let all = Matches::<League>::own().all();
        assert!(all.iter().any(|of| of.outcome == Outcome::Remake));
        assert!(all.iter().any(|of| of.outcome == Outcome::Unknown));
    });
    let titles: Vec<String> = wall
        .iter()
        .flat_map(|group| group.clips.clone())
        .filter_map(|clip| app.card(clip).map(|card| card.title))
        .collect();
    for title in ["Penta kill", "Quadra kill", "Triple kill", "Double kill", "Killed Lux"] {
        assert!(titles.iter().any(|own| own == title), "{title}: {titles:?}");
    }
    assert!(
        app.failed().is_empty()
            && app
                .logged()
                .iter()
                .all(|(level, _)| { *level < backspin::contract::message::Level::Warning })
    );
}

#[test]
fn pictures_are_fetched_once_and_a_silent_server_disturbs_nobody() {
    let mut app = app();
    let [_, fight] = a_match(&mut app, "Win");
    assert_eq!(app.failed(), [""; 0], "nobody is told");
    assert_eq!(app.card(fight).unwrap().picture, Some(letters("Ahri")));

    app.answer_http(200, r#"["16.24.1","16.23.1"]"#);
    app.answer_http(200, r#"{"data":{"Ahri":{},"Zed":{},"Jinx":{},"MonkeyKing":{}}}"#);
    for _ in 0..4 {
        app.answer_http(200, "png");
    }
    app.answer_http(200, "png");
    app.answer_http(403, "");
    app.addon(|_| Matches::<League>::own().get_pictures());

    let asked: Vec<&str> = app.requests().iter().map(|request| request.url.as_str()).collect();
    assert!(
        asked.contains(
            &"https://ddragon.leagueoflegends.com/cdn/16.24.1/img/champion/MonkeyKing.png"
        )
    );
    assert!(asked.contains(&"https://ddragon.leagueoflegends.com/cdn/16.24.1/img/item/3089.png"));
    let before = asked.len();
    assert_eq!(app.card(fight).unwrap().picture, Some(media::kept("champion-ahri")));
    assert_eq!(
        app.wall(GAME)[0].heading.pictures.len(),
        1,
        "an item the server has not is left out"
    );
    app.addon(|_| Matches::<League>::own().get_pictures());
    assert_eq!(app.requests().len(), before, "nothing is asked for twice");
}

mod the_client {
    use super::*;

    /// The settings as the user switched them.
    fn switch_on(app: &mut TestApp<League>) {
        app.settings(&Prefs { pictures: false, from_client: true });
    }

    fn answers(app: &mut TestApp<League>) {
        let game = |id: i64, created: Time, queue: i64, stats: Json| {
            json!({ "gameId": id, "gameCreation": created.0, "gameDuration": 600, "queueId": queue,
                    "gameMode": "CLASSIC",
                    "participants": [{ "participantId": 3, "championId": 103, "teamId": 200, "stats": stats }] })
        };
        let won = json!({ "win": true, "kills": 3, "deaths": 1, "assists": 4, "item0": 6655,
                          "totalDamageDealtToChampions": 32_449, "totalMinionsKilled": 75 });
        let remake = json!({ "win": false, "gameEndedInEarlySurrender": true });
        let seen = game(7, BEGAN - secs(90), 420, won.clone());
        let before = game(6, BEGAN - mins(200), 440, remake);
        app.file("riot:league_of_legends", "lockfile", "LeagueClient:1:1713:hush-hush:https");
        app.answer_http(200, json!({ "puuid": "p-me_1" }).to_string());
        app.answer_http(
            200,
            json!({ "games": { "games": [seen, { "gameId": 5 }, before] } }).to_string(),
        );
        app.answer_http(200, r#"[{"id":103,"name":"Ahri","alias":"Ahri"}]"#);
        app.answer_http(200, r#"[{"id":6655,"name":"Luden's Echo"}]"#);
        let mut whole = game(7, BEGAN - secs(90), 420, won);
        whole["participants"].as_array_mut().unwrap().push(json!({
            "participantId": 8, "championId": 103, "teamId": 100, "stats": { "kills": 2 } }));
        whole["participantIdentities"] = json!([
            { "participantId": 3, "player": { "gameName": "Me Myself" } },
            { "participantId": 8, "player": { "gameName": "Somebody Else" } }]);
        app.answer_http(200, whole.to_string());
        app.answer_http(404, "");
    }

    #[test]
    fn is_left_alone_until_the_user_wants_it() {
        let mut app = app();
        app.file("riot:league_of_legends", "lockfile", "LeagueClient:1:1713:hush-hush:https");
        a_match(&mut app, "Win");
        assert!(app.did().iter().all(|op| !matches!(op, Op::ReadFile { .. })));
        assert!(app.requests().iter().all(|request| !request.url.contains("127.0.0.1")));
    }

    #[test]
    fn adds_the_queue_the_damage_and_the_matches_from_before() {
        let mut app = app();
        let clips = a_match(&mut app, "Win");
        let old = app.clip(Clip { created: BEGAN - mins(195), length: secs(30), ..clip(GAME) });
        answers(&mut app);

        switch_on(&mut app);

        let wall = app.wall(GAME);
        assert_eq!(wall.len(), 2);
        assert_eq!(wall[0].heading.line, "3/1/4 · Ranked Solo · 10 min");
        assert_eq!(wall[1].clips, [old]);
        assert_eq!(wall[1].heading.chips[0].text, "Remake");
        assert_eq!(app.card(clips[1]).unwrap().title, "Triple kill", "what the game told stays");
        let page = app.page("matches");
        for words in ["32.4k", "Somebody Else"] {
            assert!(page.sees(words), "{words}");
        }
        let first = app.requests().into_iter().find(|request| request.url.contains("127.0.0.1"));
        let first = first.unwrap();
        assert_eq!(first.url, "https://127.0.0.1:1713/lol-summoner/v1/current-summoner");
        assert!(first.root.as_ref().unwrap().contains("BEGIN CERTIFICATE"));
    }

    #[test]
    fn its_password_is_neither_logged_nor_kept() {
        let mut app = app();
        a_match(&mut app, "Win");
        answers(&mut app);
        switch_on(&mut app);
        let secret = |text: &str| text.contains("hush") || text.contains("cmlvd");
        assert!(app.logged().iter().all(|(_, line)| !secret(line)));
        let writes = app.did().iter().filter(|op| {
            matches!(op, Op::Save { .. } | Op::Clips(ClipOp::SetFacts { .. }) | Op::Tell { .. })
        });
        assert!(writes.map(|op| format!("{op:?}")).all(|write| !secret(&write)));
    }

    #[test]
    fn a_client_that_does_not_run_is_said_once_when_it_is_switched_on() {
        let mut app = app();
        switch_on(&mut app);
        assert_eq!(app.failed(), [""; 0]);
        let told = app.did().iter().filter(|op| matches!(op, Op::Tell { .. })).count();
        assert_eq!(told, 1);
    }
}
