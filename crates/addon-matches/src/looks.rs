//! Who the player was in a League match and what their champion wore. The history does not tell
//! it, the log the game writes for each match does: the line of the player on this PC holds their
//! name and the skin's number. League deletes old logs, so what they say is kept in a file of the
//! add-on. No other player's line is read.
//!
//! The art comes from the League client on this PC. The client holds the names in its own language
//! alone, so those in the app's come from Riot's public list, which is asked for a champion and
//! hears nothing of the player.

use bsp_i18n::language;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use std::{fs, io};

use bsp_cloud::http;
use bsp_store::atomic::write_json;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::matches::Match;
use crate::{build, portraits, words};

const FILE: &str = "looks.ledger";
/// The names by language and number: a champion's own, or its skin's.
const NAMES: &str = "names.ledger";
/// Riot's public list.
const LIST: &str = "https://ddragon.leagueoflegends.com";
/// What marks the line of the player on this PC.
const LOCAL: &str = "' **LOCAL** - Champion(";
/// The bytes of a log that are read: the players stand in its first 7 KB (our own bound).
const HEAD: u64 = 64 * 1024;
/// How long before a match's start its log may begin, in milliseconds: the loading screen lies
/// between where the start was seen in the game (our own bound).
const LOADING: i64 = 10 * 60_000;
/// How long after it: the client notes the start before the game opens.
const OPENS: i64 = 60_000;

/// The player of one match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// Their name without its tag.
    pub player: String,
    /// The server the match ran on, as players call it; empty when the client did not tell.
    pub region: String,
    /// Riot's word for the player's role ([`words::role`]); `None` in a mode without roles.
    pub role: Option<String>,
    /// The champion's name in Riot's files.
    champion: String,
    /// The client's number of the skin, which names its art; a chroma's is that of its skin.
    skin: i64,
    /// The skin's name in the client's language; empty for a champion without one.
    skin_name: String,
}

/// The app's language as Riot's list calls it.
fn spoken() -> &'static str {
    match language().tag {
        "de" => "de_DE",
        "es" => "es_MX",
        _ => "en_US",
    }
}

type Names = BTreeMap<String, BTreeMap<i64, String>>;

