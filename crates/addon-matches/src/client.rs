//! Where the League client of this PC answers, and the two lists read from it.
//!
//! The client writes a `lockfile` into its folder while it runs: its port on 127.0.0.1 and a
//! password for this run. The password goes into the request's header and nowhere else: no log
//! line and no file of ours holds it. Only lists are read; nothing is sent or changed.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_events::poll::GetError;
use bsp_events::report::loopback_body;
use serde::Deserialize;

use crate::history;
use crate::matches::Match;

const SETTINGS: &str =
    r"Riot Games\Metadata\league_of_legends.live\league_of_legends.live.product_settings.yaml";
const NAMES: &str = "/lol-game-data/assets/v1/champion-summary.json";
/// The longest settings file or lockfile read, in bytes (our own bound; both are under 2 KB).
const LONGEST: u64 = 64 * 1024;

/// The League client's lockfile, whether or not it is there now.
pub fn lockfile() -> Option<PathBuf> {
    Some(folder()?.join("lockfile"))
}

/// Where the game keeps its logs, a folder for each match.
pub fn game_logs() -> Option<PathBuf> {
    Some(folder()?.join("Logs").join("GameLogs"))
}

/// The League folder.
pub fn folder() -> Option<PathBuf> {
    let settings = Path::new(&env::var_os("ProgramData")?).join(SETTINGS);
    let text = read_short(&settings)?;
    Some(PathBuf::from(install_folder(&text)?))
}

/// A GET of the client whose lockfile reads `lockfile`.
pub fn reach(lockfile: &str) -> Result<impl Fn(&str) -> Result<Vec<u8>, String>, String> {
    let (port, header) = login(lockfile).ok_or("the lockfile did not read")?;
    let root = game_league::GAME.poll.as_ref().ok_or("League has no root certificate")?.root_pem;
    Ok(move |path: &str| {
        loopback_body((port, root), path, ("Authorization", &header))
            .map_err(|error: GetError| error.to_string())
    })
}

/// A Riot account.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    game_name: String,
    tag_line: String,
    puuid: String,
}

impl Account {
    /// `name#tag`, as the player knows it.
    pub fn riot_id(&self) -> String {
        format!("{}#{}", self.game_name, self.tag_line)
    }
}

/// The account that is signed in.
pub fn signed_in(get: &impl Fn(&str) -> Result<Vec<u8>, String>) -> Result<Account, String> {
    serde_json::from_slice(&get("/lol-summoner/v1/current-summoner")?)
        .map_err(|error| error.to_string())
}

/// The champions' names by id.
pub fn names(
    get: &impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<HashMap<i64, String>, String> {
    history::names(&get(NAMES)?).map_err(|error| error.to_string())
}

/// The last matches of `me` and of the player's `others` (`name#tag`), the oldest first: the
/// client lists the last twenty of an account, whatever is asked for. An account that does not
/// read leaves only its own out.
pub fn matches(
    get: &impl Fn(&str) -> Result<Vec<u8>, String>,
    me: &Account,
    others: &[String],
) -> Result<Vec<Match>, String> {
    let names = names(get)?;
    let read = |puuid: &str| {
        let path = format!("/lol-match-history/v1/products/lol/{puuid}/matches");
        history::matches(&get(&path)?, &names).map_err(|error| error.to_string())
    };
    let mut list = read(&me.puuid)?;
    let own = me.riot_id();
    for other in others.iter().filter(|other| !other.eq_ignore_ascii_case(&own)) {
        match look_up(get, other).and_then(|puuid| read(&puuid)) {
            Ok(more) => list.extend(more),
            Err(error) => tracing::info!("The matches of another account did not read: {error}"),
        }
    }
    list.sort_by_key(|found| found.started);
    list.dedup_by_key(|found| found.started);
    Ok(list)
}

/// The id of the account called `riot_id`, `name#tag`: the client answers with nothing else.
fn look_up(
    get: &impl Fn(&str) -> Result<Vec<u8>, String>,
    riot_id: &str,
) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Found {
        puuid: String,
    }
    let (name, tag) = riot_id.split_once('#').ok_or("an account is name#tag")?;
    let (name, tag) = (encoded(name), encoded(tag));
    let body = get(&format!("/lol-summoner/v1/alias/lookup?gameName={name}&tagLine={tag}"))?;
    let found: Found = serde_json::from_slice(&body).map_err(|error| error.to_string())?;
    Ok(found.puuid)
}

/// `text` as a value in a URL's query.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.extend(
                [byte >> 4, byte & 15]
                    .map(|half| char::from(b"0123456789ABCDEF"[usize::from(half)])),
            );
        }
    }
    out
}

