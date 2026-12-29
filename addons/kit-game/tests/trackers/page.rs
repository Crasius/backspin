//! The table of `docs/addons/games.md`, held against the games' packages.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// A game's line of the table.
pub struct Row {
    pub name: String,
    pub id: String,
    pub session: BTreeSet<String>,
    pub facts: Vec<String>,
    pub moments: BTreeSet<String>,
}

fn root() -> PathBuf {
    Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it")).join("../..")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The words in code marks in a cell.
fn words(cell: &str) -> impl Iterator<Item = String> {
    cell.split('`').skip(1).step_by(2).map(str::to_owned)
}

fn rows() -> Vec<Row> {
    let page = read(&root().join("docs/addons/games.md"));
    let lines = page.lines().skip_while(|line| !line.starts_with("|---")).skip(1);
    let lines = lines.take_while(|line| line.starts_with('|'));
    let row = |line: &str| {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let [name, id, session, facts, moments] = cells.as_slice() else {
            panic!("five cells: {line}")
        };
        Row {
            name: (*name).to_owned(),
            id: words(id).collect(),
            session: words(session).collect(),
            facts: words(facts).collect(),
            moments: words(moments).collect(),
        }
    };
    lines.map(row).collect()
}

/// The line of the game `id`.
pub fn row(id: &str) -> Row {
    let row = rows().into_iter().find(|row| row.id == id);
    row.unwrap_or_else(|| panic!("{id} is missing in docs/addons/games.md"))
}

/// What a game is, as its package says it: the code's own words, or the data of a package
/// without code. `None` for a package that brings no game.
fn game_of(folder: &Path) -> Option<Value> {
    let data = folder.join("addon.json");
    if data.exists() {
        let package: Value = serde_json::from_str(&read(&data)).unwrap();
        let game = package["games"].get(0)?.as_str()?;
        return Some(serde_json::from_str(game).unwrap());
    }
    let games = [
        &game_aimlab::GAME,
        &game_cs2::GAME,
        &game_dota2::GAME,
        &game_kovaaks::GAME,
        &game_league::GAME,
        &game_valorant::GAME,
    ];
    let name = folder.file_name()?.to_str()?;
    let game = games.into_iter().find(|game| game.id.to_string() == name)?;
    Some(serde_json::from_str(&game.to_json().unwrap()).unwrap())
}

/// Every game has its line, with the moments it declares and the facts of the packages it uses.
#[test]
fn the_page_says_what_the_packages_say() {
    let mut rows = rows();
    for folder in std::fs::read_dir(root().join("addons")).unwrap() {
        let folder = folder.unwrap().path();
        let Some(game) = game_of(&folder) else { continue };
        let id = game["id"].as_str().unwrap();
        let at = rows.iter().position(|row| row.id == id);
        let row = rows.remove(at.unwrap_or_else(|| panic!("{id} is missing on the page")));
        assert_eq!(row.name, game["name"].as_str().unwrap());
        let events = game["events"].as_array().unwrap().iter();
        let events: BTreeSet<String> =
            events.map(|event| event["id"].as_str().unwrap().to_owned()).collect();
        assert_eq!(row.moments, events, "the moments of {id}");
        let manifest = std::fs::read_to_string(folder.join("Cargo.toml")).unwrap_or_default();
        let kits = [("kit-matches", "InMatch"), ("kit-runs", "Run")];
        let facts = kits.iter().filter(|(kit, _)| manifest.contains(&format!("\n{kit}")));
        assert_eq!(row.facts, facts.map(|(_, fact)| *fact).collect::<Vec<_>>(), "{id}");
    }
    let unknown: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert!(unknown.is_empty(), "no package: {unknown:?}");
}