/// The champion as the client describes it.
#[derive(Deserialize)]
struct Champion {
    alias: String,
    skins: Vec<Skin>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Skin {
    id: i64,
    name: String,
    splash_path: String,
    #[serde(default)]
    chromas: Option<Vec<Chroma>>,
}

#[derive(Deserialize)]
struct Chroma {
    id: i64,
}

type Get<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// How the player looked in `found`, if its log told.
pub fn of(folder: &Path, found: &Match) -> Option<Look> {
    read(folder).remove(&found.game?.0)
}

/// The champion of `found` in the skin of `look`, in the app's language as far as it is known.
pub fn champion(folder: &Path, found: &Match, look: Option<&Look>) -> String {
    let names: Names = kept(&folder.join(NAMES));
    let name = |id| names.get(spoken())?.get(&id).cloned();
    let skin = look.and_then(|look| {
        let own = Some(look.skin_name.clone()).filter(|name| !name.is_empty())?;
        Some(name(look.skin).unwrap_or(own))
    });
    skin.or_else(|| name(found.champion_id?)).unwrap_or_else(|| found.champion.clone())
}

/// The art of the champion of `found` in the player's skin, else without one, if it is there.
pub fn art(folder: &Path, found: &Match) -> Option<PathBuf> {
    let bare = found.champion_id? * 1000;
    let worn = of(folder, found).map(|look| look.skin);
    worn.into_iter().chain([bare]).map(|skin| file(folder, skin)).find(|file| file.is_file())
}

fn file(folder: &Path, skin: i64) -> PathBuf {
    folder.join("art").join(format!("{skin}.jpg"))
}

fn read(folder: &Path) -> BTreeMap<i64, Look> {
    kept(&folder.join(FILE))
}

fn kept<T: DeserializeOwned + Default>(file: &Path) -> T {
    let text = fs::read(file).ok();
    text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn keep(folder: &Path, name: &str, value: &impl Serialize) {
    let written = fs::create_dir_all(folder).and_then(|()| write_json(&folder.join(name), value));
    if let Err(error) = written {
        tracing::warn!("{name} was not kept: {error}");
    }
}

/// A GET of Riot's public list.
pub fn list(path: &str) -> Result<Vec<u8>, String> {
    let answer = http::agent(true).get(format!("{LIST}{path}")).call();
    let mut answer = answer.map_err(|error| error.to_string())?;
    answer.body_mut().read_to_vec().map_err(|error| error.to_string())
}

/// Keeps what the game's `logs` say of `matches` and copies the art that is not in `folder` yet;
/// what does not read is asked for again the next time. `get` asks the client, `list` Riot's list.
pub fn fetch(folder: &Path, logs: &Path, matches: &[Match], get: Get<'_>, list: Get<'_>) {
    let mut kept = read(folder);
    let had = kept.len();
    let logs = logs_in(logs);
    let mut champions: HashMap<i64, Option<Champion>> = HashMap::new();
    for found in matches {
        let (Some((game, _)), Some(id)) = (found.game, found.champion_id) else { continue };
        let log = if kept.contains_key(&game) { None } else { log_of(&logs, found.started) };
        let is_here = kept.get(&game).is_some_and(|look| file(folder, look.skin).is_file());
        if is_here || (log.is_none() && art(folder, found).is_some()) {
            continue;
        }
        let ask = || {
            let told = get(&format!("/lol-game-data/assets/v1/champions/{id}.json")).ok()?;
            serde_json::from_slice(&told).ok()
        };
        let Some(champion) = champions.entry(id).or_insert_with(ask) else { continue };
        if let Some(look) = log.and_then(|log| champion.look(id, &local(&log)?)) {
            let region = platform(game, get).unwrap_or_default();
            let region = words::region(&region).to_owned();
            kept.insert(game, Look { region, ..look });
        }
        let worn = kept.get(&game).map_or(id * 1000, |look| look.skin);
        let file = file(folder, worn);
        let skin = champion.skins.iter().find(|skin| skin.id == worn);
        let path = skin.map(|skin| &skin.splash_path).filter(|path| build::is_picture(path));
        if let Some(path) = path.filter(|_| !file.is_file()) {
            portraits::keep(&file, path, get);
        }
    }
    if kept.len() > had {
        keep(folder, FILE, &kept);
    }
    name(folder, kept.values(), list);
}

/// The server the match `game` ran on.
fn platform(game: i64, get: Get<'_>) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Game {
        platform_id: String,
    }
    let told = get(&format!("/lol-match-history/v1/games/{game}")).ok()?;
    Some(serde_json::from_slice::<Game>(&told).ok()?.platform_id)
}

/// Keeps the names of every kept look in the app's language of now.
pub fn translate(folder: &Path, list: Get<'_>) {
    name(folder, read(folder).values(), list);
}

/// Keeps the names of `looks` in the app's language that are not in `folder` yet.
fn name<'a>(folder: &Path, looks: impl Iterator<Item = &'a Look>, list: Get<'_>) {
    let in_language = spoken();
    let mut names: Names = kept(&folder.join(NAMES));
    let here = names.entry(in_language.to_owned()).or_default();
    // Into a URL goes only what a champion is called in Riot's files.
    let is_plain = |look: &&Look| look.champion.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let missing = |look: &&Look| {
        !here.contains_key(&(look.skin / 1000))
            || (!look.skin_name.is_empty() && !here.contains_key(&look.skin))
    };
    let missing: BTreeSet<&str> =
        looks.filter(is_plain).filter(missing).map(|look| look.champion.as_str()).collect();
    if missing.is_empty() {
        return;
    }
    let more = || {
        let versions: Vec<String> = json(&list("/api/versions.json")?)?;
        let version = versions.first().ok_or("no version")?;
        for champion in missing {
            // The one name the two of Riot's lists write differently.
            let id = if champion == "FiddleSticks" { "Fiddlesticks" } else { champion };
            let path = format!("/cdn/{version}/data/{in_language}/champion/{id}.json");
            let told: Listed = json(&list(&path)?)?;
            for champion in told.data.into_values() {
                here.extend(champion.names());
            }
        }
        Ok::<_, String>(())
    };
    if let Err(error) = more() {
        tracing::info!("Not every skin has its name: {error}");
    }
    keep(folder, NAMES, &names);
}

fn json<T: DeserializeOwned>(text: &[u8]) -> Result<T, String> {
    serde_json::from_slice(text).map_err(|error| error.to_string())
}

#[derive(Deserialize)]
struct Listed {
    data: HashMap<String, ListedChampion>,
}

#[derive(Deserialize)]
struct ListedChampion {
    key: String,
    name: String,
    skins: Vec<ListedSkin>,
}

#[derive(Deserialize)]
struct ListedSkin {
    id: String,
    name: String,
}

