//! The match history: every match the add-ons know, with or without a clip, by day, the newest
//! first; narrowed to a game and by the head's search. A day with several games has them one after
//! the other, the one played last first, unless the user wants them as they were played. The words of every row are made once per
//! change of the matches, the narrowing, the day or the language, never per frame (RS-PERF-01).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bsp_i18n::{Language, language, t};
use bsp_model::ids::ClipId;

use super::derived::Group;
use super::words::{self, Day};

/// A match as an add-on tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Played {
    /// As the wall's heading over its clips has it.
    pub group: Group,
    /// The game's name.
    pub game: String,
    /// "8/3/12", the end of the group's title; empty while it is not known.
    pub score: String,
    /// The game's logo; one match of a game carries it for all.
    pub logo: Option<PathBuf>,
}

/// What the add-ons tell: the matches, and the match of each clip.
pub type Told = (Vec<Played>, HashMap<ClipId, Group>);

/// A line of the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// "Yesterday" and "5 matches, 3 wins".
    Day {
        day: Day,
        label: String,
        count: String,
        /// The user folded its matches away.
        is_folded: bool,
    },
    /// A game of a day with several, with "2 matches, 1 win".
    Game {
        name: String,
        logo: Option<PathBuf>,
        count: String,
    },
    Match(Box<Row>),
}

/// A match's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub picture: Option<PathBuf>,
    /// Who or where the user played: "Kha'Zix", `de_nuke`.
    pub who: String,
    pub score: String,
    /// How it ended, and whether that is good.
    pub result: Option<(String, bool)>,
    /// The items the user had, each with its name.
    pub items: Vec<Vec<(PathBuf, String)>>,
    /// The match's play of the game, while it is here.
    pub play: Option<ClipId>,
    /// "League of Legends, ARAM: Mayhem, 18 min"; without the game under its logo.
    pub about: String,
    pub time: String,
    /// "3 clips"; empty without one.
    pub clips: String,
    /// All of it in one sentence, for screen readers.
    pub spoken: String,
}

