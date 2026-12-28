//! Who killed whom in a League match and what the player built, copied once from the client on this
//! PC: one file by the client's number of the match.
//!
//! **Where a match's kills stand in a clip.** The client counts from the start of the game, a clip
//! from its own first frame, and nothing states the loading screen between them. The clips' own
//! markers do: the kills, deaths and assists they saw lie in the same pattern ([`offset`]).
//!
//! **Runs.** The client's times give each of the player's kills its number in its run
//! ([`Feed::runs`]): for the 200 players of 20 real matches, exactly the double to penta kills the
//! client's statistics count. They hold also where the clip starts inside a run.
//!
//! **Deadlock** has the same file from another source ([`crate::deadlock`]). There the start of the
//! match is known by the clock, so no pattern is needed, but its times are whole seconds.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use bsp_addon::message::slot;
use bsp_model::clip::streaks;
use bsp_model::time::TimeSpan;
use bsp_store::atomic::write_json;
use serde::{Deserialize, Serialize};

use crate::build::{self, Build, Shelf};
use crate::clips::Clip;
use crate::deadlock;
use crate::portraits;
use crate::told::Known;

/// How far a marker and its kill may lie apart, in milliseconds (our own bound: 615 of the 619
/// markers of 15 real matches lay within 70).
const NEAR: i64 = 250;
/// How much later than Deadlock's whole second the screen shows a kill, and how far a marker and
/// its kill may then lie apart, in milliseconds (our own: five kills of a real match lay 0.3 to
/// 1.3 s later).
const LATER: i64 = 800;
const NEAR_SECONDS: i64 = 2_000;
/// A millisecond in a marker's 100 ns units.
const MILLI: i64 = 10_000;

/// A match's kills the player had a part in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feed {
    /// The names of the champions in it, by id.
    pub names: BTreeMap<i64, String>,
    /// In time order.
    pub fights: Vec<Fight>,
    /// `None` in a file from before builds were kept, or copied without the client's lists.
    #[serde(default)]
    pub build: Option<Build>,
}

/// One kill. The numbers are champions' ids.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fight {
    /// Milliseconds since the start of the game.
    pub at: i64,
    /// What it was to the player, in a marker's kind: `kill`, `death` or `assist`.
    pub kind: String,
    /// `None` for a turret or a minion.
    pub killer: Option<i64>,
    pub victim: i64,
    pub assists: Vec<i64>,
}

type Get<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// The kills of the match `game`, if they are in the add-on's `folder`.
pub fn of(folder: &Path, game: i64) -> Option<Feed> {
    serde_json::from_slice(&std::fs::read(file(folder, game)).ok()?).ok()
}

/// Writes `feed` as the kills of the match `game` into `folder`.
pub fn keep(folder: &Path, game: i64, feed: &Feed) -> io::Result<()> {
    write_json(&file(folder, game), feed)
}

/// Copies the kills and builds of `games` (a match and the player's number in it) that are not in
/// `folder` yet; the matches that did not read.
pub fn fetch(
    folder: &Path,
    games: Vec<(i64, i64)>,
    (names, shelf): (&HashMap<i64, String>, Option<&Shelf>),
    get: Get<'_>,
) -> Vec<(i64, i64)> {
    let copy = |(game, me): (i64, i64)| {
        let players = get(&format!("/lol-match-history/v1/games/{game}"))?;
        let timeline = get(&format!("/lol-match-history/v1/game-timelines/{game}"))?;
        let feed =
            read(&players, &timeline, me, (names, shelf)).map_err(|error| error.to_string())?;
        keep(folder, game, &feed).map_err(|error| error.to_string())
    };
    let is_missing = |of: &(i64, i64)| {
        let is_whole = |feed: Feed| feed.build.is_some() || shelf.is_none();
        let is_here = self::of(folder, of.0).is_some_and(is_whole);
        let copied = if is_here { Ok(()) } else { copy(*of) };
        copied.inspect_err(|error| tracing::info!("A match's kills did not read: {error}")).is_err()
    };
    games.into_iter().filter(is_missing).collect()
}

