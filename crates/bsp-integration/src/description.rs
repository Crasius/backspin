//! What a package says of its game, looked at before anything of it is kept or opened
//! ([`Description`]). A package may come from anybody, so this is the one check of a game's
//! description: [`crate::Game::read`] makes none without it, `bsp_store::packages` tells the user
//! what it found, and the add-on author's tool refuses to pack it.
//!
//! - **Names stay inside.** The id names folders and files, a HUD language's code a folder of the
//!   package, and the parts of a path lead below the folder the recorder or the settings page starts
//!   from: each is one plain name, so none of them leaves it.
//! - **Files and connections are for the games of Backspin.** A push, a poll, a log, stats files, a
//!   match report and the setting a HUD profile needs make the recorder or the app open something,
//!   which no permission of its add-on says. A game from elsewhere brings screen rules; its
//!   add-on's own code reads the folders and reaches the hosts the user allowed it.
//! - **What ours open is said** ([`Description::opens`]), each host, port, file and folder, so the
//!   user reads it with the permissions of the add-on, and an update that opens more is asked about
//!   (`bsp_host`'s `install`). Whatever makes Backspin open something more has to stand there.
//! - **A number of its own** ([`FORMAT`]): a later Backspin may say more of a game, and an earlier
//!   one refuses what it does not know.

use std::path::{Component, Path};

use backspin_contract::package::{Opening, Opens};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::LogRoot;

/// The format [`crate::Game::to_json`] writes; a description without a number is of the first.
pub const FORMAT: u32 = 1;

const fn first() -> u32 {
    1
}

const LOCAL: &str = r"AppData\Local";
const LOCAL_LOW: &str = r"AppData\LocalLow";
/// Where Steam installs games, in each of its libraries.
const COMMON: &str = r"steamapps\common";

/// The parts of a game's description that name something outside it (module doc). It keeps nothing:
/// the game itself holds for the rest of the process once it is read.
#[derive(Debug, Deserialize)]
pub struct Description {
    id: String,
    steam_app_id: Option<u32>,
    gsi: Option<Push>,
    poll: Option<Poll>,
    stats: Option<Stats>,
    log: Option<Log>,
    report: Option<Report>,
    hud: Option<Hud>,
}

#[derive(Debug, Deserialize)]
struct Push {
    install_dir: String,
    config_dir: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Poll {
    port: u16,
}

#[derive(Debug, Deserialize)]
struct Stats {
    root: Root,
    folder: Vec<String>,
    history: Option<History>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Root {
    SteamInstall(String),
    LocalLowPlayers(Vec<String>),
}

#[derive(Debug, Deserialize)]
struct History {
    database: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Log {
    root: LogRoot,
    folder: Vec<String>,
    file: String,
}

#[derive(Debug, Deserialize)]
struct Report {
    hosts: Vec<String>,
    #[serde(default)]
    file: Vec<String>,
    loopback_root: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
struct Hud {
    languages: Vec<Language>,
    needs: Needs,
}

#[derive(Debug, Deserialize)]
struct Language {
    code: String,
}

#[derive(Debug, Deserialize)]
struct Needs {
    language: Option<Setting>,
    colours: Colours,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Colours {
    Any,
    DefaultOnly(Option<Setting>),
    Listed(IgnoredAny, Option<Setting>),
}

#[derive(Debug, Deserialize)]
struct Setting {
    file: File,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum File {
    LocalAppData(Vec<String>),
    SteamManifest,
}

impl Description {
    /// The description `json`; why it is none otherwise.
    pub fn read(json: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Numbered {
            #[serde(default = "first")]
            format: u32,
        }
        let wrong = |error: serde_json::Error| format!("a game's description: {error}");
        let Numbered { format } = serde_json::from_str(json).map_err(wrong)?;
        if format > FORMAT {
            return Err(format!(
                "a game's description is of format {format}, for a newer Backspin"
            ));
        }
        serde_json::from_str(json).map_err(wrong)
    }

