//! What the add-on knows of the match a clip is from, in one shape for every game: its heading,
//! its line, its picture and its tags.

use bsp_i18n::t;
use std::cmp::{Ordering, Reverse};
use std::path::{Path, PathBuf};

use bsp_addon::message::slot::{self, Group, SlotLine, Tone};
use bsp_model::clip::{Sidecar, streaks};

use crate::card::Card;
use crate::cs2::{self, Games, Played};
use crate::deadlock::{self, summary::Summary};
use crate::matches::{Match, Matches};
use crate::prefs::Picked;
use crate::{clips, feeds, logos, looks, portraits, words};

/// The matches of every game the add-on reads.
pub struct Known {
    pub league: Matches,
    pub cs2: Games,
    pub deadlock: deadlock::Games,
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
    /// "8/3/12"; empty while it is not known.
    pub score: String,
    pub words: Words,
}

/// A match's words as tags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    /// Who or where.
    who: Option<String>,
    mode: Option<String>,
    /// How it ended.
    result: Option<String>,
}

impl Words {
    /// Those of the kinds in `picked`.
    pub fn picked(self, picked: Picked) -> Vec<String> {
        let Self { who, mode, result } = self;
        let kinds = [(who, picked.who), (mode, picked.mode), (result, picked.result)];
        kinds.into_iter().filter_map(|(word, is_wanted)| word.filter(|_| is_wanted)).collect()
    }
}

impl Known {
    pub fn open(folder: &Path) -> Self {
        Self {
            league: Matches::open(folder.to_owned()),
            cs2: Games::open(folder.join("cs2")),
            deadlock: deadlock::Games::open(folder.join("deadlock")),
        }
    }

    /// The match of the game `game` that ran at `at`.
    pub fn at(&self, game: &str, at: i64) -> Option<Told> {
        if game == game_league::GAME.id {
            self.league.of_clip(at).map(|found| league(found, self.league.folder()))
        } else if game == cs2::GAME.id {
            self.cs2.of_clip(at).map(|found| shooter(found, self.cs2.folder()))
        } else if game == deadlock::GAME.id {
            self.deadlock.of_clip(at).map(|found| fought(found, &self.deadlock))
        } else {
            None
        }
    }

    /// Every match of every game, the newest first, as many as a message holds.
    ///
    /// The items stand in the rows from the newest on while there is room: no match is left out for
    /// them.
    pub fn history(&self) -> Vec<slot::Match> {
        let lol = self.league.all().iter();
        let lol = lol.map(|found| {
            let folder = self.league.folder();
            let kept = found.game.map(|game| (folder, game.0));
            row(game_league::GAME.name, league(found, folder), kept)
        });
        let cs2 = self.cs2.all().iter();
        let cs2 = cs2.map(|found| row(cs2::GAME.name, shooter(found, self.cs2.folder()), None));
        let deadlock = self.deadlock.all().iter();
        let deadlock = deadlock.map(|found| {
            let kept = Some((self.deadlock.folder(), found.id));
            row(deadlock::GAME.name, fought(found, &self.deadlock), kept)
        });
        let mut all: Vec<Listed<'_>> = lol.chain(cs2).chain(deadlock).collect();
        all.sort_by_key(|(found, _)| Reverse(found.group.at));
        all.truncate(slot::MAX_MATCHES);
        for game in [&game_league::GAME, &cs2::GAME, &deadlock::GAME] {
            if let Some((first, _)) = all.iter_mut().find(|(found, _)| found.game == game.name) {
                first.logo = logos::of(self.league.folder(), game.id);
            }
        }
        let mut left = clips::LARGEST;
        let mut fits = |part: usize| left.checked_sub(part).map(|rest| left = rest).is_some();
        let kept = all.iter().take_while(|(found, _)| fits(clips::size(found))).count();
        all.truncate(kept);
        for (found, build) in &mut all {
            let Some((folder, game)) = *build else { continue };
            let build = feeds::of(folder, game).and_then(|feed| feed.build);
            let pictures = build.map(|build| build.item_pictures(folder)).unwrap_or_default();
            if pictures.is_empty() {
                continue;
            }
            if !fits(clips::size(&pictures) + clips::PICTURES_KEY) {
                break;
            }
            found.group.pictures = pictures;
        }
        all.into_iter().map(|(found, _)| found).collect()
    }