/// The kills in `timeline` that the player `me` had a part in, by the champions of `players`.
fn read(
    players: &[u8],
    timeline: &[u8],
    me: i64,
    (names, shelf): (&HashMap<i64, String>, Option<&Shelf>),
) -> serde_json::Result<Feed> {
    let players: Players = serde_json::from_slice(players)?;
    let timeline: Timeline = serde_json::from_slice(timeline)?;
    let champion = |player: i64| {
        players
            .participants
            .iter()
            .find(|one| one.participant_id == player)
            .map(|one| one.champion_id)
    };
    let mut fights: Vec<Fight> = Vec::new();
    for event in timeline.frames.into_iter().flat_map(|frame| frame.events) {
        let assists = &event.assisting_participant_ids;
        let kind = match () {
            () if event.kind != "CHAMPION_KILL" => continue,
            () if event.killer_id == me => "kill",
            () if event.victim_id == me => "death",
            () if assists.contains(&me) => "assist",
            () => continue,
        };
        let Some(victim) = champion(event.victim_id) else { continue };
        fights.push(Fight {
            at: event.timestamp,
            kind: kind.to_owned(),
            killer: champion(event.killer_id),
            victim,
            assists: assists.iter().filter_map(|player| champion(*player)).collect(),
        });
    }
    fights.sort_by_key(|fight| fight.at);
    let with_name = |id: i64| Some((id, names.get(&id)?.clone()));
    let names = fights.iter().flat_map(Fight::champions).filter_map(with_name).collect();
    let own = players.participants.iter().find(|one| one.participant_id == me);
    let build = own.zip(shelf).map(|(own, shelf)| build::read(&own.stats, shelf));
    Ok(Feed { names, fights, build })
}

impl Feed {
    /// The number of each of [`Self::fights`] in the player's run it is of; 0 for no kill of theirs.
    fn runs(&self) -> Vec<u8> {
        let is_own = |fight: &&Fight| fight.kind == "kill";
        let own = self.fights.iter().filter(is_own).map(|fight| TimeSpan::from_millis(fight.at));
        let mut own = streaks::in_a_row(&own.collect::<Vec<_>>()).into_iter();
        let mut number = || own.next().and_then(|run| u8::try_from(run).ok()).unwrap_or_default();
        self.fights.iter().map(|fight| if is_own(&fight) { number() } else { 0 }).collect()
    }
}

/// The kills the clip of `feed` shows, each with its number in the run the game counted.
pub fn runs_of(feed: &slot::Feed) -> Vec<(TimeSpan, usize)> {
    let shown = feed.kills.iter().filter(|kill| !kill.marker.is_empty() && kill.run > 0);
    shown.map(|kill| (TimeSpan::from_hns(kill.at), kill.run.into())).collect()
}

/// The name of the best run the clip of `feed` shows, of two kills or more.
pub fn best_run(feed: &slot::Feed) -> Option<&'static str> {
    let shown = feed.kills.iter().filter(|kill| !kill.marker.is_empty());
    let best = shown.map(|kill| kill.run).max().filter(|run| *run > 1)?;
    Some(streaks::league_name(best.into()).trim_end_matches('!'))
}

/// Whether the kills of `clip`'s match are still to come.
pub fn is_due(clip: &Clip, known: &Known) -> bool {
    game(clip, known).is_some_and(|of| self::of(of.folder, of.id).is_none())
}

/// What the player built in `clip`'s match, once it was copied, and the folder of its pictures.
pub fn build_of<'a>(clip: &Clip, known: &'a Known) -> Option<(Build, &'a Path)> {
    let game = game(clip, known)?;
    Some((of(game.folder, game.id)?.build?, game.folder))
}

/// A match whose kills are kept or to come.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Of<'a> {
    folder: &'a Path,
    /// The game's number of it.
    id: i64,
    /// When it began by the clock, where that is known well enough to place its kills.
    began: Option<i64>,
}

/// `clip`'s match, if its game tells the kills.
fn game<'a>(clip: &Clip, known: &'a Known) -> Option<Of<'a>> {
    let game = clip.sidecar.game.as_str();
    if game == deadlock::GAME.id {
        let found = known.deadlock.of_clip(clip.played?)?;
        let folder = known.deadlock.folder();
        return Some(Of { folder, id: found.id, began: Some(found.started) });
    }
    let found = known.league.of_clip(clip.played.filter(|_| game == game_league::GAME.id)?)?;
    Some(Of { folder: known.league.folder(), id: found.game?.0, began: None })
}

