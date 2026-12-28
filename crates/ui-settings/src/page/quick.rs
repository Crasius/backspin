//! What the app's quick settings (the popover under the library head's recorder state) ask of the
//! settings: a game's page or the Add a game dialog opened from outside, a game's picture, the few
//! settings they edit in place ([`Knob`]), what an hour of play takes with them ([`per_hour`]), the
//! microphone chosen in one dropdown, the app's language, and the restart that waits for Apply.
//!
//! **One write path.** A knob is the Settings page's own row control (`crate::ui::bind`), drawn
//! with the page's widgets, values and ranges, and committed through the page's commit: saved at
//! once and sent to the recorder (`ReloadSettings`), or held for Apply while it would restart a
//! running game's replay buffer (`logic::live`). Nothing here writes the settings another way.
//!
//! **The scope** ([`Scope`]). "Only `<game>`" shows the effective values of the game the popover
//! picked (`Settings::for_game`) and makes every change the game's own, as its Recording and Audio
//! tabs do (`SettingsPage::in_game`). "All games", and every row without a picked game, shows and
//! writes the defaults; a row whose game has a value of its own still wears the mark, since a
//! default the user changes there does not reach that game. The popover starts at "Only" whenever
//! it has a game, so a write to all games is a choice, never what a change does by itself.
//!
//! **The microphone.** One list: "Off", then the Audio page's list (the Windows default first,
//! then every other device). It reads and writes the scope's values as a knob does.

use bsp_i18n::{Text, t, text};
use bsp_model::game::GameId;
#[cfg(any(test, feature = "test-support"))]
use bsp_model::settings::LanguageChoice;
use bsp_model::settings::{GameField, Settings};
use egui::{Context, Id, TextureHandle, Ui};

use super::{Page, SettingsPage};
use crate::logic::fields::Field;
use crate::logic::lists::quality::Hour;
use crate::save::When;
use crate::ui::art::Kind;
use crate::ui::game::Tab;
use crate::ui::table::RowId;

/// The word of the list's first entry.
pub const MICROPHONE_OFF: Text = text!("quick.microphone_off");

/// A setting the quick settings edit in place, with the Settings page's control for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    /// Game window or whole monitor (Recording, Record).
    Capture,
    Resolution,
    FrameRate,
    /// A preset, a bitrate of the user's own or constant quality (`logic::lists::quality`).
    QualityBy,
    /// The bitrate or the quality level, as "Quality" has it.
    Rate,
    /// The replay buffer's length (Recording, Keep the last).
    KeepLast,
    /// The other apps' sound (Audio, Other apps).
    OtherApps,
}

impl Knob {
    /// The knobs in the popover's order.
    pub const ALL: [Self; 7] = [
        Self::Capture,
        Self::Resolution,
        Self::FrameRate,
        Self::QualityBy,
        Self::Rate,
        Self::KeepLast,
        Self::OtherApps,
    ];

    const fn row(self) -> RowId {
        match self {
            Self::Capture => RowId::Record,
            Self::Resolution => RowId::Resolution,
            Self::FrameRate => RowId::FrameRate,
            Self::QualityBy => RowId::QualityBy,
            Self::Rate => RowId::Bitrate,
            Self::KeepLast => RowId::KeepLast,
            Self::OtherApps => RowId::OtherApps,
        }
    }

    /// The fields whose own value of a game makes the row the game's own.
    const fn fields(self) -> &'static [GameField] {
        match self {
            Self::Capture => &[GameField::Capture],
            Self::Resolution => &[GameField::Resolution],
            Self::FrameRate => &[GameField::FrameRate],
            Self::QualityBy | Self::Rate => &[GameField::RateControl],
            Self::KeepLast => &[GameField::ReplayBuffer],
            Self::OtherApps => &[GameField::SystemAudio],
        }
    }
}

/// Whose values the quick settings show and write (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope<'a> {
    /// The game the popover picked; `None` for the defaults.
    pub game: Option<&'a GameId>,
    /// "Only `<game>`": the rows show the game's values and every change becomes its own;
    /// false for "All games", the defaults.
    pub only: bool,
}

