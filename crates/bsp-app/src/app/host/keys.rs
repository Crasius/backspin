//! The keys of what add-ons add: their actions, their pages and their menu entries that have one.
//! This is the one place that says who has a key; every surface reads it from the contribution
//! ([`Places::set_keys`]), and the settings' page Keys shows and changes it
//! ([`ui_settings::AddonKey`]).
//!
//! - **Backspin's own keys win**, the ones the user set and the fixed ones. An action runs on every
//!   page and a page opens from every other, so all of them are taken for those; a menu entry's key
//!   works on the wall alone, so the player's are free there.
//! - **Then what the user chose, the latest first**, then what the add-ons ask for in their order.
//!   Who comes second has no key, and its row says who uses it, until the user decides.
//! - **What is one thing to the user has one key**: pieces of an add-on that say they do the same
//!   ([`Contribution::action`]), a menu's entry and the command beside it. Never by the words shown:
//!   two actions can read alike in one language and not in the next.
//! - Two that stand only in different games never meet, so both may have the same key.
//!
//! The choice is kept as the contract writes keys, by the action's name; an empty one is "no key".

use std::collections::HashMap;

use backspin_contract::link::AddonState;
use backspin_contract::place::{Contribution, Place};
use bsp_i18n::{language, t};
use bsp_model::settings::{Hotkey, HotkeyAction, HotkeySettings, Modifiers as Held};
use egui::{Key, Modifiers};
use ui_settings::AddonKey;
use ui_settings::logic::hotkeys;
use ui_theme::keys::virtual_key;

use super::details::piece_key;
use super::key_text;
use crate::app::App;

/// The keys the app reads on the wall and on every page.
const WALL: [(Modifiers, Key); 27] = [
    (Modifiers::COMMAND, Key::K),
    (Modifiers::COMMAND, Key::Num1),
    (Modifiers::COMMAND, Key::Comma),
    (Modifiers::COMMAND, Key::A),
    (Modifiers::COMMAND, Key::B),
    (Modifiers::COMMAND, Key::C),
    (Modifiers::COMMAND, Key::F),
    (Modifiers::COMMAND, Key::Num0),
    (Modifiers::COMMAND, Key::Plus),
    (Modifiers::COMMAND, Key::Equals),
    (Modifiers::COMMAND, Key::Minus),
    (Modifiers::ALT, Key::ArrowLeft),
    (Modifiers::ALT, Key::ArrowRight),
    (Modifiers::SHIFT, Key::F10),
    (Modifiers::NONE, Key::F),
    (Modifiers::NONE, Key::F2),
    (Modifiers::NONE, Key::I),
    (Modifiers::NONE, Key::X),
    (Modifiers::NONE, Key::Delete),
    (Modifiers::NONE, Key::Space),
    (Modifiers::NONE, Key::Enter),
    (Modifiers::NONE, Key::Escape),
    (Modifiers::NONE, Key::Tab),
    (Modifiers::NONE, Key::ArrowLeft),
    (Modifiers::NONE, Key::ArrowRight),
    (Modifiers::NONE, Key::ArrowUp),
    (Modifiers::NONE, Key::ArrowDown),
];

/// The player's beside those (`ui_editor`'s keys sheet).
const PLAYER: [(Modifiers, Key); 10] = [
    (Modifiers::NONE, Key::Comma),
    (Modifiers::NONE, Key::Period),
    (Modifiers::NONE, Key::J),
    (Modifiers::NONE, Key::L),
    (Modifiers::NONE, Key::M),
    (Modifiers::NONE, Key::E),
    (Modifiers::NONE, Key::O),
    (Modifiers::NONE, Key::T),
    (Modifiers::SHIFT, Key::ArrowLeft),
    (Modifiers::SHIFT, Key::ArrowRight),
];

/// What the keys follow from, to see that it changed.
#[derive(Clone, PartialEq)]
struct Seen {
    own: HotkeySettings,
    hidden: Vec<String>,
    chosen: Vec<(String, String)>,
    refused: Option<(String, String)>,
    language: &'static str,
}