impl Fight {
    fn champions(&self) -> impl Iterator<Item = i64> {
        self.killer.into_iter().chain([self.victim]).chain(self.assists.iter().copied())
    }
}

#[derive(Deserialize)]
struct Players {
    participants: Vec<Player>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Player {
    participant_id: i64,
    champion_id: i64,
    #[serde(default)]
    stats: serde_json::Value,
}

#[derive(Deserialize)]
struct Timeline {
    frames: Vec<Frame>,
}

#[derive(Deserialize)]
struct Frame {
    events: Vec<Event>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    timestamp: i64,
    killer_id: i64,
    victim_id: i64,
    assisting_participant_ids: Vec<i64>,
}

/// What to add to a time of `fights` to get the time of the same event in `events`, each a marker's
/// kind and time: where the most of them meet. `None` when fewer than two do, or as many elsewhere.
pub fn offset(events: &[(&str, i64)], fights: &[Fight]) -> Option<i64> {
    let mut apart: Vec<i64> = Vec::new();
    for (kind, at) in events {
        apart.extend(fights.iter().filter(|fight| fight.kind == *kind).map(|fight| at - fight.at));
    }
    apart.sort_unstable();
    let met = |from: &i64| {
        let first = apart.partition_point(|by| by < from);
        apart.get(first..apart.partition_point(|by| *by <= from + NEAR)).unwrap_or_default()
    };
    let best = apart.iter().map(met).max_by_key(|met| met.len()).filter(|met| met.len() > 1)?;
    let (first, last) = (*best.first()?, *best.last()?);
    let is_elsewhere = |from: &&i64| **from > last || **from + NEAR < first;
    let is_only = !apart.iter().filter(is_elsewhere).any(|from| met(from).len() >= best.len());
    is_only.then(|| best.get(best.len() / 2).copied()).flatten()
}

/// The place of the fight each of `events` stands for, with `offset` between them and `near` at
/// most beside it.
pub fn pairs(
    events: &[(&str, i64)],
    fights: &[Fight],
    (offset, near): (i64, i64),
) -> Vec<Option<usize>> {
    let mut left: Vec<(usize, &Fight)> = fights.iter().enumerate().collect();
    let mut pair = |(kind, at): &(&str, i64)| {
        let apart = |fight: &Fight| (fight.at + offset - at).abs();
        let fits = |(_, (_, fight)): &(usize, &(usize, &Fight))| {
            fight.kind == *kind && apart(fight) <= near
        };
        let nearest = left.iter().enumerate().filter(fits);
        let nearest = nearest.min_by_key(|(_, (_, fight))| apart(fight))?.0;
        Some(left.remove(nearest).0)
    };
    events.iter().map(&mut pair).collect()
}

/// The kills behind the markers of each of `clips`, by the clip's id.
pub fn of_clips<'a>(clips: &'a [Clip], known: &Known) -> HashMap<&'a str, slot::Feed> {
    let mut of_match: BTreeMap<Of<'_>, Vec<&Clip>> = BTreeMap::new();
    for clip in clips {
        if let Some(game) = game(clip, known) {
            of_match.entry(game).or_default().push(clip);
        }
    }
    let mut feeds = HashMap::new();
    for (game, clips) in of_match {
        let Some(feed) = of(game.folder, game.id) else { continue };
        // The match's place by all its clips together: a clip of one kill tells none alone.
        let seen = clips.iter().filter(|clip| !clip.is_edit()).filter_map(|clip| wall(clip));
        let by_pattern = |events: &[_]| offset(events, &feed.fights).map(|by| (by, NEAR));
        let match_by = match game.began {
            Some(began) => Some((began + LATER, NEAR_SECONDS)),
            None => by_pattern(&seen.flatten().collect::<Vec<_>>()),
        };
        for clip in clips {
            let markers = markers(clip);
            let in_file = || markers.iter().map(|(kind, at)| (*kind, at / MILLI)).collect();
            let wall = wall(clip);
            let by = match_by.filter(|_| wall.is_some());
            let events: Vec<_> = wall.unwrap_or_else(in_file);
            let Some(by) = by.or_else(|| by_pattern(&events)) else { continue };
            let pairs = markers.into_iter().zip(pairs(&events, &feed.fights, by));
            let kills = pairs.filter_map(|(marker, fight)| Some((marker, fight?)));
            feeds.insert(clip.id.as_str(), told(kills, &feed, game.folder));
        }
    }
    feeds
}