impl<'a> Scope<'a> {
    /// The game whose own values the rows show and a change writes, or `None` for the defaults.
    fn own_game(self) -> Option<&'a GameId> {
        self.game.filter(|_| self.only)
    }
}

/// The settings the rows of `scope` show.
fn shown(settings: &SettingsPage, scope: Scope<'_>) -> Settings {
    scope.own_game().map_or_else(|| settings.draft.clone(), |game| settings.draft.for_game(game))
}

/// The row's label: the Settings page's words for it.
pub fn label(settings: &SettingsPage, knob: Knob, scope: Scope<'_>) -> &'static str {
    match knob {
        Knob::Capture => t!("row.record"),
        Knob::Resolution => t!("row.resolution"),
        Knob::FrameRate => t!("row.frame_rate"),
        Knob::QualityBy => t!("row.quality"),
        Knob::Rate => {
            let shown = shown(settings, scope);
            crate::texts::rate_words(&shown, settings.gpus(), settings.screen()).0
        }
        Knob::KeepLast => t!("row.keep_last"),
        Knob::OtherApps => t!("quick.other_apps"),
    }
}

/// The label of the row under the rate that says what an hour of play takes.
pub const PER_HOUR: Text = text!("quick.per_hour");

/// What an hour of play takes with the values of `scope`: "About 27 GB" (`logic::lists::quality`).
pub fn per_hour(settings: &SettingsPage, scope: Scope<'_>) -> String {
    let shown = shown(settings, scope);
    Hour::of(&shown, crate::texts::backend(&shown, settings.gpus()), settings.screen()).short()
}

/// Whether the game of `scope` has a value of its own for `knob` (the row's mark).
pub fn is_own(settings: &SettingsPage, knob: Knob, scope: Scope<'_>) -> bool {
    scope.game.is_some_and(|game| {
        knob.fields().iter().any(|field| settings.draft.per_game.is_overridden(game, *field))
    })
}

/// Whether the microphone of `scope`'s game is its own.
pub fn is_microphone_own(settings: &SettingsPage, scope: Scope<'_>) -> bool {
    scope.game.is_some_and(|game| {
        [GameField::Microphone, GameField::MicrophoneDevice]
            .iter()
            .any(|field| settings.draft.per_game.is_overridden(game, *field))
    })
}

/// Draws `knob`'s control into `ui`, named by the label `label` names, and commits a change as the
/// module says; true when the user changed it.
pub fn knob(
    ui: &mut Ui,
    settings: &mut SettingsPage,
    knob: Knob,
    (scope, label_id): (Scope<'_>, Id),
    now: f64,
) -> bool {
    let row = knob.row();
    let name = label(settings, knob, scope);
    let draw = |page: &mut SettingsPage, ui: &mut Ui| {
        let when = crate::ui::bind::control(ui, page, row, (name, label_id), false);
        match (when, row.field()) {
            (Some(when), Some(field)) => {
                page.commit(field, when, now);
                true
            }
            _ => false,
        }
    };
    match scope.own_game() {
        Some(game) => {
            settings.show_game(game);
            settings.in_game(|page| draw(page, ui))
        }
        None => draw(settings, ui),
    }
}

/// The quick settings' microphone list (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Microphones {
    /// "Off", the default device, then the others; a chosen device that is not connected last.
    pub labels: Vec<String>,
    pub selected: usize,
}

/// What a microphone pick did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicrophoneSet {
    /// Nothing changed (the shown entry, or a device that is gone).
    Same,
    /// Saved, or held for Apply (`logic::live`).
    Changed,
}

/// Opens `game`'s page at `tab` under Games, the gallery's ring on its tile; the page the shell
/// opens for it. A game the gallery does not list shows the gallery instead.
pub fn open_game(settings: &mut SettingsPage, game: &GameId, tab: Tab) -> Page {
    settings.view.target = None;
    settings.view.open_game(game, tab);
    Page::Games
}

/// Whether Games shows a game's own page in the gallery's place; [`SettingsPage::back`] leaves it.
pub const fn is_game_open(settings: &SettingsPage) -> bool {
    settings.view.game.is_some()
}

