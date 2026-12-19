//! Which games the Games gallery lists and what a tile says of them.
//!
//! A game is on the gallery for one of four reasons: it has auto clips (the catalog's games with a
//! source, in the catalog's order), it runs right now (the recorder's status), the user gave it an
//! entry of its own recording and audio values (`Settings.per_game`), or both of the last two. The
//! games with auto clips come first, the others after them by name. A game the recorder only saw
//! once is not listed: the Add a game dialog offers it ([`offered`]). Its Running now card shows
//! every program that draws with the GPU right now, each with what the app knows of its game
//! ([`running_known`]): a recognized game always shows as recognized, also when it is on the
//! gallery or switched off.
//!
//! A tile's line carries the marks, so a tile needs no chrome of its own for them ([`status`]):
//! "Running now" first, then what the tile said before (its auto clips), then "own settings"
//! while the game has a recording or audio value of its own or an entry of its own auto clip
//! rules (`AutoClipSettings::has_own_rules`; `crate::texts`). A game without auto clips that
//! neither runs nor has an own value "Follows the defaults".

use bsp_ipc::RunningProgram;
use bsp_model::game::{DetectedGame, GameId};
use bsp_model::settings::{GameField, PerGameSettings};

/// The fields a game page offers a row for: every recording and audio field but where the replay
/// buffer is kept, which is a choice per drive and not per game.
pub fn is_offered(field: GameField) -> bool {
    field != GameField::BufferStorage
}

/// One game of the gallery (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: GameId,
    pub name: String,
    /// Its place among the games with auto clips; `None` for a game without them.
    pub auto: Option<usize>,
    /// The recorder's status names it.
    pub running: bool,
    /// The user keeps it in the list (`PerGameSettings::contains`).
    pub has_entry: bool,
    /// How many rows of its page hold a value of its own.
    pub own: usize,
}

impl Listed {
    /// Whether only its entry keeps the game on the gallery, so removing the entry takes it off.
    pub const fn is_kept_by_entry(&self) -> bool {
        self.auto.is_none() && !self.running && self.has_entry
    }
}

/// The rows of `game` with a value of its own.
pub fn own_count(per_game: &PerGameSettings, game: &GameId) -> usize {
    per_game.get(game).map_or(0, |own| {
        GameField::ALL
            .iter()
            .filter(|field| is_offered(**field) && own.is_overridden(**field))
            .count()
    })
}

/// The gallery's games (module doc): `auto` are the games with auto clips in the catalog's order,
/// `name_of` names every other game.
pub fn listed(
    auto: &[(GameId, String)],
    running: Option<&GameId>,
    per_game: &PerGameSettings,
    name_of: impl Fn(&GameId) -> String,
) -> Vec<Listed> {
    let game = |id: &GameId, name: String, at: Option<usize>| Listed {
        name,
        auto: at,
        running: running == Some(id),
        has_entry: per_game.contains(id),
        own: own_count(per_game, id),
        id: id.clone(),
    };
    let mut games: Vec<Listed> =
        auto.iter().enumerate().map(|(at, (id, name))| game(id, name.clone(), Some(at))).collect();
    let has_auto = |id: &GameId| auto.iter().any(|(auto, _)| auto == id);
    let mut others: Vec<Listed> = running
        .into_iter()
        .chain(per_game.games().filter(|id| running != Some(*id)))
        .filter(|id| !has_auto(id))
        .map(|id| game(id, name_of(id), None))
        .collect();
    others.sort_by_cached_key(|game| (game.name.to_lowercase(), game.id.clone()));
    games.append(&mut others);
    games
}

/// A tile's line (module doc): `base` is what a game with auto clips says of them, `own`
/// whether the game has settings of its own.
pub fn status(base: Option<&str>, running: bool, own: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if running {
        parts.push("Running now".to_owned());
    }
    if let Some(base) = base {
        parts.push(base.to_owned());
    }
    if own {
        parts.push("Own settings".to_owned());
    }
    if parts.is_empty() {
        return "Follows the defaults".to_owned();
    }
    // One sentence: only its first part keeps its capital.
    for part in parts.iter_mut().skip(1) {
        *part = lower_first(part);
    }
    parts.join(", ")
}