impl ListedChampion {
    fn names(self) -> impl Iterator<Item = (i64, String)> {
        let skins = self.skins.into_iter().map(|skin| (skin.id, skin.name));
        let all = std::iter::once((self.key, self.name)).chain(skins);
        all.filter_map(|(id, name)| Some((id.parse().ok()?, name)))
    }
}

impl Champion {
    /// The look `told` by a log; `None` when it is of another champion.
    fn look(&self, id: i64, told: &Local) -> Option<Look> {
        if !self.alias.eq_ignore_ascii_case(&told.champion) {
            return None;
        }
        let number = id * 1000 + told.skin;
        let is_worn = |skin: &&Skin| {
            let mut chromas = skin.chromas.iter().flatten();
            skin.id == number || chromas.any(|chroma| chroma.id == number)
        };
        let worn = self.skins.iter().find(is_worn);
        let named = worn.filter(|skin| skin.id != id * 1000);
        Some(Look {
            player: told.player.clone(),
            region: String::new(),
            role: words::role(&told.role).map(|_| told.role.clone()),
            champion: self.alias.clone(),
            skin: worn.map_or(id * 1000, |skin| skin.id),
            skin_name: named.map(|skin| skin.name.clone()).unwrap_or_default(),
        })
    }
}

/// The game's logs in `folder`, a folder for each match, by when they began.
fn logs_in(folder: &Path) -> Vec<(i64, PathBuf)> {
    let began = |entry: fs::DirEntry| {
        let made = entry.metadata().ok().filter(fs::Metadata::is_dir)?.created().ok()?;
        let made = made.duration_since(UNIX_EPOCH).ok()?.as_millis();
        Some((i64::try_from(made).ok()?, entry.path()))
    };
    fs::read_dir(folder).into_iter().flatten().flatten().filter_map(began).collect()
}

/// The log of the match that began at `started`: the last one of those that may be.
fn log_of(logs: &[(i64, PathBuf)], started: i64) -> Option<PathBuf> {
    let near = logs.iter().filter(|(at, _)| (started - LOADING..=started + OPENS).contains(at));
    near.max_by_key(|(at, _)| *at).map(|(_, folder)| folder.clone())
}

/// What a log says of the player on this PC.
#[derive(Debug, PartialEq, Eq)]
struct Local {
    player: String,
    champion: String,
    skin: i64,
    role: String,
}

fn local(folder: &Path) -> Option<Local> {
    let files = fs::read_dir(folder).ok()?.flatten().map(|file| file.path());
    let log = files.into_iter().find(|path| path.to_string_lossy().ends_with("_r3dlog.txt"))?;
    let mut head = Vec::new();
    let read = fs::File::open(log).and_then(|file| file.take(HEAD).read_to_end(&mut head));
    read.inspect_err(|error: &io::Error| tracing::info!("A game's log did not read: {error}"))
        .ok()?;
    line(&String::from_utf8_lossy(&head))
}

