//! What the add-on knows of the match a clip is from, in one shape for every game: its heading,
//! its line, its picture and its tags.

use bsp_i18n::t;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use bsp_addon::message::slot::{Group, SlotLine, Tone};
use bsp_model::clip::{Sidecar, streaks};

use crate::card::Card;
use crate::cs2::{self, Games, Played};
use crate::matches::{Match, Matches};
use crate::{looks, portraits, words};

/// The matches of every game the add-on reads.
pub struct Known {
    pub league: Matches,
    pub cs2: Games,
}

/// A clip's match (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub group: Group,
    /// "Kha'Zix 8/3/12, Victory".
    pub label: String,
    /// The player's champion or side, if its picture is here.
    pub picture: Option<PathBuf>,
    /// [`Self::label`] beside the picture, which stands for the name: "8/3/12 Victory".
    pub beside_picture: String,
    /// Its words as tags: who or where, the mode, how it ended.
    pub tags: Vec<String>,
}

impl Known {
    pub fn open(folder: &Path) -> Self {
        Self { league: Matches::open(folder.to_owned()), cs2: Games::open(folder.join("cs2")) }
    }

    /// The match of the game `game` that ran at `at`.
    pub fn at(&self, game: &str, at: i64) -> Option<Told> {
        if game == game_league::GAME.id {
            self.league.of_clip(at).map(|found| league(found, self.league.folder()))
        } else if game == cs2::GAME.id {
            self.cs2.of_clip(at).map(|found| shooter(found, self.cs2.folder()))
        } else {
            None
        }
    }

    /// The title of a play in the match of `game` that ran at `at`, without its run: the player,
    /// where they played, and their champion with its skin, as far as it is known.
    pub fn card(&self, game: &str, at: i64) -> Option<Card> {
        if game != game_league::GAME.id {
            let found = self.cs2.of_clip(at).filter(|_| game == cs2::GAME.id)?;
            let mut card = self.on_map(&found.map, Some(found.mode.as_str()));
            card.emblem = cs2::emblems::of(self.cs2.folder(), found.side);
            card.name = found.player.clone().unwrap_or(card.name);
            let result = shooter(found, self.cs2.folder()).group.result.map(|line| line.text);
            let numbers = format!("{}/{}/{}", found.kills, found.deaths, found.assists);
            card.title = [numbers].into_iter().chain(result).collect::<Vec<_>>().join(", ");
            return Some(card);
        }
        let found = self.league.of_clip(at)?;
        let folder = self.league.folder();
        let look = looks::of(folder, found);
        let champion = looks::champion(folder, found, look.as_ref());
        let look = look.unwrap_or_default();
        let role = look.role.as_deref().and_then(words::role);
        let place = role.unwrap_or_else(|| words::mode(&found.mode));
        let place = [look.region.as_str(), place].into_iter().filter(|word| !word.is_empty());
        let place = place.collect::<Vec<_>>().join(", ");
        let title = format!("{champion} {}", words::score(found));
        let art = looks::art(folder, found);
        // Without a log nobody is named: the champion stands there.
        let is_named = !look.player.is_empty();
        let (name, title) = if is_named { (look.player, title) } else { (title, String::new()) };
        Some(Card { art, name, place, title, ..Card::default() })
    }

    /// The title of a play on the Counter-Strike 2 map `map`, as far as the map and the mode tell.
    pub fn on_map(&self, map: &str, mode: Option<&str>) -> Card {
        let config = cs2::feed::config_dir();
        // Half of a mode's word stands for two modes a clip cannot tell apart.
        let mode = mode.map(|mode| mode.split(" and ").next().unwrap_or(mode).to_owned());
        let place = [cs2::called(map)].into_iter().chain(mode).collect::<Vec<_>>().join(", ");
        Card {
            art: cs2::emblems::map(self.cs2.folder(), config.as_deref(), map),
            name: cs2::steam_name().unwrap_or_default(),
            place,
            ..Card::default()
        }
    }
}

fn league(found: &Match, folder: &Path) -> Told {
    let result = words::result(found);
    let tone = match found.won {
        Some(true) => Tone::Good,
        Some(false) => Tone::Bad,
        None => Tone::Neutral,
    };
    let mode = words::mode(&found.mode).replace(':', "");
    Told {
        label: words::label(found),
        picture: found.champion_id.and_then(|id| portraits::of(folder, id)),
        beside_picture: words::beside_portrait(found),
        tags: [found.champion.clone(), mode].into_iter().chain(result.clone()).collect(),
        group: Group {
            id: found.started.to_string(),
            at: found.started,
            title: words::title(found),
            result: result.map(|text| SlotLine { text, tone }),
            details: words::about(found),
            pictures: Vec::new(),
        },
    }
}