fn lower_first(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| first.to_lowercase().chain(chars).collect())
}

/// The games the Add a game dialog offers: those the recorder has seen that are not on the
/// gallery (`is_listed`), the one seen last first. The running game is never among them: it is on
/// the gallery already.
pub fn offered(
    detected: &[DetectedGame],
    is_listed: impl Fn(&GameId) -> bool,
) -> Vec<&DetectedGame> {
    let mut games: Vec<&DetectedGame> =
        detected.iter().filter(|game| !is_listed(&game.id)).collect();
    games.sort_by(|a, b| b.last_seen.cmp(&a.last_seen).then_with(|| a.name.cmp(&b.name)));
    games
}

/// What the app knows of a running program's game (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    /// No game the app knows of: the user can add it.
    New,
    /// A game that records (the catalog's, or one the recorder remembers and records) and that the
    /// gallery does not list: the user can add it.
    Recognized(GameId),
    /// A game that records and that the gallery lists: the user can open its page.
    Listed(GameId),
    /// A game the recorder remembers and the user switched off: it records nothing.
    Off(GameId),
}

/// Every running program of `Notice::RunningPrograms`, in the recorder's order, with what the app
/// knows of its game (module doc). `game_of` names the game a program's file name belongs to and
/// whether it records, `is_listed` whether the gallery lists a game.
pub fn running_known(
    programs: &[RunningProgram],
    game_of: impl Fn(&str) -> Option<(GameId, bool)>,
    is_listed: impl Fn(&GameId) -> bool,
) -> Vec<(&RunningProgram, Known)> {
    let known = |program: &RunningProgram| {
        let file = program.path.file_name().and_then(|name| name.to_str());
        match file.and_then(&game_of) {
            Some((game, false)) => Known::Off(game),
            Some((game, true)) if is_listed(&game) => Known::Listed(game),
            Some((game, true)) => Known::Recognized(game),
            None => Known::New,
        }
    };
    programs.iter().map(|program| (program, known(program))).collect()
}

#[cfg(test)]
mod tests {
    use bsp_model::game::Discovery;
    use bsp_model::settings::Settings;
    use bsp_model::time::WallTime;

    use super::*;

    fn id(id: &str) -> GameId {
        GameId::new(id)
    }

    fn auto() -> Vec<(GameId, String)> {
        vec![(id("cs2"), "Counter-Strike 2".to_owned()), (id("dota-2"), "Dota 2".to_owned())]
    }

    fn names(games: &[Listed]) -> Vec<&str> {
        games.iter().map(|game| game.name.as_str()).collect()
    }

    fn seen(name: &str, last_seen: i64) -> DetectedGame {
        DetectedGame {
            id: id(name),
            name: name.to_owned(),
            found: Discovery::Evidence,
            executables: vec![format!("{name}.exe")],
            first_seen: WallTime::from_unix_millis(0),
            last_seen: WallTime::from_unix_millis(last_seen),
            record: true,
            judged: true,
            misses: 0,
        }
    }

    #[test]
    fn the_gallery_lists_auto_clip_games_the_running_one_and_the_entries() {
        let mut settings = Settings::default();
        let name_of = |game: &GameId| game.as_str().to_owned();
        let games = listed(&auto(), None, &settings.per_game, name_of);
        assert_eq!(names(&games), ["Counter-Strike 2", "Dota 2"], "auto clips alone");
        settings.per_game.add(&id("Zelda"));
        settings.per_game.add(&id("cs2"));
        let running = id("Celeste");
        let games = listed(&auto(), Some(&running), &settings.per_game, name_of);
        assert_eq!(names(&games), ["Counter-Strike 2", "Dota 2", "Celeste", "Zelda"]);
        let by_name = |name: &str| games.iter().find(|game| game.name == name).unwrap();
        assert!(by_name("Celeste").running && !by_name("Celeste").has_entry);
        assert!(by_name("Zelda").is_kept_by_entry(), "only its entry lists it");
        assert!(by_name("Counter-Strike 2").has_entry && !by_name("Counter-Strike 2").running);
        assert!(!by_name("Counter-Strike 2").is_kept_by_entry(), "its auto clips list it too");
        // A running game with an entry is one tile.
        let running = id("Zelda");
        let games = listed(&auto(), Some(&running), &settings.per_game, name_of);
        assert_eq!(names(&games), ["Counter-Strike 2", "Dota 2", "Zelda"]);
        assert!(!games.last().unwrap().is_kept_by_entry(), "it runs");
    }

