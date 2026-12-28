//! Each row of the table (`table::RowId`) bound to its setting: the control drawn for it, what a
//! change commits and when, and the message of its field under it.
//!
//! - **Lists** (dropdowns): a pick commits at once. Keep the last takes a clip length equal to
//!   it along (`lists::keep_the_last`); the clip lengths offer what the replay buffer and the
//!   clip length allow (`lists::up_to`).
//! - **Sliders** (Bitrate, Quality level): every step shows, the file is written when the drag
//!   ends or [`crate::SAVE_DELAY`] after the last arrow key.
//! - **Keys**: a key the page refuses (another action holds it, a typing key alone) shows its
//!   message with the way to take it or choose another (`logic::hotkeys`); Esc removes a key.
//! - **The clips folder**: Change opens the shell's picker in the folder in use; a folder goes
//!   through `limits::parse_folder` (a full path outside `OneDrive`), Cancel keeps the folder, and
//!   a picker that did not open turns the row into a field for the full path (checked when the user
//!   leaves it; Escape keeps the folder).
//! - **The rows of a game page** are drawn there (`super::game`); in the search they show with
//!   Open, which leads to the Games page.
//! - **A game's own Recording and Audio rows** are these same rows, drawn while the page is bound
//!   to the game (`SettingsPage::in_game`): the controls read and edit the game's effective
//!   settings, and a commit makes what they changed the game's own. Such a row shows the
//!   default's value and says nothing while it follows it; with a value of its own it wears the
//!   accent dot, says "Set for this game" and has Reset, which makes it follow again. The groups
//!   have no head and the rows no hint there, so the page stays quieter than the defaults' pages.
//! - **The graphics card** names in its hint the native encoder SDK that records on it, or in one
//!   line why it records nothing. There is no encoder choice. Another GPU restarts the pipeline, so
//!   it waits for Apply while a game runs (`logic::live`).
//! - **Sharper regions**: the row's count and Edit, and the board Edit opens ([`regions`]); on a
//!   GPU whose encoder takes no regions, "Off" and the reason, no board.
//! - **Input**: what the recorder stores of the mouse and the keys, the board of the keys to
//!   record, and the input overlay's default ([`input`]).
//! - **Copies off this PC**: the place that gets copies of the clips, with its state under it
//!   ([`places`]).
//! - **Move clips**: the clips of one of these places go to another ([`moving`]).
//! - **What a change does to the running games** takes the hint's place while a game runs and its
//!   effective value changed (`logic::live`): on a game's page only for a running game, on the
//!   pages of all games whenever a running game follows the changed default. A hint that reads
//!   the value stays and the note follows it. The rate row (Bitrate, Quality level) keeps its
//!   size per hour alone: it shares its setting with the Quality row above, which says the note.

pub(crate) mod backdrop;
pub(crate) mod input;
pub(crate) mod moving;
pub(crate) mod overlay;
pub(crate) mod places;
pub(crate) mod regions;
pub(crate) mod setup;
mod video;

use bsp_i18n::{LANGUAGES, Text, kept, t, text};
use bsp_model::settings::{
    BufferStorage, GpuChoice, HotkeyAction, HoverPreview, LanguageChoice, LibraryGroups,
    LibrarySort, RateControl, Theme, TileSize,
};
use bsp_model::units::Bitrate;
use egui::{Id, Key, TextEdit, Ui};
use ui_base::platform::PickedFolder;
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::keys::{self, Capture};
use ui_widgets::controls::toggles;
use ui_widgets::focus;

use super::FolderEdit;
use super::card::{self, Card, Words};
use super::controls;
use super::game::note;
use super::table::{self, FIXED_KEYS, GroupDef, RowDef, RowId};
use crate::activity::Level;
use crate::logic::fields::{self, Field, FieldMessage};
use crate::logic::lists::{self, CAPTURE_NAMES, CAPTURES, Choices, quality};
use crate::logic::{hotkeys, limits};
use crate::page::encoder::recommended;
use crate::page::{Action, SettingsPage};
use crate::save::When;

