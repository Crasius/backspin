//! The words the window shows about the recorder ([`Words`]): the state line in the library's
//! head, the notice's alerts and the game names they use, rebuilt by [`rebuild`] only
//! when what they are built from changed.

use bsp_i18n::{Language, in_english, language};
use bsp_model::game::GameCatalog;
use ui_widgets::feedback::status_line::{Dot, StatusLine};

use super::notice::{self, Alert};
use super::{App, status};

/// The words the window shows about the recorder, rebuilt when the link, the settings or the
/// recorder's lists of detected games and integrations or the language change; first built in the
/// first pass, before any draws.
pub(super) struct Words {
    /// The games the state and the notice name: the built-in, the user's and the detected ones.
    pub(super) games: GameCatalog,
    /// The recorder's state in the library's head.
    pub(super) state: StatusLine,
    pub(super) alerts: Vec<Alert>,
    /// The same alerts in English: which problems they are, whatever language shows them.
    pub(super) problems: Vec<Alert>,
    /// The [`Self::problems`] the user hid; they stay hidden while the set is the same.
    pub(super) hidden: Option<Vec<Alert>>,
    /// What the words were built from: the link's revision, the settings' revision, the count of
    /// detected-games lists and the integrations' revision.
    pub(super) built_from: Option<(u64, u64, u64, u64)>,
    /// The language they are in.
    language: &'static Language,
}

impl Words {
    pub(super) fn new() -> Self {
        Self {
            games: bsp_games::catalog(),
            state: StatusLine::plain(String::new(), Dot::Quiet),
            alerts: Vec::new(),
            problems: Vec::new(),
            hidden: None,
            built_from: None,
            language: language(),
        }
    }
}

/// The state line, the notice and the game names, when the link, the settings, the detected
/// games or the integrations changed.
pub(super) fn rebuild(app: &mut App) {
    let (detected, lists) = app.settings.detected_games();
    let (integrations, integrations_revision) = app.settings.integrations();
    let from = (app.link.revision(), app.settings.revision(), lists, integrations_revision);
    if app.words.built_from == Some(from) && app.words.language == language() {
        return;
    }
    let games_changed = app.words.built_from.is_none_or(|(_, _, lists, _)| lists != from.2);
    if games_changed {
        app.words.games = bsp_games::catalog().with_detected(detected);
    }
    let (state, status) = (app.link.state(), app.link.status());
    app.words.state = status::line(state, status, &app.words.games);
    let facts = notice::Facts {
        link: state,
        status,
        exe: &app.recorder_exe,
        version: env!("CARGO_PKG_VERSION"),
        integrations,
        games: &app.words.games,
    };
    app.words.alerts = notice::alerts(&facts);
    app.words.problems = in_english(|| notice::alerts(&facts));
    if app.words.hidden.as_ref().is_some_and(|hidden| *hidden != app.words.problems) {
        app.words.hidden = None;
    }
    app.words.built_from = Some(from);
    app.words.language = language();
}
