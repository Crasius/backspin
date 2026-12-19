//! What a process's image says about it: a listed game, a remembered detected game, a program in
//! a store's install folder, or a program nothing names. Pure: the watcher
//! ([`crate::watcher`]) feeds it what the scan read, and the evidence (`crate::evidence`) decides
//! by what the process does whether a found or unknown program is a game. No list of program
//! names decides anything.
//!
//! - **Tiers** ([`classify`], the precedence): a built-in game by its executable; else a game the
//!   user added by its executable, wherever it lies; else a store folder in the image path: the
//!   remembered game of that folder's name when its entry holds the executable, a new candidate
//!   ([`Claim::Store`]) when it does not (a launcher, crash reporter or installer beside a
//!   remembered game never rides on its entry; when it passes the rule, its executable joins it)
//!   or when no entry has the name; else a remembered game by its executable; else the program is
//!   unknown. A remembered game the user does not record is no game in every tier, its whole
//!   folder included; it claims [`Claim::Off`], so the watcher can name it for the tray's
//!   "Record `<name>`".
//! - **Store folders** ([`store_folder`]). The path holds one of these anchors, compared without
//!   case, on any drive and at any depth, with a folder after it and the executable inside that
//!   folder: `steamapps\common\<dir>\` (Steam), `Epic Games\<dir>\`, `GOG Galaxy\Games\<dir>\`
//!   and `GOG Games\<dir>\`, `XboxGames\<dir>\`, `Riot Games\<dir>\`,
//!   `Ubisoft Game Launcher\games\<dir>\`, `EA Games\<dir>\`. The game is named `<dir>`.
//! - **Full screen** ([`FullScreenHold`]). The scan marks the foreground window whose client area
//!   covers its monitor's rectangle (`GetMonitorInfoW` `rcMonitor`), so exclusive and borderless
//!   full screen count and a maximised window with a caption does not. The hold asks for the same
//!   window in two scans in a row, so a window that flashes full screen (a splash, a video's
//!   first frame) is not judged as an unknown program.
//! - **Names** ([`DetectedGame::name_from`], [`stem_base`]). A game found by evidence is named by
//!   its window title when it was proven, trimmed, control characters as spaces, at most
//!   [`DetectedGame::NAME_CHARS`] characters; by its executable stem without the engine suffix
//!   (`-Win64-Shipping`, `_dx12`, ...) when the title is empty. The stem without the suffix is
//!   also the base of its id, so a title that changes keeps the game.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_model::game::{DetectedGame, Discovery, GameCatalog, GameProfile, GameStore};

/// Engine suffixes of executable stems, compared without case, stripped from the end in turn.
const ENGINE_SUFFIXES: &[&str] = &[
    "-Win64-Shipping",
    "-WinGDK-Shipping",
    "-Win32-Shipping",
    "-Shipping",
    "-Win64",
    "_Win64",
    "_dx12",
    "_dx11",
    "_vulkan",
    "_x64",
    "-x64",
];

/// What a process's image claims (module doc, Tiers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Claim<'a> {
    /// A built-in game.
    Listed(&'a GameProfile),
    /// A remembered detected game the user records.
    Remembered(&'a DetectedGame),
    /// An executable in a store's folder that no remembered game holds.
    Store { store: GameStore, folder: &'a str },
    /// A program nothing names.
    Unknown,
    /// A remembered detected game the user switched off: no game, named for the tray.
    Off(&'a DetectedGame),
}

/// The claim of the process whose executable is `exe` at `path` (the full image path, when the
/// limited query could read it).
pub(crate) fn classify<'a>(
    catalog: &'a GameCatalog,
    exe: &str,
    path: Option<&'a str>,
) -> Claim<'a> {
    if let Some(game) = catalog.listed_by_executable(exe) {
        return Claim::Listed(game);
    }
    let added =
        |game: &&DetectedGame| game.found == Discovery::Added && game.matches_executable(exe);
    if let Some(game) = catalog.detected().iter().find(added) {
        return remembered(game);
    }
    if let Some((store, folder)) = path.and_then(store_folder) {
        return match catalog.detected_named(folder) {
            Some(game) if !game.record || game.matches_executable(exe) => remembered(game),
            Some(_) | None => Claim::Store { store, folder },
        };
    }
    catalog.detected_by_executable(exe).map_or(Claim::Unknown, remembered)
}

fn remembered(game: &DetectedGame) -> Claim<'_> {
    if game.record { Claim::Remembered(game) } else { Claim::Off(game) }
}

/// The store and the game folder an image path lies in (module doc, Store folders).
pub(crate) fn store_folder(path: &str) -> Option<(GameStore, &str)> {
    let mut parts = path.split(['\\', '/']).filter(|part| !part.is_empty()).peekable();
    let (mut second_last, mut last) = ("", "");
    while let Some(part) = parts.next() {
        let inside = parts.peek().is_some();
        if inside && let Some(store) = anchor(second_last, last) {
            return Some((store, part));
        }
        (second_last, last) = (last, part);
    }
    None
}

/// The store whose install folder ends with the two components before a game folder.
fn anchor(second_last: &str, last: &str) -> Option<GameStore> {
    let is = |part: &str, name: &str| part.eq_ignore_ascii_case(name);
    let store = if is(second_last, "steamapps") && is(last, "common") {
        GameStore::Steam
    } else if is(last, "Epic Games") {
        GameStore::Epic
    } else if is(last, "GOG Games") || (is(second_last, "GOG Galaxy") && is(last, "Games")) {
        GameStore::Gog
    } else if is(last, "XboxGames") {
        GameStore::Xbox
    } else if is(last, "Riot Games") {
        GameStore::Riot
    } else if is(second_last, "Ubisoft Game Launcher") && is(last, "games") {
        GameStore::Ubisoft
    } else if is(last, "EA Games") {
        GameStore::Ea
    } else {
        return None;
    };
    Some(store)
}

/// The executable stem without `.exe` and the engine suffixes (module doc, Names).
pub(crate) fn stem_base(exe: &str) -> &str {
    let mut stem = strip_suffix(exe, ".exe").unwrap_or(exe);
    while let Some(shorter) = ENGINE_SUFFIXES
        .iter()
        .find_map(|suffix| strip_suffix(stem, suffix))
        .filter(|shorter| !shorter.is_empty())
    {
        stem = shorter;
    }
    stem
}

/// `text` without `suffix` at its end, compared without case.
fn strip_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let cut = text.len().checked_sub(suffix.len())?;
    let tail = text.get(cut..)?;
    tail.eq_ignore_ascii_case(suffix).then(|| text.get(..cut)).flatten()
}

/// The two-scan hold of a full-screen window (module doc, Full screen).
#[derive(Debug, Default)]
pub(crate) struct FullScreenHold {
    last: Option<isize>,
}

impl FullScreenHold {
    /// Takes this scan's full-screen foreground window; the window when it held full screen in
    /// the scan before too.
    pub(crate) fn observe(&mut self, window: Option<isize>) -> Option<isize> {
        let held = window.filter(|hwnd| self.last == Some(*hwnd));
        self.last = window;
        held
    }
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