const FRAME_RATES: [&str; 5] = ["30", "60", "120", "144", "240"];
const STORAGES: [BufferStorage; 2] = [BufferStorage::Memory, BufferStorage::Ssd];
const STORAGE_NAMES: [&str; 2] = ["RAM", "SSD"];
const AUDIO_RATES: [&str; 4] = ["96", "128", "160", "192 kbps"];
const THEMES: [Theme; 3] = [Theme::Dark, Theme::Light, Theme::System];
const THEME_NAMES: [Text; 3] = [text!("theme.dark"), text!("theme.light"), text!("theme.system")];
/// A picked folder whose name settings.json cannot hold (not valid Unicode).
pub(crate) const UNREADABLE: Text = text!("folder.unreadable");
/// The folder field's width (our own number: a path of about 40 characters before it scrolls).
const FOLDER_WIDTH: f32 = 320.0;
/// A group of a settings page: its title, its card and its rows (`super::card`). On a game's
/// page the card has no head (module doc).
pub(crate) fn group(ui: &mut Ui, page: &mut SettingsPage, group: &GroupDef, now: f64) {
    let is_own_page = page.scope().is_some();
    let head = group.head.filter(|_| !is_own_page).map(|head| head.text(page).into_owned());
    let (title, ()) = card::group(ui, group.title.get(), head.as_deref(), |ui, card| {
        for def in group.rows {
            if table::shows(page, def) {
                row(ui, page, card, def, now);
            }
        }
    });
    if !is_own_page {
        super::anchor(ui, page, group.section, title);
    }
}

/// One row (module doc): its words, its control and its message.
pub(crate) fn row(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card, def: &RowDef, now: f64) {
    if def.id == RowId::Folder && page.view.folder.is_some() {
        folder_field(ui, page, card, now);
        return;
    }
    if def.id == RowId::Places {
        places::row(ui, page, card, def);
        message(ui, page, card, Field::Addons, now);
        return;
    }
    if def.id == RowId::Move {
        return moving::row(ui, page, card);
    }
    let label = def.label.text(page).into_owned();
    let second = note::second_line(page, def);
    let info = table::explain::words(page, def.id);
    let words = Words {
        info: info.as_deref(),
        ink: second.ink,
        is_own: second.is_own,
        ..Words::new(&label, second.words.as_deref())
    };
    let field = def.id.field();
    let wants_focus = field.is_some() && page.view.focus == field;
    let (when, reset) = card.row(ui, words, tokens::SETTINGS_ROW, |ui, label_id| {
        let when = control(ui, page, def.id, (&label, label_id), wants_focus);
        // Left of the control, which keeps its place.
        let reset = second.is_own
            && Button::subtle(t!("button.reset"))
                .named(&t!("button.reset_name", name = &label))
                .show(ui)
                .clicked();
        (when, reset)
    });
    if wants_focus {
        page.view.focus = None;
    }
    let own = page.scope().cloned().zip(def.id.game_field());
    if let (true, Some((game, own)), Some(field)) = (reset, own, field) {
        page.reset_own(&game, own, field, now);
    } else if let Some(when) = when
        && let Some(field) = field
    {
        page.commit(field, when, now);
    }
    if let Some(field) = field {
        message(ui, page, card, field, now);
    }
}

/// The message under the row of `field`, and its fix when pressed.
pub(crate) fn message(
    ui: &mut Ui,
    page: &mut SettingsPage,
    card: &mut Card,
    field: Field,
    now: f64,
) {
    let Some(message) = page.message(field).cloned() else {
        return;
    };
    if card.message(ui, &message) {
        page.fix(field, now);
    }
}