    /// The title of a play in the match of `game` that ran at `at`, without its run: the player,
    /// where they played, and their champion with its skin, as far as it is known.
    pub fn card(&self, game: &str, at: i64) -> Option<Card> {
        if game == deadlock::GAME.id {
            let found = self.deadlock.of_clip(at)?;
            let of = found.summary.as_ref()?;
            let told = fought(found, &self.deadlock);
            let hero = told.group.title.strip_suffix(&told.score).unwrap_or(&told.group.title);
            return Some(Card {
                art: deadlock::art::title(self.deadlock.folder(), of.hero),
                name: cs2::steam_name().unwrap_or_default(),
                is_account: true,
                place: brawl(of).to_owned(),
                title: hero.trim().to_owned(),
                score: told.score,
                result: told.group.result.map(|line| line.text).unwrap_or_default(),
                ..Card::default()
            });
        }
        if game != game_league::GAME.id {
            let found = self.cs2.of_clip(at).filter(|_| game == cs2::GAME.id)?;
            let mut card = self.on_map(&found.map, Some(found.mode.as_str()));
            card.emblem = cs2::emblems::of(self.cs2.folder(), found.side);
            card.name = found.player.clone().unwrap_or(card.name);
            let told = shooter(found, self.cs2.folder());
            card.score = told.score;
            card.result = told.group.result.map(|line| line.text).unwrap_or_default();
            return Some(card);
        }
        let found = self.league.of_clip(at)?;
        let folder = self.league.folder();
        let look = looks::of(folder, found);
        let champion = looks::champion(folder, found, look.as_ref());
        let look = look.unwrap_or_default();
        let role = look.role.as_deref().and_then(words::role);
        let place = role.unwrap_or_else(|| words::mode(&found.mode)).to_owned();
        let art = looks::art(folder, found);
        // Without a log nobody is named: the champion stands there.
        let is_named = !look.player.is_empty();
        let (name, title) =
            if is_named { (look.player, champion) } else { (champion, String::new()) };
        let (region, score) = (look.region, words::score(found));
        Some(Card {
            art,
            name,
            is_account: is_named,
            region,
            place,
            title,
            score,
            ..Card::default()
        })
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
            is_account: true,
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
        score: words::score(found),
        words: Words {
            who: Some(found.champion.clone()),
            mode: Some(mode),
            result: result.clone(),
        },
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
        score: numbers,
        words: Words { who: Some(map.to_owned()), mode: Some(mode.to_owned()), result: word },
        group: Group {
            id: format!("cs2 {}", found.started),
            at: found.started,
            title,
            details: format!(
                "{}{}, {minutes} min",
                words::cs2_mode(&found.mode),
                so_far.unwrap_or_default()
            ),
            pictures: Vec::new(),
            result,
        },
    }
}

/// A Deadlock match; without its summary only that and how long it ran is known.
fn fought(found: &deadlock::Played, games: &deadlock::Games) -> Told {
    let minutes = |seconds: i64| format!("{} min", seconds / 60);
    let group = Group {
        id: format!("deadlock {}", found.id),
        at: found.started,
        title: t!("match.deadlock").to_owned(),
        result: None,
        details: minutes((found.ended - found.started) / 1000),
        pictures: Vec::new(),
    };
    let Some(of) = &found.summary else {
        let label = group.title.clone();
        return Told {
            beside_picture: label.clone(),
            label,
            picture: None,
            score: String::new(),
            words: Words::default(),
            group,
        };
    };
    let numbers = format!("{}/{}/{}", of.kills, of.deaths, of.assists);
    let hero = games.heroes().and_then(|heroes| Some(heroes.get(&of.hero)?.name.clone()));
    let title = [hero.clone().unwrap_or_default(), numbers.clone()].join(" ").trim().to_owned();
    let word = of.won.map(|won| if won { t!("match.victory") } else { t!("match.defeat") });
    let result = word.map(|word| {
        let rounds = of.rounds.map(|(ours, theirs)| format!(" {ours}-{theirs}"));
        let tone = if of.won == Some(true) { Tone::Good } else { Tone::Bad };
        SlotLine { text: format!("{word}{}", rounds.unwrap_or_default()), tone }
    });
    let with = |text: &str, joint: &str| {
        let rest = result.as_ref().map(|result| format!("{joint}{}", result.text));
        format!("{text}{}", rest.unwrap_or_default())
    };
    let about = [
        Some(brawl(of).to_owned()),
        of.won.is_none().then(|| t!("match.unscored").to_owned()),
        of.is_mvp.then(|| "MVP".to_owned()),
        Some(minutes(of.seconds)),
    ];
    Told {
        label: with(&title, ", "),
        picture: portraits::of(games.folder(), of.hero),
        beside_picture: with(&numbers, " "),
        score: numbers,
        words: Words {
            who: hero,
            mode: Some(brawl(of).to_owned()),
            result: word.map(str::to_owned),
        },
        group: Group {
            title,
            details: about.into_iter().flatten().collect::<Vec<_>>().join(", "),
            result,
            ..group
        },
    }
}