/// The League folder in the text of Riot's `league_of_legends.live.product_settings.yaml`: only
/// one on a drive. Other programs may write that file, and a `\\server` path would sign in there.
fn install_folder(settings: &str) -> Option<&str> {
    let folder =
        settings.lines().find_map(|line| line.strip_prefix("product_install_full_path:"))?;
    let folder = folder.trim().trim_matches('"');
    let on_drive =
        matches!(folder.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic());
    on_drive.then_some(folder)
}

/// The port and the `Authorization` header in a lockfile's text,
/// `name:pid:port:password:protocol`.
fn login(lockfile: &str) -> Option<(u16, String)> {
    let parts: Vec<&str> = lockfile.trim().split(':').collect();
    let [_name, _pid, port, password, "https"] = parts.as_slice() else { return None };
    let port = port.parse().ok().filter(|port| *port > 0)?;
    Some((port, format!("Basic {}", BASE64.encode(format!("riot:{password}")))))
}

/// The text of one of the client's files, unless it is longer than they are.
pub fn read_short(path: &Path) -> Option<String> {
    let mut text = String::new();
    let read = fs::File::open(path).ok()?.take(LONGEST + 1).read_to_string(&mut text).ok()?;
    (read as u64 <= LONGEST).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_read_from_riots_settings() {
        let text = "locale_data:\n    default_locale: \"en_US\"\nproduct_install_full_path: \"D:/Riot Games/League of Legends\"\nproduct_install_root: \"D:/Riot Games\"\n";
        assert_eq!(install_folder(text), Some("D:/Riot Games/League of Legends"));
        assert_eq!(install_folder("locale_data:\n"), None);
    }

    #[test]
    fn a_lockfile_gives_the_port_and_the_header() {
        let header = "Basic cmlvdDpzZWNyZXQ=".to_owned();
        assert_eq!(login("LeagueClient:6916:1713:secret:https"), Some((1713, header)));
        for broken in
            ["", "LeagueClient:1:0:secret:https", "LeagueClient:1:1713:secret:http", "a:b:c"]
        {
            assert_eq!(login(broken), None, "{broken}");
        }
    }

    #[test]
    fn only_a_folder_on_this_pc_is_looked_into() {
        for far in [r"\\server\share", "//server/share", "League of Legends", "C:League"] {
            let text = format!("product_install_full_path: \"{far}\"\n");
            assert_eq!(install_folder(&text), None, "{far}");
        }
    }

    #[test]
    fn a_file_too_long_to_be_the_clients_is_not_read() {
        let path = std::env::temp_dir().join(format!("bsp-lockfile-{}", std::process::id()));
        fs::write(&path, "short").unwrap();
        assert_eq!(read_short(&path).as_deref(), Some("short"));
        fs::write(&path, "x".repeat(100_000)).unwrap();
        assert_eq!(read_short(&path), None);
        fs::remove_file(path).unwrap();
    }

    fn client(path: &str) -> Result<Vec<u8>, String> {
        let game = |created: i64| {
            format!(
                r#"{{"games":{{"games":[{{"gameCreation":{created},"gameDuration":600,"gameMode":"KIWI",
                    "participants":[{{"championId":1,"stats":{{"win":true}}}}]}}]}}}}"#
            )
        };
        let body = match path {
            NAMES => r#"[{"id":1,"name":"Annie"}]"#.to_owned(),
            "/lol-summoner/v1/current-summoner" => {
                r#"{"gameName":"Me","tagLine":"LAN","puuid":"p-me"}"#.to_owned()
            }
            "/lol-summoner/v1/alias/lookup?gameName=mi%20%C3%B1u&tagLine=TWO" => {
                r#"{"puuid":"p-two"}"#.to_owned()
            }
            "/lol-match-history/v1/products/lol/p-me/matches" => game(9_000_000),
            "/lol-match-history/v1/products/lol/p-two/matches" => game(1_000_000),
            _ => return Err(format!("404 {path}")),
        };
        Ok(body.into_bytes())
    }

    #[test]
    fn the_matches_of_all_the_players_accounts_are_read() {
        let me = signed_in(&client).unwrap();
        assert_eq!(me.riot_id(), "Me#LAN");
        let others = ["mi ñu#TWO", "gone#X", "no tag", "Me#LAN"].map(str::to_owned);
        let started = matches(&client, &me, &others).unwrap();
        let started: Vec<i64> = started.iter().map(|found| found.started).collect();
        assert_eq!(started, [1_000_000, 9_000_000], "each once, whatever does not read");
    }
}