/// The control of `id`; when to save the change it made, if it made one. The quick settings draw
/// their rows through it too (`crate::page::quick`), so both edit a value alike.
pub(crate) fn control(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
    wants_focus: bool,
) -> Option<When> {
    let labels = (name, label);
    match id {
        RowId::Codec
        | RowId::FrameRate
        | RowId::Resolution
        | RowId::QualityBy
        | RowId::Bitrate
        | RowId::FullChroma => video::video(ui, page, id, labels),
        RowId::SetUp => setup::row(ui, page),
        RowId::KeepLast
        | RowId::StartWithGame
        | RowId::ClipLength
        | RowId::ShortClipLength
        | RowId::KeepItIn
        | RowId::Record
        | RowId::Cursor
        | RowId::Gpu => buffer_and_capture(ui, page, id, labels),
        RowId::SharpRegions => regions::row(ui, page, label),
        RowId::Input
        | RowId::InputKeys
        | RowId::InputDepth
        | RowId::OverlayOwn
        | RowId::OverlayOn
        | RowId::OverlayMouse
        | RowId::OverlayKeys => input::row(ui, page, id, labels),
        RowId::OverlayEdit => overlay::row(ui, page),
        RowId::GameSound
        | RowId::OtherApps
        | RowId::Microphone
        | RowId::MicrophoneDevice
        | RowId::MicTest
        | RowId::AudioBitrate => audio(ui, page, id, labels),
        RowId::Key(action) => key(ui, page, action, (name, label), wants_focus),
        RowId::FixedKey(index) => {
            let cap = FIXED_KEYS.get(index).map_or("", |(_, cap)| cap.text());
            keys::fixed_cap(ui, cap).labelled_by(label);
            None
        }
        RowId::Folder
        | RowId::OpenFolder
        | RowId::AutoBudget
        | RowId::LongBudget
        | RowId::KeptClips
        | RowId::CleanUp => storage(ui, page, id, labels),
        RowId::StartWithWindows
        | RowId::Language
        | RowId::Theme
        | RowId::ClipSound
        | RowId::BestClipBig
        | RowId::HoverPreview
        | RowId::Sort
        | RowId::GroupBy
        | RowId::MatchLine
        | RowId::TileSize => general(ui, page, id, labels),
        RowId::OwnLicence
        | RowId::ThirdParty
        | RowId::Translation(_)
        | RowId::LogFiles
        | RowId::SettingsFile
        | RowId::Activity => {
            super::about::row(ui, page, id);
            None
        }
        // The places' and the move's rows draw themselves (`places`, `moving`); a game page and Export draw their own rows
        // (`super::game`, `super::export`), and the search shows them with Open (`super::search`).
        RowId::Places
        | RowId::Move
        | RowId::Targets
        | RowId::Modes
        | RowId::JoinWithin
        | RowId::WaitAfter
        | RowId::PauseBetween
        | RowId::PerDay
        | RowId::CopyRules
        | RowId::ResetRules
        | RowId::Port
        | RowId::OwnValues
        | RowId::AddGame
        | RowId::ExportPresets
        | RowId::ExportFolder
        | RowId::ExportReveal => None,
    }
}