/// The mode of the Deadlock match `of`, as the game calls it.
fn brawl(of: &Summary) -> &'static str {
    if of.is_brawl { t!("mode.brawl") } else { t!("mode.standard") }
}

/// The name of the best run of kills in the clip `sidecar`, of two or more.
pub fn best_run(sidecar: &Sidecar) -> Option<&'static str> {
    let runs = streaks::of_clip(sidecar).into_iter().filter(|run| run.kills > 1);
    runs.max_by_key(|run| run.kills).map(|run| run.name.trim_end_matches('!'))
}

/// A row of the history, with the folder and the game's number its items may be kept by.
type Listed<'a> = (slot::Match, Option<(&'a Path, i64)>);

fn row<'a>(game: &str, told: Told, build: Option<(&'a Path, i64)>) -> Listed<'a> {
    let Told { group, score, picture, .. } = told;
    (slot::Match { group, game: game.to_owned(), score, picture, logo: None }, build)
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
    fn a_match_of_deadlock_reads_with_its_hero() {
        let root = std::env::temp_dir().join(format!("bsp-told-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let games = deadlock::tests::told(root.clone());
        let found = games.of_clip(1_798_314_312_000).unwrap();
        let told = fought(found, &games);
        assert_eq!(told.label, "Talon 5/0/7, Victory 3-0");
        assert_eq!(told.beside_picture, "5/0/7 Victory 3-0");
        assert_eq!(told.group.details, "Street Brawl, MVP, 9 min");
        assert_eq!(told.group.result.unwrap().tone, Tone::Good);
        assert_eq!(told.words.picked(Picked::default()), ["Talon", "Street Brawl", "Victory"]);
        let untold = deadlock::Played { summary: None, ..found.clone() };
        let told = fought(&untold, &games);
        assert_eq!((told.label.as_str(), &told.group.result), ("Deadlock match", &None));
        assert_eq!(told.group.details, "9 min");
        let mut unscored = found.clone();
        unscored.summary.as_mut().unwrap().won = None;
        let told = fought(&unscored, &games);
        assert_eq!(told.label, "Talon 5/0/7");
        assert_eq!(told.group.details, "Street Brawl, Not scored, MVP, 9 min");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The history has the matches without a clip too, of every game, the newest first.
    #[test]
    fn the_history_lists_the_matches_of_every_game() {
        let root = std::env::temp_dir().join(format!("bsp-history-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        drop(deadlock::tests::told(root.join("deadlock")));
        // The picture of one of its two items is here.
        let item = crate::build::item_file(&root.join("deadlock"), 8);
        std::fs::create_dir_all(item.parent().unwrap()).unwrap();
        std::fs::write(&item, "").unwrap();
        std::fs::create_dir_all(root.join("logos")).unwrap();
        std::fs::write(root.join("logos").join("deadlock.png"), "").unwrap();
        let mut known = Known::open(&root);
        let found = serde_json::json!({
            "started": 0, "ended": 600_000, "champion": "Kha'Zix", "kills": 8, "deaths": 3,
            "assists": 12, "mode": "ARAM", "seconds": 600, "won": false
        });
        known.league.join(vec![serde_json::from_value(found).unwrap()]).unwrap();
        let history = known.history();
        let rows: Vec<_> = history
            .iter()
            .map(|row| (row.game.as_str(), row.group.title.as_str(), row.score.as_str()))
            .collect();
        let league = ("League of Legends", "Kha'Zix 8/3/12", "8/3/12");
        assert_eq!(rows, [("Deadlock", "Talon 5/0/7", "5/0/7"), league]);
        assert_eq!(history[1].group.result.as_ref().unwrap().tone, Tone::Bad);
        let logos: Vec<bool> = history.iter().map(|row| row.logo.is_some()).collect();
        assert_eq!(logos, [true, false], "of a game whose logo is here");
        let items = vec![slot::Portrait { file: item, words: "Ricochet".to_owned() }];
        assert_eq!(history[0].group.pictures, [items]);
        assert_eq!(history[1].group.id, "0", "as the slots of its clips name it");
        std::fs::remove_dir_all(root).unwrap();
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
        assert_eq!(told.words.picked(Picked::default()), ["de_nuke", "Competitive", "Victory"]);
        // The file keeps the mode in English; it is said in the app's language.
        bsp_i18n::set_language(bsp_i18n::Language::of_tag("es").unwrap());
        let told = shooter(&played(Some((13, 9)), true), Path::new("nowhere"));
        assert_eq!(told.group.details, "Competitivo y Premier, 38 min");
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