/// Opens Games with its Add a game dialog over it and asks the recorder for the games it has
/// seen and the programs that run, as the gallery's last tile does; the page the shell opens for
/// it.
pub fn open_add_game(settings: &mut SettingsPage, ctx: &Context) -> Page {
    settings.view.target = None;
    settings.view.game = None;
    crate::ui::games::add::open(settings, ctx);
    Page::Games
}

/// The picture of `game` the gallery's tile shows (the user's own, Steam's header or the game's
/// built-in art), once it is read; the first ask starts its read (`crate::ui::art`). A program's
/// icon is no such picture: the popover cover-crops what it gets, so it shows the name instead.
pub fn game_art(
    settings: &mut SettingsPage,
    ctx: &Context,
    game: &GameId,
) -> Option<TextureHandle> {
    let shown = settings.art.get(ctx, game, Kind::Header);
    shown.filter(|shown| !shown.is_icon()).map(|shown| shown.texture)
}

/// The microphone list of `scope` (module doc).
pub fn microphones_for(settings: &SettingsPage, scope: Scope<'_>) -> Microphones {
    let values = shown(settings, scope);
    let choices = crate::texts::microphones(&values, settings.devices());
    let mut labels = vec![MICROPHONE_OFF.get().to_owned()];
    labels.extend(choices.entries.into_iter().map(|(words, _)| words));
    let selected = match (values.audio.microphone, choices.selected) {
        (false, _) => 0,
        (true, Some(at)) => at + 1,
        (true, None) => {
            labels.push(choices.current);
            labels.len() - 1
        }
    };
    Microphones { labels, selected }
}

/// The user picked entry `pick` of [`microphones_for`]`(scope)`.
pub fn set_microphone(
    settings: &mut SettingsPage,
    scope: Scope<'_>,
    pick: usize,
    now: f64,
) -> MicrophoneSet {
    let list = microphones_for(settings, scope);
    if pick == list.selected || pick >= list.labels.len() {
        return MicrophoneSet::Same;
    }
    let device = match pick {
        0 | 1 => None,
        at => {
            let mut others =
                settings.devices().unwrap_or_default().iter().filter(|d| !d.is_default);
            match others.nth(at - 2) {
                Some(device) => Some(device.id.clone()),
                // The chosen device that is not connected: nothing to pick.
                None => return MicrophoneSet::Same,
            }
        }
    };
    let is_on = pick != 0;
    let field = if is_on { Field::MicrophoneDevice } else { Field::Microphone };
    let fields = [GameField::Microphone, GameField::MicrophoneDevice];
    let game = scope.own_game().cloned();
    if let Some(game) = &game {
        let mut own = settings.draft.for_game(game);
        own.audio.microphone = is_on;
        if is_on {
            own.audio.microphone_device = device;
        }
        for field in fields {
            settings.draft.per_game.set(game, field, &own);
        }
    } else {
        settings.draft.audio.microphone = is_on;
        if is_on {
            settings.draft.audio.microphone_device = device;
        }
    }
    settings.commit(field, When::Now, now);
    settings.last_game = game;
    MicrophoneSet::Changed
}

/// Chooses the app's language as General's row does, on whatever page the app stands.
#[cfg(any(test, feature = "test-support"))]
pub fn set_language(settings: &mut SettingsPage, choice: LanguageChoice, now: f64) {
    if settings.draft.general.language != choice {
        settings.draft.general.language = choice;
        settings.commit(Field::Language, When::Now, now);
    }
}

/// Whether a change waits for Apply or Undo (`logic::live`), on any page or in the popover.
pub fn is_held(settings: &SettingsPage) -> bool {
    settings.live.is_held()
}

/// What Apply does while a change waits for it, in the short words of the quick settings' bar
/// ("Restarts the replay buffer of Counter-Strike 2"); `None` while nothing waits.
pub fn held(settings: &SettingsPage) -> Option<String> {
    settings.live.is_held().then(|| crate::ui::hold::short_words(settings))
}

/// Apply in the quick settings' bar: what waited is saved, as the pages' bar saves it.
pub fn apply_held(settings: &mut SettingsPage, now: f64) {
    settings.apply_held(now);
}

/// Undo in the quick settings' bar: the held changes are taken back, as the pages' bar does.
pub fn undo_held(settings: &mut SettingsPage) {
    settings.undo_held();
}