/// Recording's Replay buffer and Capture rows: the control of `id`, as [`control`] says.
fn buffer_and_capture(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
) -> Option<When> {
    let best_place = recommended::storage(page, page.recording());
    let recording = page.recording_mut();
    let now = Some(When::Now);
    match id {
        RowId::KeepLast => {
            let choices = lists::span_choices(&lists::KEEP_SECS, recording.replay_buffer);
            let picked =
                controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
            lists::keep_the_last(recording, *lists::KEEP_SECS.get(picked)?);
            now
        }
        RowId::StartWithGame => switch(ui, &mut recording.buffer_with_game, (name, label)),
        RowId::ClipLength => {
            let values = lists::up_to(&lists::CLIP_SECS, limits::secs(recording.replay_buffer));
            let secs = pick_span(ui, &values, recording.clip_length, (name, label))?;
            recording.clip_length = limits::span(secs);
            now
        }
        RowId::ShortClipLength => {
            let values = lists::up_to(&lists::SHORT_SECS, limits::secs(recording.clip_length));
            let secs = pick_span(ui, &values, recording.short_clip_length, (name, label))?;
            recording.short_clip_length = limits::span(secs);
            now
        }
        RowId::KeepItIn => {
            let at = STORAGES.iter().position(|storage| *storage == recording.buffer_storage);
            let best = STORAGES.iter().position(|storage| *storage == best_place);
            let marked = best.map(|at| (at, t!("mark.recommended")));
            let selected = at.unwrap_or(usize::MAX);
            let picked = controls::segments_marked(ui, &STORAGE_NAMES, selected, marked)?;
            recording.buffer_storage = *STORAGES.get(picked)?;
            now
        }
        RowId::Record => {
            let at = CAPTURES.iter().position(|capture| *capture == recording.capture);
            let usual = bsp_model::settings::RecordingSettings::default().capture;
            let usual = CAPTURES.iter().position(|capture| *capture == usual);
            let marked = usual.map(|at| (at, t!("mark.suggested")));
            let (names, selected) = (CAPTURE_NAMES.map(Text::get), at.unwrap_or(usize::MAX));
            let picked = controls::segments_marked(ui, &names, selected, marked)?;
            recording.capture = *CAPTURES.get(picked)?;
            now
        }
        RowId::Cursor => switch(ui, &mut recording.cursor, (name, label)),
        RowId::Gpu => {
            let picked = controls::dropdown(
                ui,
                &page.texts.gpus,
                (name, label),
                tokens::PANEL_DROPDOWN_WIDTH,
            )?;
            let gpu = match picked {
                0 => None,
                at => {
                    let gpu = page.gpus()?.get(at - 1)?;
                    Some(GpuChoice { name: Some(gpu.name.clone()), luid: gpu.luid })
                }
            };
            page.draft.general.gpu = gpu;
            now
        }
        _ => None,
    }
}

/// Audio's rows: the control of `id`, as [`control`] says.
fn audio(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
) -> Option<When> {
    let now = Some(When::Now);
    match id {
        RowId::GameSound => {
            toggles::switch_disabled(ui, true, name).labelled_by(label);
            None
        }
        RowId::OtherApps => switch(ui, &mut page.audio_mut().system, (name, label)),
        RowId::Microphone => switch(ui, &mut page.audio_mut().microphone, (name, label)),
        RowId::MicrophoneDevice => {
            let picked = controls::dropdown(
                ui,
                page.microphones(),
                (name, label),
                tokens::PANEL_DROPDOWN_WIDTH,
            )?;
            let device = match picked {
                0 => None,
                at => {
                    let mut others = page.devices()?.iter().filter(|device| !device.is_default);
                    Some(others.nth(at - 1)?.id.clone())
                }
            };
            page.audio_mut().microphone_device = device;
            now
        }
        RowId::MicTest => {
            let level = page.mic_level();
            let fraction = level.map_or(0.0, |level| f32::from(level.percent()) / 100.0);
            let caption = match level {
                _ if !page.audio().microphone => t!("mic.off"),
                None => t!("mic.no_level"),
                Some(level) => level.verdict().label(),
            };
            // Its own name, not the row's: the meter is the level, the row is the test.
            controls::bar(ui, fraction, caption, t!("mic.level"));
            None
        }
        RowId::AudioBitrate => {
            let kbps = limits::kbps(page.audio().bitrate);
            let at = limits::AUDIO_KBPS.iter().position(|rate| *rate == kbps);
            let usual = limits::kbps(bsp_model::settings::AudioSettings::default().bitrate);
            let usual = limits::AUDIO_KBPS.iter().position(|rate| *rate == usual);
            let marked = usual.map(|at| (at, t!("mark.suggested")));
            let selected = at.unwrap_or(usize::MAX);
            let picked = controls::segments_marked(ui, &AUDIO_RATES, selected, marked)?;
            page.audio_mut().bitrate = Bitrate::from_kbps(*limits::AUDIO_KBPS.get(picked)?);
            now
        }
        _ => None,
    }
}