/// The kinds of [`markers`] and when they were played, in milliseconds since the Unix epoch; `None`
/// for an edit that does not say.
fn wall(clip: &Clip) -> Option<Vec<(&str, i64)>> {
    let played = |(kind, at)| Some((kind, clip.wall(TimeSpan::from_hns(at))?));
    markers(clip).into_iter().map(played).collect()
}

/// The kinds and times of `clip`'s kills, deaths and assists, in time order.
fn markers(clip: &Clip) -> Vec<(&str, i64)> {
    let markers = clip.sidecar.markers.iter();
    let mut markers: Vec<_> = markers
        .map(|marker| (marker.kind.as_str(), marker.at.as_hns()))
        .filter(|(kind, _)| ["kill", "death", "assist"].contains(kind))
        .collect();
    markers.sort_by_key(|(_, at)| *at);
    markers
}

/// `kills` of `feed` by their places in it, each with its marker, in the words of the app. The kills
/// that led up to one stand before it, also where the clip does not show them.
fn told<'a>(
    kills: impl Iterator<Item = ((&'a str, i64), usize)>,
    feed: &Feed,
    folder: &Path,
) -> slot::Feed {
    let runs = feed.runs();
    let numbered: Vec<(usize, &Fight, u8)> = feed
        .fights
        .iter()
        .zip(runs)
        .enumerate()
        .map(|(at, (fight, run))| (at, fight, run))
        .collect();
    let mut ids: Vec<i64> = Vec::new();
    // A match has far fewer champions than a byte counts.
    let mut place = |id: i64| {
        let known = ids.iter().position(|one| *one == id);
        let place = known.unwrap_or_else(|| {
            ids.push(id);
            ids.len() - 1
        });
        u8::try_from(place).unwrap_or(u8::MAX)
    };
    let mut kill = |marker: &str, at, fight: &Fight, run| slot::FeedKill {
        marker: marker.to_owned(),
        at,
        run,
        killer: fight.killer.map(&mut place),
        victim: place(fight.victim),
        assists: fight.assists.iter().map(|id| place(*id)).collect(),
    };
    let mut told = Vec::new();
    // The place after the last of the player's kills told.
    let mut next = 0;
    for ((marker, at), index) in kills {
        let Some((_, fight, run)) = numbered.get(index).copied() else { continue };
        if run > 0 {
            let before = numbered.get(..index).unwrap_or_default().iter().rev();
            let led = before.filter(|(.., run)| *run > 0).take(usize::from(run - 1));
            let mut led: Vec<_> = led.filter(|(index, ..)| *index >= next).collect();
            led.reverse();
            told.extend(led.into_iter().map(|(_, fight, run)| kill("", at, fight, *run)));
            next = index + 1;
        }
        told.push(kill(marker, at, fight, run));
    }
    let person = |id: i64| slot::Portrait {
        file: portraits::file(folder, id),
        words: feed.names.get(&id).cloned().unwrap_or_default(),
    };
    slot::Feed { people: ids.into_iter().map(person).collect(), kills: told }
}

fn file(folder: &Path, game: i64) -> PathBuf {
    folder.join("feeds").join(format!("{game}.json"))
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;

    use super::*;

    pub fn fight(kind: &str, at: i64, victim: i64) -> Fight {
        Fight { at, kind: kind.to_owned(), killer: Some(1), victim, assists: Vec::new() }
    }

    #[test]
    fn the_kills_of_a_match_are_copied_once_with_the_champions() {
        let folder = std::env::temp_dir().join(format!("bsp-feeds-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        let asked = RefCell::new(0);
        let get = |path: &str| {
            *asked.borrow_mut() += 1;
            let body = match path {
                "/lol-match-history/v1/games/7" => {
                    r#"{"participants":[{"participantId":1,"championId":29,
                         "stats":{"playerAugment1":1141,"totalDamageDealtToChampions":32449}},
                        {"participantId":2,"championId":22},{"participantId":3,"championId":99}]}"#
                }
                "/lol-match-history/v1/game-timelines/7" => {
                    r#"{"frames":[{"events":[]},{"events":[
                        {"type":"BUILDING_KILL","timestamp":5},
                        {"type":"CHAMPION_KILL","timestamp":9000,"killerId":0,"victimId":1,
                         "assistingParticipantIds":[]},
                        {"type":"CHAMPION_KILL","timestamp":4000,"killerId":1,"victimId":2,
                         "assistingParticipantIds":[3]},
                        {"type":"CHAMPION_KILL","timestamp":5000,"killerId":3,"victimId":2,
                         "assistingParticipantIds":[]},
                        {"type":"CHAMPION_KILL","timestamp":6000,"killerId":3,"victimId":2,
                         "assistingParticipantIds":[1]}]}]}"#
                }
                _ => return Err("404".to_owned()),
            };
            Ok(body.as_bytes().to_vec())
        };
        let names = [(29, "Twitch"), (22, "Ashe"), (99, "Lux"), (5, "Other")];
        let names = names.map(|(id, name)| (id, name.to_owned())).into();
        let fetch = |games, shelf| super::fetch(&folder, games, (&names, shelf), &get);
        assert_eq!(fetch(vec![(7, 1), (8, 1)], None), [(8, 1)], "one is not told");
        let feed = of(&folder, 7).expect("the match's kills");
        let told: Vec<_> =
            feed.fights.iter().map(|f| (f.kind.as_str(), f.at, f.killer, f.victim)).collect();
        assert_eq!(
            told,
            [
                ("kill", 4000, Some(29), 22),
                ("assist", 6000, Some(99), 22),
                ("death", 9000, None, 29)
            ],
            "only those the player had a part in"
        );
        assert_eq!(feed.fights[0].assists, [99]);
        assert_eq!(feed.names.into_values().collect::<Vec<_>>(), ["Ashe", "Twitch", "Lux"]);
        *asked.borrow_mut() = 0;
        assert_eq!(fetch(vec![(7, 1)], None), []);
        assert_eq!(*asked.borrow(), 0, "it is here already");
        assert_eq!(feed.build, None);
        let shelf = build::tests::shelf();
        for _ in 0..2 {
            assert_eq!(fetch(vec![(7, 1)], Some(&shelf)), []);
            let feed = of(&folder, 7).unwrap();
            assert_eq!(feed.fights.len(), 3);
            assert_eq!(feed.build.unwrap().damage().as_deref(), Some("32.4k damage"));
            assert_eq!(*asked.borrow(), 2, "a file from before the builds is copied once more");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_clip_finds_its_place_in_the_match_by_its_pattern() {
        let fights = [
            fight("kill", 10_000, 1),
            fight("kill", 13_000, 2),
            fight("death", 15_000, 3),
            fight("kill", 60_000, 4),
            fight("kill", 63_100, 5),
        ];
        let clip = [("kill", 1_020), ("kill", 3_980), ("death", 6_000)];
        let by = offset(&clip, &fights).expect("one place fits all three");
        assert!((by + 9_000).abs() <= 40, "{by}");
        assert_eq!(pairs(&clip, &fights, (by, NEAR)), [Some(0), Some(1), Some(2)]);
        assert_eq!(offset(&clip[..2], &fights), None, "two places fit as well: not guessed");
        assert_eq!(offset(&clip[..1], &fights), None, "one kill alone tells no place");
        assert_eq!(offset(&[], &fights), None);
    }

    #[test]
    fn a_kill_stands_for_one_marker_and_a_strange_marker_for_none() {
        let fights = [fight("kill", 1_000, 1), fight("kill", 1_100, 2), fight("assist", 2_000, 3)];
        let events = [("kill", 1_050), ("kill", 1_050), ("kill", 2_000), ("kill", 9_000)];
        assert_eq!(pairs(&events, &fights, (0, NEAR)), [Some(0), Some(1), None, None]);
    }
}