#[derive(Default)]
pub struct Keys {
    seen: Option<Seen>,
    lines: Vec<Line>,
    /// The line whose new key was refused, and why.
    refused: Option<(String, String)>,
}

/// One thing with a key.
#[derive(Debug)]
struct Line {
    /// What it does, `add-on/action`: the user's choice hangs on it.
    id: String,
    addon_name: String,
    title: String,
    /// Its pieces, `add-on/piece`.
    pieces: Vec<String>,
    /// The games it stands in; none means all.
    games: Vec<String>,
    /// It works on every page, not on the wall alone.
    is_everywhere: bool,
    /// What the add-on asks for.
    asked: Hotkey,
    key: Option<Hotkey>,
    /// Who has the key it would have.
    used_by: Option<(Hotkey, String)>,
}

impl Line {
    fn meets(&self, other: &Self) -> bool {
        let is_every = self.games.is_empty() || other.games.is_empty();
        is_every || self.games.iter().any(|game| other.games.contains(game))
    }
}

/// Before the settings draw: who has which key, when something of it changed (`is_new`: the
/// add-ons did).
pub fn follow(app: &mut App, is_new: bool) {
    let own = &app.settings.settings().hotkeys;
    let state = &app.ui_state;
    let tag = language().tag;
    let is_same = app.host.keys.seen.as_ref().is_some_and(|seen| {
        seen.own == *own
            && seen.hidden == state.hidden_pieces
            && seen.chosen == state.addon_keys
            && seen.refused == app.host.keys.refused
            && seen.language == tag
    });
    if is_same && !is_new {
        return;
    }
    let addons = app.host.places.addons();
    let lines = lines(&addons, &state.hidden_pieces, &state.addon_keys, own);
    let mut keys = HashMap::new();
    for line in &lines {
        for piece in &line.pieces {
            keys.insert(piece.clone(), line.key.and_then(key_text::written));
        }
    }
    let refused = app.host.keys.refused.clone();
    let shown = lines.iter().map(|line| AddonKey {
        id: line.id.clone(),
        label: line.title.clone(),
        addon: line.addon_name.clone(),
        key: line.key,
        note: match (&refused, &line.used_by) {
            (Some((id, why)), _) if *id == line.id => Some(why.clone()),
            (_, Some((key, name))) => Some(used_by(name, *key)),
            _ => None,
        },
    });
    let shown = shown.collect();
    let seen = Seen {
        own: own.clone(),
        hidden: state.hidden_pieces.clone(),
        chosen: state.addon_keys.clone(),
        refused,
        language: tag,
    };
    app.settings.set_addon_keys(shown);
    app.host.places.set_keys(keys);
    app.host.keys.seen = Some(seen);
    app.host.keys.lines = lines;
}

/// After the settings drew: the key the user gave a line, or took from it.
pub fn take(app: &mut App) {
    let Some((id, key)) = app.settings.take_addon_key() else { return };
    let Some(line) = app.host.keys.lines.iter().find(|line| line.id == id) else { return };
    let own = &app.settings.settings().hotkeys;
    let refused = key.and_then(|key| match taken(own, key, line.is_everywhere) {
        Some(name) => Some(used_by(&name, key)),
        // The app itself hears no mouse button and no Windows key.
        None if key.modifiers.contains(Held::WIN) || key_text::written(key).is_none() => {
            Some(t!("addon_keys.no", key = key.label()))
        }
        None => None,
    });
    if refused.is_none() {
        let chosen = &mut app.ui_state.addon_keys;
        chosen.retain(|(action, _)| *action != id);
        chosen.insert(0, (id.clone(), key.and_then(key_text::written).unwrap_or_default()));
    }
    app.host.keys.refused = refused.map(|why| (id, why));
}

fn used_by(name: &str, key: Hotkey) -> String {
    t!("addon_keys.used_by", name, key = key.label())
}