    /// The game's id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// What is wrong with it, a sentence for each; `is_ours` when it came with Backspin (module
    /// doc).
    pub fn problems(&self, is_ours: bool) -> Vec<String> {
        let mut problems = Vec::new();
        if !is_id(&self.id) {
            problems.push(format!(
                "`{}` is no id of a game: small letters and digits, with `-` between words",
                self.id
            ));
        }
        let languages = self.hud.iter().flat_map(|hud| &hud.languages);
        for Language { code } in languages.filter(|own| !is_tag(&own.code)) {
            problems
                .push(format!("`{code}` is no language of a HUD: write it like `en` or `pt-BR`"));
        }
        let names = self.names();
        for name in names.iter().filter(|name| !is_plain(name)) {
            problems.push(format!("`{name}` is no name of one file or folder"));
        }
        if !is_ours && !self.sources().is_empty() {
            let sources = self.sources().join("` and `");
            problems.push(format!("`{sources}` is for the games that come with Backspin"));
        }
        problems
    }

    /// The names that are put together to paths.
    fn names(&self) -> Vec<&str> {
        let mut names: Vec<&String> = Vec::new();
        if let Some(Push { install_dir, config_dir }) = &self.gsi {
            names.push(install_dir);
            names.extend(config_dir);
        }
        if let Some(Stats { root, folder, history }) = &self.stats {
            match root {
                Root::SteamInstall(name) => names.push(name),
                Root::LocalLowPlayers(parts) => names.extend(parts),
            }
            names.extend(folder);
            names.extend(history.iter().flat_map(|own| &own.database));
        }
        if let Some(Log { folder, file, .. }) = &self.log {
            names.extend(folder);
            names.push(file);
        }
        names.extend(self.report.iter().flat_map(|own| &own.file));
        names.extend(self.settings().into_iter().flat_map(|own| match &own.file {
            File::LocalAppData(parts) => parts.as_slice(),
            File::SteamManifest => &[],
        }));
        names.into_iter().map(String::as_str).collect()
    }

    /// The settings of the game its HUD profiles need.
    fn settings(&self) -> Vec<&Setting> {
        let Some(Hud { needs, .. }) = &self.hud else { return Vec::new() };
        let colours = match &needs.colours {
            Colours::Any => None,
            Colours::DefaultOnly(own) | Colours::Listed(_, own) => own.as_ref(),
        };
        needs.language.iter().chain(colours).collect()
    }

    /// Every host, port, file and folder it makes Backspin open, each once (module doc).
    pub fn opens(&self) -> Vec<Opening> {
        let mut opens = Vec::new();
        if let Some(Push { install_dir, config_dir }) = &self.gsi {
            opens.push(Opens::Writes(below(&below(COMMON, [install_dir]), config_dir)));
        }
        opens.extend(self.poll.iter().map(|own| Opens::Port(Some(own.port))));
        if let Some(Stats { root, folder, history }) = &self.stats {
            let root = match root {
                Root::SteamInstall(name) => below(COMMON, [name]),
                // The folder of whoever plays.
                Root::LocalLowPlayers(parts) => below(LOCAL_LOW, parts) + r"\*",
            };
            opens.push(Opens::Reads(below(&root, folder)));
            opens.extend(history.iter().map(|own| Opens::Reads(below(&root, &own.database))));
        }
        if let Some(Log { root, folder, file }) = &self.log {
            let root = match root {
                LogRoot::LocalAppData => LOCAL,
            };
            opens.push(Opens::Reads(below(root, folder.iter().chain([file]))));
        }
        if let Some(Report { hosts, file, loopback_root }) = &self.report {
            opens.extend(hosts.iter().cloned().map(Opens::Host));
            if !file.is_empty() {
                opens.push(Opens::Reads(below(LOCAL, file)));
            }
            opens.extend(loopback_root.as_ref().map(|_| Opens::Port(None)));
        }
        opens.extend(self.settings().into_iter().filter_map(|own| match &own.file {
            File::LocalAppData(parts) => Some(Opens::Reads(below(LOCAL, parts))),
            File::SteamManifest => {
                let id = self.steam_app_id?;
                Some(Opens::Reads(format!(r"steamapps\appmanifest_{id}.acf")))
            }
        }));
        let mut said: Vec<Opening> = Vec::new();
        for what in opens {
            let own = Opening { game: self.id.clone(), what };
            if !said.contains(&own) {
                said.push(own);
            }
        }
        said
    }