/// Storage's rows: the control of `id`, as [`control`] says.
fn storage(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
) -> Option<When> {
    let now = Some(When::Now);
    match id {
        RowId::Folder => {
            if controls::button(ui, t!("button.change"), t!("folder.change"))
                && page.view.picking.is_none()
            {
                let start = page.paths.clips_dir().to_path_buf();
                page.view.picking = Some((page.pick_folder)(&start, ui.ctx()));
            }
            None
        }
        RowId::OpenFolder => {
            if controls::button(ui, t!("button.open"), t!("folder.open")) {
                page.request(Action::OpenFolder(page.paths.clips_dir().to_path_buf()));
            }
            None
        }
        RowId::AutoBudget => budget(ui, page, (name, label), true),
        RowId::LongBudget => budget(ui, page, (name, label), false),
        RowId::KeptClips => {
            let color = theme_color(ui, |palette| palette.success);
            controls::status(ui, t!("folder.never_removed"), color).labelled_by(label);
            None
        }
        RowId::CleanUp => {
            let storage = &mut page.draft.storage;
            let choices = Choices::of(&lists::AGE_DAYS, &storage.max_age_days, |days| {
                lists::age_words(*days)
            });
            let picked =
                controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
            storage.max_age_days = *lists::AGE_DAYS.get(picked)?;
            now
        }
        _ => None,
    }
}

/// General's rows: the control of `id`, as [`control`] says.
fn general(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
) -> Option<When> {
    let now = Some(When::Now);
    match id {
        RowId::StartWithWindows => {
            switch(ui, &mut page.draft.general.start_with_windows, (name, label))
        }
        RowId::Language => {
            let general = &mut page.draft.general;
            let named = |choice: &LanguageChoice| match choice {
                LanguageChoice::System => t!("language.system").to_owned(),
                LanguageChoice::Of(language) => language.name.to_owned(),
            };
            let all: Vec<LanguageChoice> = std::iter::once(LanguageChoice::System)
                .chain(LANGUAGES.iter().map(LanguageChoice::Of))
                .collect();
            let choices = Choices::of(&all, &general.language, named);
            let picked =
                controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
            general.language = *all.get(picked)?;
            now
        }
        RowId::Theme => {
            let general = &mut page.draft.general;
            let at = THEMES.iter().position(|theme| *theme == general.theme);
            let picked =
                controls::segments(ui, &THEME_NAMES.map(Text::get), at.unwrap_or(usize::MAX))?;
            general.theme = *THEMES.get(picked)?;
            ui_theme::theme::activate(ui.ctx(), general.theme);
            now
        }
        RowId::ClipSound => switch(ui, &mut page.draft.general.clip_sound, (name, label)),
        RowId::BestClipBig => switch(ui, &mut page.draft.library.best_clip_big, (name, label)),
        RowId::MatchLine => switch(ui, &mut page.draft.library.match_line, (name, label)),
        RowId::HoverPreview => {
            let library = &mut page.draft.library;
            let names = HoverPreview::ALL.map(HoverPreview::label);
            let at = HoverPreview::ALL.iter().position(|mode| *mode == library.hover_preview);
            let picked = controls::segments(ui, &names, at.unwrap_or(usize::MAX))?;
            library.hover_preview = *HoverPreview::ALL.get(picked)?;
            now
        }
        RowId::Sort => {
            let library = &mut page.draft.library;
            let choices =
                Choices::of(&LibrarySort::ALL, &library.sort, |sort| sort.label().to_owned());
            let picked =
                controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
            library.sort = *LibrarySort::ALL.get(picked)?;
            now
        }
        RowId::GroupBy => {
            let library = &mut page.draft.library;
            let names = LibraryGroups::ALL.map(LibraryGroups::label);
            let at = LibraryGroups::ALL.iter().position(|by| *by == library.groups);
            let picked = controls::segments(ui, &names, at.unwrap_or(usize::MAX))?;
            library.groups = *LibraryGroups::ALL.get(picked)?;
            now
        }
        RowId::TileSize => {
            let library = &mut page.draft.library;
            let choices =
                Choices::of(&TileSize::ALL, &library.tile_size, |size| size.label().to_owned());
            let picked =
                controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
            library.tile_size = *TileSize::ALL.get(picked)?;
            now
        }
        _ => None,
    }
}