/// `… 'Name#TAG' **LOCAL** - Champion(Azir) SkinID(3) TeamBuilderRole(MIDDLE) …`
fn line(log: &str) -> Option<Local> {
    let (before, after) = log.split_once(LOCAL)?;
    let line = before.rsplit('\n').next()?;
    let riot_id = line.split_once('\'')?.1;
    let (champion, rest) = after.split_once(") SkinID(")?;
    let (skin, rest) = rest.split_once(") TeamBuilderRole(")?;
    let (skin, role) = (skin.parse().ok()?, rest.split_once(')')?.0.to_owned());
    let player = riot_id.rsplit_once('#').map_or(riot_id, |(name, _)| name);
    Some(Local { player: player.to_owned(), champion: champion.to_owned(), skin, role })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "000.1| ALWAYS| TeamOrder 4) 'Other#X' - Champion(Elise) SkinID(4) PUUID()\n\
        000.1| ALWAYS| TeamChaos 0) 'Mi 'ñu#LAN' **LOCAL** - Champion(KogMaw) SkinID(12) TeamBuilderRole(MIDDLE) PUUID(x)\n\
        000.1| ALWAYS| TeamChaos 1) 'More#Y' - Champion(Kled) SkinID(1) PUUID()\n";

    #[test]
    fn a_log_tells_only_the_player_on_this_pc() {
        let told = line(LOG).unwrap();
        assert_eq!(
            (told.player.as_str(), told.champion.as_str(), told.skin),
            ("Mi 'ñu", "KogMaw", 12)
        );
        for broken in [
            "",
            "'A#B' **LOCAL** - Champion(Azir",
            "'A#B' **LOCAL** - Champion(A) SkinID(x) TeamBuilderRole(TOP)",
        ] {
            assert_eq!(line(broken), None, "{broken}");
        }
    }

    #[test]
    fn the_log_of_a_match_is_the_last_one_before_it() {
        let log = |at: i64| (at, PathBuf::from(at.to_string()));
        let logs = [log(1_000_000), log(1_200_000), log(1_900_000)];
        let of = |started| log_of(&logs, started);
        assert_eq!(of(1_195_000), Some("1200000".into()), "the client noted it first");
        assert_eq!(of(1_300_000), Some("1200000".into()));
        assert_eq!(of(9_000_000), None);
    }

    #[test]
    fn a_match_keeps_the_skin_its_log_told_and_its_art() {
        let root = std::env::temp_dir().join(format!("bsp-looks-{}", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let (folder, logs) = (root.join("matches"), root.join("logs"));
        fs::create_dir_all(logs.join("one")).unwrap();
        fs::write(logs.join("one").join("one_r3dlog.txt"), LOG).unwrap();
        let now = crate::now();
        let found = |started: i64, game: i64, champion: i64| -> Match {
            serde_json::from_value(serde_json::json!({
                "started": started, "ended": started + 1, "champion": "x", "kills": 1, "deaths": 1,
                "assists": 1, "mode": "KIWI", "champion_id": champion, "game": [game, 1]
            }))
            .unwrap()
        };
        let get = |path: &str| match path {
            "/lol-game-data/assets/v1/champions/96.json" => Ok(r#"{"alias":"KogMaw","skins":[
                {"id":96000,"name":"Kog'Maw","splashPath":"/lol-game-data/assets/bare.jpg"},
                {"id":96010,"name":"Monarca","splashPath":"/lol-game-data/assets/worn.jpg",
                    "chromas":[{"id":96012}]}]}"#
                .as_bytes()
                .to_vec()),
            "/lol-game-data/assets/v1/champions/5.json" => Ok(br#"{"alias":"XinZhao","skins":[
                {"id":5000,"name":"Xin","splashPath":"/lol-summoner/v1/current-summoner"}]}"#
                .to_vec()),
            "/lol-game-data/assets/bare.jpg" | "/lol-game-data/assets/worn.jpg" => {
                Ok(b"\xff\xd8\xff\xdb".to_vec())
            }
            "/lol-match-history/v1/games/1" => Ok(br#"{"platformId":"LA1"}"#.to_vec()),
            _ => Err("404".to_owned()),
        };
        // One with a log, one long ago, and one of another champion than its log says.
        let all = [found(now, 1, 96), found(5, 2, 96), found(now, 3, 5)];
        let list = |path: &str| match path {
            "/api/versions.json" => Ok(br#"["16.24.1","16.23.1"]"#.to_vec()),
            "/cdn/16.24.1/data/en_US/champion/KogMaw.json" => Ok(r#"{"data":{"KogMaw":{
                "key":"96","name":"Kog'Maw","skins":[{"id":"96000","name":"default"},
                {"id":"96010","name":"Monarch Kog'Maw"}]}}}"#
                .as_bytes()
                .to_vec()),
            _ => Err("404".to_owned()),
        };
        fetch(&folder, &logs, &all, &get, &|_| Err("offline".to_owned()));
        let look = of(&folder, &all[0]).unwrap();
        assert_eq!((look.player.as_str(), look.region.as_str()), ("Mi 'ñu", "LAN"));
        assert_eq!((look.role.as_deref(), look.skin), (Some("MIDDLE"), 96_010), "its chroma");
        let called = |found| champion(&folder, found, of(&folder, found).as_ref());
        assert_eq!(called(&all[0]), "Monarca", "the client's own word until the list answers");
        assert_eq!(art(&folder, &all[0]), Some(file(&folder, 96_010)));
        assert_eq!(
            (of(&folder, &all[1]), art(&folder, &all[1])),
            (None, Some(file(&folder, 96_000)))
        );
        assert_eq!((of(&folder, &all[2]), art(&folder, &all[2])), (None, None));
        // League deletes the log; what it told stays, and nothing is asked for again.
        fs::remove_dir_all(&logs).unwrap();
        fetch(&folder, &logs, &all[..2], &|path| panic!("{path} is here already"), &list);
        assert_eq!(called(&all[0]), "Monarch Kog'Maw");
        assert_eq!(called(&all[1]), "Kog'Maw", "no skin is known");
        fetch(&folder, &logs, &all[..2], &get, &|path| panic!("{path} is here already"));
        assert_eq!(of(&folder, &all[0]), Some(look));
        fs::remove_dir_all(root).unwrap();
    }
}
