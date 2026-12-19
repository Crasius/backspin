//! The shipped profiles for the tests of the rules: the real masks and thresholds, found through
//! the registry (`bsp-games`), so the tests follow the profiles the recorder ships. THE FINALS'
//! reads a banner, a word left of a name; Battlefield 6's reads a row of score tags; Deadlock's
//! counts badges that stand side by side; Apex Legends' reads words of several parts. And the steps a test takes to load an edited copy of
//! them.

use bsp_integration::Game;
use bsp_model::event::{EventDef, EventKind};
use bsp_model::game::GameId;

use super::{MANIFEST_FILE, Manifest, PROFILE_FILE, Profile, ProfileError};
use crate::sha256::sha256_hex;

/// The registered game `id`.
pub(crate) fn game(id: &str) -> &'static Game {
    bsp_games::by_id(&GameId::new(id)).expect("the game is registered")
}

/// The kind `id` as the game `game` declares it.
pub(crate) fn kind(game: &str, id: &str) -> EventKind {
    EventKind::of(self::game(game).event(id).expect("the game declares the kind"))
}

/// THE FINALS' profile in its first HUD language.
pub(crate) fn the_finals() -> Profile {
    let game = bsp_games::by_id(&GameId::new("the-finals")).expect("THE FINALS is registered");
    Profile::for_game(game, None).expect("the shipped profile loads")
}

/// THE FINALS' files in its first HUD language, owned so a test can break them.
pub(crate) fn the_finals_files() -> Vec<(String, Vec<u8>)> {
    let game = bsp_games::by_id(&GameId::new("the-finals")).expect("THE FINALS is registered");
    let language = game.hud.as_ref().and_then(|hud| hud.language(None)).expect("a language");
    language.files.iter().map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())).collect()
}

/// Battlefield 6's profile in its first HUD language.
pub(crate) fn battlefield_6() -> Profile {
    let game =
        bsp_games::by_id(&GameId::new("battlefield-6")).expect("Battlefield 6 is registered");
    Profile::for_game(game, None).expect("the shipped profile loads")
}

/// Battlefield 6's files in its first HUD language, owned so a test can break them.
pub(crate) fn battlefield_6_files() -> Vec<(String, Vec<u8>)> {
    let game =
        bsp_games::by_id(&GameId::new("battlefield-6")).expect("Battlefield 6 is registered");
    let language = game.hud.as_ref().and_then(|hud| hud.language(None)).expect("a language");
    language.files.iter().map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())).collect()
}

/// Deadlock's profile in its first HUD language.
pub(crate) fn deadlock() -> Profile {
    Profile::for_game(game("deadlock"), None).expect("the shipped profile loads")
}

/// Deadlock's files in its first HUD language, owned so a test can break them.
pub(crate) fn deadlock_files() -> Vec<(String, Vec<u8>)> {
    let language = game("deadlock").hud.as_ref().and_then(|hud| hud.language(None));
    let language = language.expect("a language");
    language.files.iter().map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())).collect()
}

/// Apex Legends' profile in its first HUD language.
pub(crate) fn apex_legends() -> Profile {
    Profile::for_game(game("apex-legends"), None).expect("the shipped profile loads")
}

/// Apex Legends' files in its first HUD language, owned so a test can edit them.
pub(crate) fn apex_legends_files() -> Vec<(String, Vec<u8>)> {
    let language = game("apex-legends").hud.as_ref().and_then(|hud| hud.language(None));
    let language = language.expect("a language");
    language.files.iter().map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())).collect()
}

/// Rewrites the manifest's hashes for the current files, as `detect-eval manifest` does.
pub(crate) fn rehash(files: &mut [(String, Vec<u8>)]) {
    let hashes: Vec<(String, String)> = files
        .iter()
        .filter(|(name, _)| name != MANIFEST_FILE)
        .map(|(name, bytes)| (name.clone(), sha256_hex(bytes)))
        .collect();
    let (_, manifest) =
        files.iter_mut().find(|(name, _)| name == MANIFEST_FILE).expect("a manifest");
    let mut parsed: Manifest = serde_json::from_slice(manifest).expect("the manifest parses");
    parsed.files = hashes.into_iter().collect();
    *manifest = serde_json::to_vec_pretty(&parsed).expect("the manifest writes");
}

/// `files` with `edit` applied to the profile's JSON and the manifest's hashes made anew.
pub(crate) fn edited(
    mut files: Vec<(String, Vec<u8>)>,
    edit: impl FnOnce(&mut serde_json::Value),
) -> Vec<(String, Vec<u8>)> {
    let (_, bytes) = files.iter_mut().find(|(name, _)| name == PROFILE_FILE).expect("a profile");
    let mut json: serde_json::Value = serde_json::from_slice(bytes).expect("the profile parses");
    edit(&mut json);
    *bytes = serde_json::to_vec_pretty(&json).expect("the profile writes");
    rehash(&mut files);
    files
}

/// THE FINALS' profile with its `ELIMINATED` banner (action 0) reporting a `headshot` that
/// counts as a kill, loaded against THE FINALS' kinds plus Battlefield 6's `headshot`
/// definition, which it returns too.
pub(crate) fn the_finals_with_headshot() -> (Profile, &'static EventDef) {
    let headshot = game("battlefield-6").event("headshot").expect("Battlefield 6 declares it");
    let mut events = game("the-finals").events.to_vec();
    events.push(headshot);
    let files = edited(the_finals_files(), |json| {
        json["banner"]["actions"][0]["event"] = "headshot".into();
    });
    (load(&files, &events).expect("the edited profile loads"), headshot)
}

/// Loads `files` with the ids resolved against `events`.
pub(crate) fn load(
    files: &[(String, Vec<u8>)],
    events: &[&'static EventDef],
) -> Result<Profile, ProfileError> {
    let view: Vec<(&str, &[u8])> =
        files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    Profile::from_files(&view, events)
}