fn switch(ui: &mut Ui, on: &mut bool, labels: (&str, Id)) -> Option<When> {
    controls::switch(ui, on, labels).then_some(When::Now)
}

/// A span picked from `values`, shown as words.
fn pick_span(
    ui: &mut Ui,
    values: &[u32],
    span: bsp_model::time::TimeSpan,
    labels: (&str, Id),
) -> Option<u32> {
    let choices = lists::span_choices(values, span);
    let picked = controls::dropdown(ui, &choices, labels, tokens::PANEL_DROPDOWN_WIDTH)?;
    values.get(picked).copied()
}

/// The bitrate or the quality level as a slider, a preset's bitrate on the page's picture as words
/// (module doc). The quality slider shows the user's number, higher sharper (`RateControl::score`),
/// so both sliders grow the file to the right.
fn rate(ui: &mut Ui, page: &mut SettingsPage, labels: (&str, Id)) -> Option<When> {
    let screen = page.screen();
    let recording = page.recording_mut();
    let (picked, ended) = match recording.rate_control {
        RateControl::Preset(_) => {
            controls::value(ui, &quality::preset_rate(recording, screen), labels.1);
            return None;
        }
        RateControl::Bitrate(rate) => {
            let (mbps, ended) =
                controls::slider(ui, limits::mbps(rate), limits::BITRATE_MBPS, labels, |mbps| {
                    format!("{mbps} Mbps")
                })?;
            (RateControl::Bitrate(Bitrate::from_mbps(mbps)), ended)
        }
        RateControl::Quality(level) => {
            let score = u32::from(RateControl::score(level));
            let (score, ended) =
                controls::slider(ui, score, limits::QUALITY, labels, |score| score.to_string())?;
            let level = RateControl::level_of(u8::try_from(score).unwrap_or(u8::MAX));
            (RateControl::Quality(level), ended)
        }
    };
    recording.rate_control = picked;
    Some(if ended { When::Now } else { When::Soon })
}

/// A budget's use as a bar beside its list of sizes.
fn budget(ui: &mut Ui, page: &mut SettingsPage, labels: (&str, Id), auto: bool) -> Option<When> {
    let used =
        page.usage().map(|usage| if auto { usage.auto.bytes } else { usage.recording.bytes });
    let storage = &mut page.draft.storage;
    let size = if auto { &mut storage.auto_clip_budget } else { &mut storage.recording_budget };
    let choices = lists::size_choices(&lists::BUDGET_GB, *size);
    let picked = controls::dropdown(ui, &choices, labels, tokens::PANEL_DROPDOWN_WIDTH);
    if let Some(used) = used {
        let budget = size.as_bytes().max(1);
        #[expect(clippy::cast_precision_loss, reason = "a bar's fill, to the pixel")]
        let fraction = used.as_bytes() as f32 / budget as f32;
        let caption = t!("budget.used", size = lists::size_words(used));
        let name = if auto { t!("budget.auto") } else { t!("budget.recordings") };
        controls::bar(ui, fraction, &caption, name);
    }
    let gb = *lists::BUDGET_GB.get(picked?)?;
    *size = lists::of_gib(gb);
    Some(When::Now)
}