/// Backspin's own use of `key`: the action the user gave it, or a key the app fixes.
fn taken(own: &HotkeySettings, key: Hotkey, is_everywhere: bool) -> Option<String> {
    let set = HotkeyAction::ALL.into_iter().find(|action| own.binding(*action) == Some(key));
    if let Some(action) = set {
        return Some(hotkeys::name(action).to_owned());
    }
    let is_it = |(held, fixed): &(Modifiers, Key)| {
        let bits = [(held.command, Held::CTRL), (held.alt, Held::ALT), (held.shift, Held::SHIFT)];
        let bits = bits.into_iter().filter(|(is_held, _)| *is_held);
        let bits = bits.fold(Held::NONE, |all, (_, bit)| all.union(bit));
        virtual_key(*fixed).is_some_and(|code| Hotkey::key(bits, code) == key)
    };
    let is_fixed = WALL.iter().any(is_it) || (is_everywhere && PLAYER.iter().any(is_it));
    is_fixed.then(|| "Backspin".to_owned())
}

/// The key `piece` asks for: its own, or the one another piece says that does the same.
fn asked(all: &[Contribution], piece: &Contribution) -> Option<Hotkey> {
    let same = all.iter().filter(|other| other.action() == piece.action());
    let mut keys = std::iter::once(piece).chain(same).filter_map(|own| own.key.as_deref());
    keys.find_map(key_text::hotkey)
}