    /// What of it makes Backspin open a file, a port or a connection, by its name here.
    fn sources(&self) -> Vec<&'static str> {
        let named = [
            ("gsi", self.gsi.is_some()),
            ("poll", self.poll.is_some()),
            ("stats", self.stats.is_some()),
            ("log", self.log.is_some()),
            ("report", self.report.is_some()),
            ("hud.needs", !self.settings().is_empty()),
        ];
        named.into_iter().filter_map(|(name, is_there)| is_there.then_some(name)).collect()
    }
}

/// The place of `parts`, one below the other, in the folder `root`.
fn below<'a>(root: &str, parts: impl IntoIterator<Item = &'a String>) -> String {
    parts.into_iter().fold(root.to_owned(), |path, part| path + r"\" + part)
}

/// `the-finals`: what names a game's folder of clips and its settings.
fn is_id(id: &str) -> bool {
    let is_word = |word: &str| {
        !word.is_empty() && word.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    id.len() <= 48 && id.split('-').all(is_word)
}

/// A language tag, `any` for the profile of every language among them.
fn is_tag(code: &str) -> bool {
    let is_word = |word: &str| {
        (1..=8).contains(&word.len()) && word.bytes().all(|c| c.is_ascii_alphanumeric())
    };
    code.len() <= 35
        && code.starts_with(|c: char| c.is_ascii_alphabetic())
        && code.split('-').all(is_word)
}

/// Whether `name` is one name below a folder: no way up, no other drive, share or stream.
fn is_plain(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    let is_one =
        matches!((parts.next(), parts.next()), (Some(Component::Normal(own)), None) if own == name);
    is_one && !name.contains(['/', '\\', ':'])
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn problems(game: &Value, is_ours: bool) -> Vec<String> {
        Description::read(&game.to_string())
            .map_or_else(|own| vec![own], |own| own.problems(is_ours))
    }

    fn hud(code: &str, needs: &Value) -> Value {
        json!({ "id": "my-game", "hud": { "languages": [{ "code": code }], "needs": needs } })
    }

    fn setting(parts: &[&str]) -> Value {
        json!({ "file": { "local_app_data": parts }, "read": "steam_language" })
    }

    /// A description of a stranger's names no folder but its own, whoever packed it.
    #[test]
    fn no_name_leaves_its_folder() {
        let none = json!({ "colours": "any" });
        for code in ["en", "pt-BR", "es-419", "any"] {
            assert_eq!(problems(&hud(code, &none), false), [""; 0], "{code}");
        }
        for code in ["", "..", "../../../..", "en/../..", r"C:\Windows", r"\\host\share", "-"] {
            assert_eq!(problems(&hud(code, &none), true).len(), 1, "{code}");
        }
        for id in ["../clips", "A", "", "a--b"] {
            assert_eq!(problems(&json!({ "id": id }), true).len(), 1, "{id}");
        }
        let log = |file: &str| json!({ "id": "a", "log": { "root": "local_app_data", "folder": ["Logs"], "file": file } });
        assert_eq!(problems(&log("Game.log"), true), [""; 0]);
        for name in ["..", ".", "", "a/b", r"a\b", r"\\host\share\x", r"C:\x", "C:x", "/x", "a:b"] {
            assert_eq!(problems(&log(name), true).len(), 1, "{name}");
            let needs = json!({ "language": setting(&["Game", name]), "colours": "any" });
            assert_eq!(problems(&hud("en", &needs), true).len(), 1, "{name}");
        }
    }

    /// What makes the recorder or the settings page open something is for our games.
    #[test]
    fn a_strangers_game_opens_nothing() {
        let needs = [
            json!({ "language": setting(&["Game"]), "colours": "any" }),
            json!({ "colours": { "default_only": setting(&["Game"]) } }),
            json!({ "colours": { "listed": [["Tritanopia"], setting(&["Game"])] } }),
            json!({ "language": { "file": "steam_manifest", "read": "steam_language" }, "colours": "any" }),
        ];
        for needs in needs {
            assert_eq!(problems(&hud("en", &needs), true), [""; 0]);
            let own = problems(&hud("en", &needs), false);
            assert_eq!(own, ["`hud.needs` is for the games that come with Backspin"]);
        }
        let report =
            json!({ "id": "a", "report": { "hosts": ["a.example"] }, "poll": { "port": 1 } });
        let own = problems(&report, false);
        assert_eq!(own, ["`poll` and `report` is for the games that come with Backspin"]);
        let colours = json!({ "colours": { "default_only": null } });
        assert_eq!(problems(&hud("en", &colours), false), [""; 0], "it only says so");
    }

    /// The user reads this list and says yes to it: every source is in it, with all it opens.
    #[test]
    fn whatever_backspin_opens_for_a_game_is_said() {
        let opens = |source: &str, own: Value| {
            let game = json!({ "id": "a", "steam_app_id": 730, source: own });
            let said = Description::read(&game.to_string()).unwrap().opens();
            assert!(said.iter().all(|own| own.game == "a"));
            said.into_iter().map(|own| own.what).collect::<Vec<_>>()
        };
        let reads = |place: &str| Opens::Reads(place.to_owned());
        let push = json!({ "install_dir": "Game", "config_dir": ["game", "cfg"] });
        let folder = r"steamapps\common\Game\game\cfg".to_owned();
        assert_eq!(opens("gsi", push), [Opens::Writes(folder)]);
        assert_eq!(opens("poll", json!({ "port": 2999 })), [Opens::Port(Some(2999))]);
        let runs = json!({ "root": { "steam_install": "Game" }, "folder": ["stats"] });
        assert_eq!(opens("stats", runs), [reads(r"steamapps\common\Game\stats")]);
        let runs = json!({
            "root": { "local_low_players": ["Maker", "Users"] },
            "folder": ["Replay"],
            "history": { "database": ["runs.db"] },
        });
        let users = r"AppData\LocalLow\Maker\Users\*";
        let said = [reads(&format!(r"{users}\Replay")), reads(&format!(r"{users}\runs.db"))];
        assert_eq!(opens("stats", runs), said);
        let log = json!({ "root": "local_app_data", "folder": ["Game", "Logs"], "file": "a.log" });
        assert_eq!(opens("log", log), [reads(r"AppData\Local\Game\Logs\a.log")]);
        let report = json!({
            "hosts": ["a.example", "b.example"], "file": ["Client", "lock"], "loopback_root": "PEM",
        });
        let [a, b] = ["a.example", "b.example"].map(|own| Opens::Host(own.to_owned()));
        let said = [a.clone(), b, reads(r"AppData\Local\Client\lock"), Opens::Port(None)];
        assert_eq!(opens("report", report), said);
        assert_eq!(opens("report", json!({ "hosts": ["a.example"], "loopback_root": null })), [a]);
        let steam = json!({ "file": "steam_manifest", "read": "steam_language" });
        let needs = json!({ "language": steam, "colours": { "default_only": steam } });
        let said = [reads(r"steamapps\appmanifest_730.acf")];
        assert_eq!(opens("hud", json!({ "languages": [], "needs": needs })), said, "once");
        let needs = json!({ "language": setting(&["Game", "a.ini"]), "colours": "any" });
        let said = [reads(r"AppData\Local\Game\a.ini")];
        assert_eq!(opens("hud", json!({ "languages": [], "needs": needs })), said);
    }

    #[test]
    fn a_later_format_is_for_a_newer_backspin() {
        assert_eq!(problems(&json!({ "id": "a", "format": FORMAT }), false), [""; 0]);
        let later = json!({ "format": FORMAT + 1, "id": 7 });
        assert!(problems(&later, true)[0].contains("newer Backspin"));
    }
}