fn theme_color(ui: &Ui, pick: fn(&ui_theme::theme::Palette) -> egui::Color32) -> egui::Color32 {
    pick(&ui_theme::theme::palette(ui.ctx()))
}

/// A hotkey's key cap (module doc).
fn key(
    ui: &mut Ui,
    page: &mut SettingsPage,
    action: HotkeyAction,
    (name, label): (&str, Id),
    wants_focus: bool,
) -> Option<When> {
    let current = page.draft.hotkeys.binding(action);
    let (response, capture) = keys::key_capture(ui, current, name);
    let response = response.labelled_by(label);
    if wants_focus {
        response.request_focus();
        focus::use_keyboard(ui.ctx());
    }
    let Capture::Changed(heard) = capture else {
        return None;
    };
    match hotkeys::check(&page.draft.hotkeys, action, heard) {
        Ok(()) => {
            page.draft.hotkeys.bindings.insert(action, heard);
            Some(When::Now)
        }
        Err(refusal) => {
            if let Some(hotkey) = heard {
                page.messages
                    .refuse(Field::Hotkey(action), move || fields::refusal(hotkey, refusal));
            }
            None
        }
    }
}

/// Takes the folder picker's answer once it is there (module doc).
pub(crate) fn take_picked(page: &mut SettingsPage, now: f64) {
    let Some(picking) = &page.view.picking else {
        return;
    };
    let answer = match picking.try_recv() {
        Ok(answer) => answer,
        Err(std::sync::mpsc::TryRecvError::Empty) => return,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            PickedFolder::Failed(t!("picker.stopped").to_owned())
        }
    };
    page.view.picking = None;
    match answer {
        PickedFolder::Chosen(folder) => match folder.to_str() {
            Some(text) => commit_folder(page, text, now),
            None => {
                page.messages.refuse(Field::ClipsFolder, || FieldMessage::error(UNREADABLE.get()));
            }
        },
        PickedFolder::Cancelled => {}
        PickedFolder::Failed(why) => {
            page.log(Level::Warning, kept!("folder.no_picker", why));
            page.view.folder = Some(FolderEdit { text: page.texts.folder.clone(), focus: true });
        }
    }
}

/// The clips folder as a full path, checked when the user leaves the field.
fn folder_field(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card, now: f64) {
    let field = Field::ClipsFolder;
    let words = Words::new(t!("folder.new"), Some(t!("folder.new_hint")));
    let Some(mut edit) = page.view.folder.take() else {
        return;
    };
    let left = card.row(ui, words, tokens::SETTINGS_ROW, |ui, label| {
        let response = ui
            .add(TextEdit::singleline(&mut edit.text).desired_width(FOLDER_WIDTH))
            .labelled_by(label);
        if edit.focus {
            response.request_focus();
        }
        response.lost_focus()
    });
    edit.focus = false;
    page.view.folder = Some(edit);
    if left {
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            page.view.folder = None;
            page.messages.accepted(field);
        } else {
            let text = page.view.folder.as_ref().map_or_else(String::new, |edit| edit.text.clone());
            commit_folder(page, &text, now);
        }
    }
    message(ui, page, card, field, now);
}

/// Checks a typed or picked folder and commits it; a refusal shows under the row.
fn commit_folder(page: &mut SettingsPage, text: &str, now: f64) {
    let field = Field::ClipsFolder;
    match limits::parse_folder(text) {
        Ok(folder)
            if folder == page.draft.storage.clips_folder
                || folder.as_deref() == Some(page.paths.clips_dir()) =>
        {
            page.messages.accepted(field);
            page.view.folder = None;
        }
        Ok(folder) => {
            page.draft.storage.clips_folder = folder;
            page.view.folder = None;
            page.commit(field, When::Now, now);
        }
        Err(refusal) => {
            page.messages.refuse(field, move || FieldMessage::error(refusal.message()));
        }
    }
}