/// What the lines were made for: the game, the search, the day, the offset, whether the games stand
/// apart, the language and the version of the clips.
type Stamp = (Option<String>, String, (Day, i32, bool), &'static Language, u64);

#[derive(Default)]
pub struct History {
    key: Option<u64>,
    played: Vec<Played>,
    /// The match of each clip.
    clips: HashMap<ClipId, String>,
    /// The games with a match, the most played first, and the one the list is narrowed to.
    games: Vec<String>,
    pub game: Option<String>,
    /// The days the user folded; a search shows what it finds in them.
    folded: HashSet<Day>,
    stamp: Option<Stamp>,
    lines: Vec<Line>,
    version: u64,
}

impl History {
    /// Takes the matches when `key` is another one.
    pub fn take(&mut self, key: u64, told: impl FnOnce() -> Told) {
        if self.key.replace(key) == Some(key) {
            return;
        }
        let (mut played, clips) = told();
        // Several add-ons may tell matches.
        played.sort_by_key(|one| std::cmp::Reverse(one.group.at.as_unix_millis()));
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for one in &played {
            *counts.entry(one.game.as_str()).or_default() += 1;
        }
        let mut games: Vec<(&str, usize)> = counts.into_iter().collect();
        games.sort_by_key(|&(name, count)| (std::cmp::Reverse(count), name));
        self.games = games.into_iter().map(|(name, _)| name.to_owned()).collect();
        self.game.take_if(|game| !self.games.contains(game));
        self.clips = clips.into_iter().map(|(clip, group)| (clip, group.id)).collect();
        self.played = played;
        self.stamp = None;
    }

    /// Folds `day` to its line, or opens it again.
    pub fn fold(&mut self, day: Day) {
        if !self.folded.remove(&day) {
            self.folded.insert(day);
        }
        self.stamp = None;
    }

    pub fn count(&self) -> usize {
        self.played.len()
    }

    pub fn games(&self) -> &[String] {
        &self.games
    }

    /// The lines, and a number that rises whenever they are made anew.
    pub fn lines(&self) -> (&[Line], u64) {
        (&self.lines, self.version)
    }

    /// Whether `clip` is from the match `id`.
    pub fn holds(&self, id: &str, clip: ClipId) -> bool {
        self.clips.get(&clip).is_some_and(|of| of == id)
    }

    /// Makes the lines `search` and the picked game leave, counting the clips of `shown` (each with
    /// whether it is a play of the game), which are others when `version` is. The games of a day stand
    /// apart with `by_game`.
    pub fn update(
        &mut self,
        search: &str,
        (today, offset_minutes, by_game): (Day, i32, bool),
        (version, shown): (u64, impl Iterator<Item = (ClipId, bool)>),
    ) {
        let is_made = self.stamp.as_ref().is_some_and(|(game, words, day, tag, of)| {
            (game, words.as_str()) == (&self.game, search)
                && (*day, *tag, *of) == ((today, offset_minutes, by_game), language(), version)
        });
        if is_made {
            return;
        }
        self.stamp = Some((
            self.game.clone(),
            search.to_owned(),
            (today, offset_minutes, by_game),
            language(),
            version,
        ));
        self.version += 1;
        let mut with_clips: HashMap<&str, Here> = HashMap::new();
        for (clip, is_play) in shown {
            let Some(id) = self.clips.get(&clip) else { continue };
            let here = with_clips.entry(id.as_str()).or_default();
            here.clips += 1;
            here.play = here.play.or(is_play.then_some(clip));
        }
        let search = search.to_lowercase();
        let is_wanted = |one: &&Played| {
            let result = one.group.result.as_ref().map_or("", |(words, _)| words.as_str());
            let text = [&one.group.title, &one.game, &one.group.details, result].join(" ");
            let text = text.to_lowercase();
            self.game.as_ref().is_none_or(|game| *game == one.game)
                && search.split_whitespace().all(|word| text.contains(word))
        };
        let shown: Vec<&Played> = self.played.iter().filter(is_wanted).collect();
        let day = |one: &&Played| Day::of(one.group.at, offset_minutes);
        let mut lines = Vec::with_capacity(shown.len());
        for matches in shown.chunk_by(|a, b| day(a) == day(b)) {
            let Some(first) = matches.first() else { continue };
            let day = day(first);
            let is_folded = search.is_empty() && self.folded.contains(&day);
            let label = words::day_label(day, today);
            lines.push(Line::Day { day, label, count: count(matches), is_folded });
            if is_folded {
                continue;
            }
            let row = |one: &&Played, is_under: bool| {
                let here = with_clips.get(one.group.id.as_str()).copied().unwrap_or_default();
                Line::Match(Box::new(row(one, here, offset_minutes, is_under)))
            };
            // In the order of each game's first row.
            let mut games: Vec<(&str, Vec<&Played>)> = Vec::new();
            for one in matches {
                match games.iter_mut().find(|(game, _)| *game == one.game) {
                    Some((_, of_game)) => of_game.push(one),
                    None => games.push((one.game.as_str(), vec![one])),
                }
            }
            if !by_game || games.len() < 2 {
                lines.extend(matches.iter().map(|one| row(one, false)));
                continue;
            }
            for (name, of_game) in games {
                let mut of = self.played.iter().filter(|one| one.game == name);
                let logo = of.find_map(|one| one.logo.clone());
                lines.push(Line::Game { name: name.to_owned(), logo, count: count(&of_game) });
                lines.extend(of_game.iter().map(|one| row(one, true)));
            }
        }
        self.lines = lines;
    }
}

/// What is here of a match: how many clips, and its play of the game.
#[derive(Clone, Copy, Default)]
struct Here {
    clips: usize,
    play: Option<ClipId>,
}

/// "5 matches, 3 wins".
fn count(matches: &[&Played]) -> String {
    let is_won = |one: &&&Played| one.group.result.as_ref().is_some_and(|(_, good)| *good);
    let wins = matches.iter().filter(is_won).count();
    t!("history.day", count = matches.len(), wins)
}

/// The words of a match, without its game where that stands over it (`is_under`).
fn row(one: &Played, here: Here, offset_minutes: i32, is_under: bool) -> Row {
    let Group { id, at, title, result, details, picture, pictures } = &one.group;
    let who = title.strip_suffix(one.score.as_str()).unwrap_or(title).trim_end();
    let whole = format!("{}, {details}", one.game);
    let time = words::time_of_day(*at, offset_minutes);
    let clips = if here.clips == 0 { String::new() } else { words::clips(here.clips) };
    let ended = result.as_ref().map_or("", |(words, _)| words.as_str());
    let parts = [title.as_str(), ended, &whole, &time, &clips];
    let spoken: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    Row {
        id: id.clone(),
        picture: picture.clone(),
        who: who.to_owned(),
        score: one.score.clone(),
        result: result.clone(),
        spoken: spoken.join(", "),
        about: if is_under { details.clone() } else { whole },
        items: pictures.clone(),
        play: here.play,
        time,
        clips,
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::WallTime;

    use super::*;

    const TODAY: Day = Day { year: 2026, month: 11, day: 6 };
    /// 2026-11-06 21:30 UTC.
    const NOW: i64 = 1_794_000_600_000;

    fn played(id: &str, hours_ago: i64, game: &str, won: bool) -> Played {
        let word = if won { "Victory" } else { "Defeat" };
        let group = Group {
            id: id.to_owned(),
            at: WallTime::from_unix_millis(NOW - hours_ago * 3_600_000),
            title: "Kha'Zix 8/3/12".to_owned(),
            result: Some((word.to_owned(), won)),
            details: "ARAM, 18 min".to_owned(),
            picture: None,
            pictures: Vec::new(),
        };
        Played { group, game: game.to_owned(), score: "8/3/12".to_owned(), logo: None }
    }

    /// Brings `history` up to date for `search` while clips 1 and 2 are here.
    fn update(history: &mut History, search: &str) {
        let clips = [(1, false), (2, true)].map(|(id, is_play)| (ClipId::from_u128(id), is_play));
        history.update(search, (TODAY, 0, false), (1, clips.into_iter()));
    }

    /// The days, and the ids under each.
    fn read(history: &History) -> Vec<String> {
        let line = |line: &Line| match line {
            Line::Day { label, count, .. } => format!("{label}: {count}"),
            Line::Game { name, count, .. } => format!("{name}: {count}"),
            Line::Match(row) => row.id.clone(),
        };
        history.lines().0.iter().map(line).collect()
    }

    #[test]
    fn the_matches_stand_by_day_and_narrow_to_a_game_and_a_search() {
        let mut history = History::default();
        let (league, deadlock) = ("League of Legends", "Deadlock");
        let all = vec![
            played("old", 24, league, true),
            played("late", 1, deadlock, false),
            played("early", 3, league, true),
        ];
        let clip = |raw| ClipId::from_u128(raw);
        let of = all[2].group.clone();
        history.take(1, || (all, HashMap::from([(clip(1), of.clone()), (clip(2), of)])));
        history.take(1, || unreachable!("the same key"));
        update(&mut history, "");
        let today = "Today: 2 matches, 1 win";
        let whole = [today, "late", "early", "Yesterday: 1 match, 1 win", "old"];
        assert_eq!(read(&history), whole);
        assert_eq!(history.games(), [league, deadlock], "the most played first");
        let Line::Match(row) = &history.lines().0[2] else { panic!("a match") };
        assert_eq!((row.who.as_str(), row.score.as_str()), ("Kha'Zix", "8/3/12"));
        assert_eq!(
            (row.play, row.about.as_str()),
            (Some(clip(2)), "League of Legends, ARAM, 18 min")
        );
        assert_eq!(
            row.spoken,
            "Kha'Zix 8/3/12, Victory, League of Legends, ARAM, 18 min, 18:30, 2 clips"
        );
        assert!(history.holds("early", clip(2)) && !history.holds("late", clip(2)));
        let made = history.lines().1;
        update(&mut history, "");
        assert_eq!(history.lines().1, made, "nothing to make anew");
        update(&mut history, "defeat dead");
        assert_eq!(read(&history), ["Today: 1 match, 0 wins", "late"]);
        history.game = Some(league.to_owned());
        update(&mut history, "");
        let of_league = ["Today: 1 match, 1 win", "early", "Yesterday: 1 match, 1 win", "old"];
        assert_eq!(read(&history), of_league);
        let none = std::iter::empty();
        history.update("", (TODAY, 0, false), (2, none));
        let Line::Match(row) = &history.lines().0[1] else { panic!("a match") };
        assert_eq!((row.id.as_str(), row.clips.as_str()), ("early", ""), "its clips are deleted");
        history.take(2, || (vec![played("late", 1, deadlock, false)], HashMap::new()));
        assert_eq!(history.game, None, "the game has no match any more");
    }

    #[test]
    fn the_games_of_a_day_stand_apart_with_their_logos() {
        let mut history = History::default();
        let (league, deadlock) = ("League of Legends", "Deadlock");
        let mut all = vec![
            played("a", 1, league, true),
            played("b", 2, deadlock, false),
            played("c", 3, league, false),
            played("d", 24, league, true),
        ];
        all[3].logo = Some("league.png".into());
        history.take(1, || (all, HashMap::new()));
        let mut read_as = |by_game| {
            history.update("", (TODAY, 0, by_game), (1, std::iter::empty()));
            (read(&history), history.lines().0.to_vec())
        };
        let (apart, lines) = read_as(true);
        let of_league = "League of Legends: 2 matches, 1 win";
        let today =
            ["Today: 3 matches, 1 win", of_league, "a", "c", "Deadlock: 1 match, 0 wins", "b"];
        assert_eq!(apart[..6], today);
        assert_eq!(apart[6..], ["Yesterday: 1 match, 1 win", "d"], "a day of one game");
        let Line::Game { logo, .. } = &lines[1] else { panic!("a game") };
        assert_eq!(logo.as_deref(), Some(std::path::Path::new("league.png")), "another day's");
        let about = |line: &Line| {
            if let Line::Match(row) = line { row.about.clone() } else { String::new() }
        };
        assert_eq!(
            (about(&lines[2]).as_str(), about(&lines[7]).as_str()),
            ("ARAM, 18 min", "League of Legends, ARAM, 18 min")
        );
        assert_eq!(read_as(false).0[..4], ["Today: 3 matches, 1 win", "a", "b", "c"]);
    }

    #[test]
    fn a_folded_day_is_its_line_alone_until_a_search_finds_in_it() {
        let mut history = History::default();
        let all = vec![played("a", 1, "Deadlock", true), played("b", 24, "Deadlock", true)];
        history.take(1, || (all, HashMap::new()));
        let mut read_as = |search: &str, fold: Option<Day>| {
            if let Some(day) = fold {
                history.fold(day);
            }
            history.update(search, (TODAY, 0, true), (1, std::iter::empty()));
            read(&history)
        };
        let (today, yesterday) = ("Today: 1 match, 1 win", "Yesterday: 1 match, 1 win");
        assert_eq!(read_as("", Some(TODAY)), [today, yesterday, "b"]);
        assert_eq!(read_as("deadlock", None), [today, "a", yesterday, "b"]);
        assert_eq!(read_as("", Some(TODAY)), [today, "a", yesterday, "b"], "open again");
    }
}