/// Every thing with a key of the add-ons that are on, in their order, and who has it (module doc).
fn lines(
    addons: &[AddonState],
    hidden: &[String],
    chosen: &[(String, String)],
    own: &HotkeySettings,
) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for addon in addons.iter().filter(|addon| addon.is_on) {
        let id = &addon.package.id;
        for piece in &addon.package.setup.contributions {
            let Some(asked) = asked(&addon.package.setup.contributions, piece) else { continue };
            let name = piece_key(id, &piece.id);
            if hidden.contains(&name) {
                continue;
            }
            let title = if piece.title.is_empty() { &addon.package.name } else { &piece.title };
            let is_everywhere = matches!(piece.place, Place::Command | Place::Page);
            let action = piece_key(id, piece.action());
            if let Some(line) = lines.iter_mut().find(|line| line.id == action) {
                line.pieces.push(name);
                line.is_everywhere |= is_everywhere;
                match &piece.game {
                    Some(game) if !line.games.is_empty() => line.games.push(game.clone()),
                    Some(_) => {}
                    None => line.games.clear(),
                }
                continue;
            }
            lines.push(Line {
                id: action,
                addon_name: addon.package.name.clone(),
                title: title.clone(),
                pieces: vec![name],
                games: piece.game.iter().cloned().collect(),
                is_everywhere,
                asked,
                key: None,
                used_by: None,
            });
        }
    }
    let choice = |line: &Line| chosen.iter().position(|(action, _)| *action == line.id);
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by_key(|at| choice(&lines[*at]).unwrap_or(usize::MAX));
    for at in order {
        let line = &lines[at];
        let wanted = match choice(line) {
            Some(choice) => key_text::hotkey(&chosen[choice].1),
            None => Some(line.asked),
        };
        let Some(key) = wanted else { continue };
        let holder = taken(own, key, line.is_everywhere).or_else(|| {
            let mut others = lines.iter().filter(|other| other.key == Some(key));
            others.find(|other| other.meets(line)).map(|other| other.title.clone())
        });
        match holder {
            Some(name) => lines[at].used_by = Some((key, name)),
            None => lines[at].key = Some(key),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::{Package, Setup};

    use super::*;

    fn piece(id: &str, place: Place, title: &str, key: &str) -> Contribution {
        let mut piece = Contribution::new(id, place, title);
        piece.key = Some(key.to_owned());
        piece
    }

    fn addon(id: &str, contributions: Vec<Contribution>) -> AddonState {
        let setup = Setup { contributions, ..Setup::default() };
        let package =
            Package { id: id.to_owned(), name: id.to_owned(), setup, ..Package::default() };
        AddonState { package, is_on: true, ..AddonState::default() }
    }

    /// Each line's key, and who uses the one it would have.
    fn said(addons: &[AddonState], chosen: &[(&str, &str)]) -> Vec<String> {
        let chosen: Vec<_> =
            chosen.iter().map(|(piece, key)| ((*piece).to_owned(), (*key).to_owned())).collect();
        let lines = lines(addons, &[], &chosen, &HotkeySettings::default());
        let said = lines.iter().map(|line| {
            let key = line.key.and_then(key_text::written).unwrap_or_default();
            let used = line.used_by.as_ref().map(|(_, name)| format!(" used by {name}"));
            format!("{}: {key}{}", line.title, used.unwrap_or_default())
        });
        said.collect()
    }

    #[test]
    fn the_first_has_the_key_and_the_users_latest_choice_comes_before_it() {
        let addons = [
            addon("a", vec![piece("go", Place::Command, "Go", "Ctrl+M")]),
            addon("b", vec![piece("run", Place::Command, "Run", "ctrl+m")]),
        ];
        assert_eq!(said(&addons, &[]), ["Go: Ctrl+M", "Run:  used by Go"]);
        assert_eq!(said(&addons, &[("b/run", "Ctrl+M")]), ["Go:  used by Run", "Run: Ctrl+M"]);
        assert_eq!(said(&addons, &[("b/run", "Ctrl+J")]), ["Go: Ctrl+M", "Run: Ctrl+J"]);
        assert_eq!(
            said(&addons, &[("a/go", "")]),
            ["Go: ", "Run: Ctrl+M"],
            "a key given up is free"
        );
        let both = [("a/go", "Ctrl+J"), ("b/run", "Ctrl+J")];
        assert_eq!(
            said(&addons, &both),
            ["Go: Ctrl+J", "Run:  used by Go"],
            "the latest stands first"
        );
    }

    #[test]
    fn backspins_own_win_and_the_players_only_where_the_player_is() {
        let addons = [addon(
            "a",
            vec![
                piece("copy", Place::ClipMenu, "Copy", "Ctrl+C"),
                piece("tags", Place::ClipMenu, "Tags", "T"),
                piece("tell", Place::Command, "Tell", "T"),
            ],
        )];
        let expected = ["Copy:  used by Backspin", "Tags: T", "Tell:  used by Backspin"];
        assert_eq!(said(&addons, &[]), expected);
        assert_eq!(said(&addons, &[("a/copy", "Ctrl+C")])[0], expected[0], "chosen or not");
    }

    #[test]
    fn one_thing_has_one_key_and_two_games_never_meet() {
        let of = |game: &str, id: &str, title: &str| {
            let mut piece = piece(id, Place::ClipMenu, title, "Ctrl+M");
            piece.game = Some(game.to_owned());
            piece
        };
        let mut now = Contribution::new("send-now", Place::Command, "Send the last one");
        now.action = Some("send".to_owned());
        let one = [addon("a", vec![piece("send", Place::ClipMenu, "Send", "Ctrl+D"), now])];
        assert_eq!(said(&one, &[]), ["Send: Ctrl+D"], "one says the key for both");
        assert_eq!(said(&one, &[("a/send", "Ctrl+J")]), ["Send: Ctrl+J"]);
        let two = [
            addon("cs2", vec![of("cs2", "match", "CS2 match")]),
            addon("lol", vec![of("lol", "match", "League match")]),
        ];
        assert_eq!(said(&two, &[]), ["CS2 match: Ctrl+M", "League match: Ctrl+M"]);
    }

    /// Regression: they were one thing by their words, so a language that says both alike gave the
    /// two one key and moved the user's choice from one to the other.
    #[test]
    fn two_actions_that_read_alike_stay_two() {
        let addons = [addon(
            "a",
            vec![
                piece("send", Place::ClipMenu, "Senden", "Ctrl+D"),
                piece("share", Place::Command, "Senden", "Ctrl+D"),
            ],
        )];
        assert_eq!(said(&addons, &[]), ["Senden: Ctrl+D", "Senden:  used by Senden"]);
        assert_eq!(said(&addons, &[("a/share", "Ctrl+J")]), ["Senden: Ctrl+D", "Senden: Ctrl+J"]);
    }
}
