//! The match history: every match the add-ons know, with or without a clip, by day, the newest
//! first; narrowed to a game and by the head's search. The words of every row are made once per
//! change of the matches, the narrowing, the day or the language, never per frame (RS-PERF-01).

use std::collections::HashMap;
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
}

/// What the add-ons tell: the matches, and the match of each clip.
pub type Told = (Vec<Played>, HashMap<ClipId, Group>);

/// A line of the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// "Yesterday" and "5 matches, 3 wins".
    Day {
        label: String,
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
    /// "League of Legends, ARAM: Mayhem, 18 min".
    pub about: String,
    pub time: String,
    /// "3 clips"; empty without one.
    pub clips: String,
    /// All of it in one sentence, for screen readers.
    pub spoken: String,
}

/// What the lines were made for: the game, the search, the day, the offset, the language and the
/// version of the clips.
type Stamp = (Option<String>, String, Day, i32, &'static Language, u64);

#[derive(Default)]
pub struct History {
    key: Option<u64>,
    played: Vec<Played>,
    /// The match of each clip.
    clips: HashMap<ClipId, String>,
    /// The games with a match, the most played first, and the one the list is narrowed to.
    games: Vec<String>,
    pub game: Option<String>,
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

    /// Makes the lines `search` and the picked game leave, counting the clips of `shown`, which are
    /// others when `version` is.
    pub fn update(
        &mut self,
        search: &str,
        (today, offset_minutes): (Day, i32),
        (version, shown): (u64, impl Iterator<Item = ClipId>),
    ) {
        let is_made = self.stamp.as_ref().is_some_and(|(game, words, day, offset, tag, of)| {
            (game, words.as_str()) == (&self.game, search)
                && (*day, *offset, *tag, *of) == (today, offset_minutes, language(), version)
        });
        if is_made {
            return;
        }
        self.stamp = Some((
            self.game.clone(),
            search.to_owned(),
            today,
            offset_minutes,
            language(),
            version,
        ));
        self.version += 1;
        let mut with_clips: HashMap<&str, usize> = HashMap::new();
        for id in shown.filter_map(|clip| self.clips.get(&clip)) {
            *with_clips.entry(id.as_str()).or_default() += 1;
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
            let is_won = |one: &&&Played| one.group.result.as_ref().is_some_and(|(_, good)| *good);
            let wins = matches.iter().filter(is_won).count();
            lines.push(Line::Day {
                label: words::day_label(day(first), today),
                count: t!("history.day", count = matches.len(), wins),
            });
            lines.extend(matches.iter().map(|one| {
                let clips = with_clips.get(one.group.id.as_str()).copied().unwrap_or_default();
                Line::Match(Box::new(row(one, clips, offset_minutes)))
            }));
        }
        self.lines = lines;
    }
}

fn row(one: &Played, clips: usize, offset_minutes: i32) -> Row {
    let Group { id, at, title, result, details, picture, .. } = &one.group;
    let who = title.strip_suffix(one.score.as_str()).unwrap_or(title).trim_end();
    let about = format!("{}, {details}", one.game);
    let time = words::time_of_day(*at, offset_minutes);
    let clips = if clips == 0 { String::new() } else { words::clips(clips) };
    let ended = result.as_ref().map_or("", |(words, _)| words.as_str());
    let parts = [title.as_str(), ended, &about, &time, &clips];
    let spoken: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    Row {
        id: id.clone(),
        picture: picture.clone(),
        who: who.to_owned(),
        score: one.score.clone(),
        result: result.clone(),
        spoken: spoken.join(", "),
        about,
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
        Played { group, game: game.to_owned(), score: "8/3/12".to_owned() }
    }

    /// Brings `history` up to date for `search` while clips 1 and 2 are here.
    fn update(history: &mut History, search: &str) {
        history.update(search, (TODAY, 0), (1, [1, 2].map(ClipId::from_u128).into_iter()));
    }

    /// The days, and the ids under each.
    fn read(history: &History) -> Vec<String> {
        let line = |line: &Line| match line {
            Line::Day { label, count } => format!("{label}: {count}"),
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
        history.update("", (TODAY, 0), (2, none));
        let Line::Match(row) = &history.lines().0[1] else { panic!("a match") };
        assert_eq!((row.id.as_str(), row.clips.as_str()), ("early", ""), "its clips are deleted");
        history.take(2, || (vec![played("late", 1, deadlock, false)], HashMap::new()));
        assert_eq!(history.game, None, "the game has no match any more");
    }
}