    #[test]
    fn own_values_count_the_rows_a_page_offers() {
        let mut settings = Settings::default();
        let zelda = id("Zelda");
        assert_eq!(own_count(&settings.per_game, &zelda), 0, "no entry");
        let from = settings.clone();
        settings.per_game.set(&zelda, GameField::FrameRate, &from);
        settings.per_game.set(&zelda, GameField::AudioBitrate, &from);
        settings.per_game.set(&zelda, GameField::BufferStorage, &from);
        assert_eq!(own_count(&settings.per_game, &zelda), 2, "the storage has no row");
    }

    #[test]
    fn a_tiles_line_carries_the_marks() {
        assert_eq!(status(None, false, false), "Follows the defaults");
        assert_eq!(status(None, true, false), "Running now");
        assert_eq!(status(None, false, true), "Own settings");
        assert_eq!(status(None, true, true), "Running now, own settings");
        let base = Some("Auto clips on, 6 targets");
        assert_eq!(status(base, false, false), "Auto clips on, 6 targets", "as before");
        assert_eq!(status(base, true, true), "Running now, auto clips on, 6 targets, own settings");
    }

    #[test]
    fn the_dialog_offers_seen_games_that_are_not_listed_newest_first() {
        let detected = [seen("Old", 1), seen("Listed", 9), seen("New", 5)];
        let mut settings = Settings::default();
        settings.per_game.add(&id("Listed"));
        let on = listed(&auto(), None, &settings.per_game, |game| game.as_str().to_owned());
        let is_listed = |game: &GameId| on.iter().any(|listed| listed.id == *game);
        let offered: Vec<&str> =
            offered(&detected, is_listed).into_iter().map(|game| game.name.as_str()).collect();
        assert_eq!(offered, ["New", "Old"]);
    }

    /// A running program whose game the app knows is shown as that game, recording or switched
    /// off; none is left out, and the recorder's order stays.
    #[test]
    fn every_running_program_shows_with_what_the_app_knows_of_its_game() {
        let program = |path: &str, name: &str| RunningProgram {
            path: std::path::PathBuf::from(path),
            name: name.to_owned(),
        };
        let programs = [
            program(r"D:\Games\Fortnite\FortniteClient-Win64-Shipping.exe", "Fortnite"),
            program(r"C:\Steam\cs2.exe", "Counter-Strike 2"),
            program(r"D:\Games\Celeste\Celeste.exe", "Celeste"),
            program(r"C:\Games\Hades\Hades.exe", "Hades"),
        ];
        let game_of = |file: &str| match file {
            "cs2.exe" => Some((id("cs2"), true)),
            "Celeste.exe" => Some((id("Celeste"), false)),
            "Hades.exe" => Some((id("Hades"), true)),
            _ => None,
        };
        let shown: Vec<(&str, Known)> = running_known(&programs, game_of, |g| *g == id("cs2"))
            .into_iter()
            .map(|(program, known)| (program.name.as_str(), known))
            .collect();
        assert_eq!(
            shown,
            [
                ("Fortnite", Known::New),
                ("Counter-Strike 2", Known::Listed(id("cs2"))),
                ("Celeste", Known::Off(id("Celeste"))),
                ("Hades", Known::Recognized(id("Hades"))),
            ]
        );
    }
}