fn shooter(found: &Played, folder: &Path) -> Told {
    let numbers = format!("{}/{}/{}", found.kills, found.deaths, found.assists);
    let score = found.score.map(|(ours, theirs)| format!("{ours}-{theirs}"));
    let ended = found.result().map(|result| match result {
        Ordering::Greater => (t!("match.victory"), Tone::Good),
        Ordering::Less => (t!("match.defeat"), Tone::Bad),
        Ordering::Equal => (t!("match.draw"), Tone::Neutral),
    });
    let result = ended
        .zip(score.as_ref())
        .map(|((word, tone), score)| SlotLine { text: format!("{word} {score}"), tone });
    // The map's own name without the folder of a workshop map.
    let map = found.map.rsplit('/').next().unwrap_or(&found.map);
    let title = format!("{map} {numbers}");
    let with = |text: &str, joint: &str| {
        let rest = result.as_ref().map(|result| format!("{joint}{}", result.text));
        format!("{text}{}", rest.unwrap_or_default())
    };
    let minutes = (found.ended - found.started) / 60_000;
    // A match without a result still has its score so far.
    let so_far = score.filter(|_| result.is_none()).map(|score| format!(", {score}"));
    let mode = found.mode.split(" and ").next().unwrap_or(&found.mode);
    let word = ended.map(|(word, _)| word.to_owned());
    Told {
        label: with(&title, ", "),
        picture: cs2::emblems::of(folder, found.side),
        beside_picture: with(&numbers, " "),
        tags: [map.to_owned(), mode.to_owned()].into_iter().chain(word).collect(),
        group: Group {
            id: format!("cs2 {}", found.started),
            at: found.started,
            title,
            details: format!("{}{}, {minutes} min", found.mode, so_far.unwrap_or_default()),
            pictures: Vec::new(),
            result,
        },
    }
}

/// The name of the best run of kills in the clip `sidecar`, of two or more.
pub fn best_run(sidecar: &Sidecar) -> Option<&'static str> {
    let runs = streaks::of_clip(sidecar).into_iter().filter(|run| run.kills > 1);
    runs.max_by_key(|run| run.kills).map(|run| run.name.trim_end_matches('!'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cs2::Side;

    fn played(score: Option<(i64, i64)>, over: bool) -> Played {
        Played {
            started: 0,
            ended: 38 * 60_000,
            map: "de_nuke".to_owned(),
            mode: "Competitive and Premier".to_owned(),
            kills: 21,
            deaths: 14,
            assists: 5,
            side: Side::Ct,
            score,
            over,
            player: None,
        }
    }

    #[test]
    fn a_match_of_counter_strike_reads_with_its_score() {
        let told = shooter(&played(Some((13, 9)), true), Path::new("nowhere"));
        assert_eq!(told.label, "de_nuke 21/14/5, Victory 13-9");
        assert_eq!(told.beside_picture, "21/14/5 Victory 13-9");
        assert_eq!(told.group.title, "de_nuke 21/14/5");
        assert_eq!(told.group.details, "Competitive and Premier, 38 min");
        let result = |score| shooter(&played(Some(score), true), Path::new("")).group.result;
        assert_eq!(result((13, 9)).unwrap().tone, Tone::Good);
        assert_eq!(result((4, 13)), Some(SlotLine { text: "Defeat 4-13".into(), tone: Tone::Bad }));
        assert_eq!(result((12, 12)).unwrap().text, "Draw 12-12");
        assert_eq!(told.tags, ["de_nuke", "Competitive", "Victory"]);
    }

    #[test]
    fn a_match_left_early_has_its_score_and_no_result() {
        let told = shooter(&played(Some((4, 2)), false), Path::new(""));
        assert_eq!((told.label.as_str(), &told.group.result), ("de_nuke 21/14/5", &None));
        assert_eq!(told.group.details, "Competitive and Premier, 4-2, 38 min");
        let mut workshop = played(None, true);
        workshop.map = "workshop/123/aim_map".to_owned();
        let told = shooter(&workshop, Path::new(""));
        assert_eq!(told.group.title, "aim_map 21/14/5");
        assert_eq!(told.group.details, "Competitive and Premier, 38 min");
    }
}
