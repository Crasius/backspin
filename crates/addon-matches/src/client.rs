//! Where the League client of this PC answers, and the two lists read from it.
//!
//! The client writes a `lockfile` into its folder while it runs: its port on 127.0.0.1 and a
//! password for this run. The password goes into the request's header and nowhere else: no log
//! line and no file of ours holds it. Only lists are read; nothing is sent or changed.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_events::poll::GetError;
use bsp_events::report::loopback_get;

use crate::history;
use crate::matches::Match;

const SETTINGS: &str =
    r"Riot Games\Metadata\league_of_legends.live\league_of_legends.live.product_settings.yaml";
const NAMES: &str = "/lol-game-data/assets/v1/champion-summary.json";
/// The longest settings file or lockfile read, in bytes (our own bound; both are under 2 KB).
const LONGEST: u64 = 64 * 1024;
/// The matches one answer lists.
const PAGE: usize = 20;
/// The answers asked for the first time a client is seen: the last hundred matches.
const PAGES: usize = 5;

/// The League client's lockfile, whether or not it is there now.
pub fn lockfile() -> Option<PathBuf> {
    let settings = Path::new(&env::var_os("ProgramData")?).join(SETTINGS);
    let text = read_short(&settings)?;
    Some(Path::new(install_folder(&text)?).join("lockfile"))
}

/// The player's last matches from the client whose lockfile reads `lockfile`, the oldest first:
/// the last page, or with `all` as many as [`PAGES`] hold.
pub fn matches(lockfile: &str, all: bool) -> Result<Vec<Match>, String> {
    let (port, header) = login(lockfile).ok_or("the lockfile did not read")?;
    let root = game_league::GAME.poll.as_ref().ok_or("League has no root certificate")?.root_pem;
    let get = |path: &str| {
        loopback_get((port, root), path, ("Authorization", &header))
            .map_err(|error: GetError| error.to_string())
    };
    let names = history::names(&get(NAMES)?).map_err(|error| error.to_string())?;
    let mut list = Vec::new();
    for page in 0..if all { PAGES } else { 1 } {
        let (from, to) = (page * PAGE, (page + 1) * PAGE - 1);
        let path = format!(
            "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex={from}&endIndex={to}"
        );
        // Asked twice, since the older matches are asked for only once per run of the client.
        let read = get(&path)
            .or_else(|_| get(&path))
            .and_then(|body| history::matches(&body, &names).map_err(|error| error.to_string()));
        match read {
            Ok(more) if more.is_empty() => break,
            Ok(more) => list.extend(more),
            Err(error) if page == 0 => return Err(error),
            Err(error) => {
                tracing::info!("The older matches did not read: {error}");
                break;
            }
        }
    }
    list.sort_by_key(|found| found.started);
    list.dedup_by_key(|found| found.started);
    Ok(list)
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
}
