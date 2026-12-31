//! The setup of a first start: everything a new user may want to choose, on pages the shell frames
//! (its title, its foot with the way on). The rows are the settings pages' own (`super::group`), so
//! they save, warn and read as they do there. Beside each stands an info mark that says in plain
//! words what it does ([`explain`]), and some say what is recommended for this PC
//! (`crate::page::encoder::recommended`) in the hint's place.
//!
//! - **The welcome** holds the language ([`language`]) and the key that saves a clip ([`save_key`]).
//! - **Recording**: the PC and the presets ([`pc`]); under them the video on the left and the replay
//!   buffer on the right.
//! - **Extras**: every hotkey and the sound on the left; the app, the clips' folder and their space
//!   on the right.
//! - **Games** (`crate::ui::games::setup`): the games with auto clips, those that need one step of the
//!   user first.

pub(crate) mod explain;
mod pc;

use bsp_i18n::{LANGUAGES, Language, t, text};
use bsp_model::settings::{BufferStorage, HotkeyAction, LanguageChoice};
use egui::{Rect, Ui, UiBuilder, pos2, vec2};
use ui_theme::theme::{
    self,
    tokens::{self, TypeRole},
};
use ui_widgets::layout::panel;

use crate::logic::fields::Field;
use crate::logic::lists::{self, Choices};
use crate::page::encoder::recommended;
use crate::page::{Action, Page, SettingsPage};
use crate::save::When;
use crate::ui::table::{GroupDef, RowDef, RowId, Words};
use crate::ui::{COLUMN_GAP, controls, games};

/// A page of the setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SetupPage {
    Recording,
    Extras,
    Games,
}

const fn of(id: RowId, label: bsp_i18n::Text, hint: Option<fn(&SettingsPage) -> String>) -> RowDef {
    let hint = match hint {
        Some(hint) => Some(Words::Of(hint)),
        None => None,
    };
    RowDef { id, label: Words::Fixed(label), hint, also: None }
}

const fn group(title: bsp_i18n::Text, rows: &'static [RowDef]) -> GroupDef {
    GroupDef {
        page: Page::Recording,
        line: 0,
        right: false,
        title,
        head: None,
        rows,
        section: None,
        per_game: false,
    }
}

const VIDEO: GroupDef = group(text!("group.video"), VIDEO_ROWS);
const VIDEO_ROWS: &[RowDef] = &[
    of(RowId::Codec, text!("row.codec"), Some(recommended::codec_hint)),
    of(
        RowId::Resolution,
        text!("row.resolution"),
        Some(|page| {
            let wanted = recommended::of(page).resolution;
            let is_it = page.settings().recording.resolution == wanted;
            recommended::hint(is_it, &lists::resolution_words(wanted))
        }),
    ),
    of(
        RowId::FrameRate,
        text!("row.frame_rate"),
        Some(|page| {
            let wanted = recommended::of(page).preset.frame_rate;
            let is_it = page.settings().recording.frame_rate == wanted;
            recommended::hint(is_it, &wanted.to_string())
        }),
    ),
    of(
        RowId::QualityBy,
        text!("row.quality"),
        Some(|page| {
            let wanted = recommended::of(page);
            let is_it = page.settings().recording.rate_control == wanted.rate_control();
            recommended::hint(is_it, &wanted.bitrate().to_string())
        }),
    ),
    RowDef {
        id: RowId::Bitrate,
        label: Words::Of(|page| page.rate_words().0.to_owned()),
        hint: Some(Words::Of(|page| page.rate_words().1.to_owned())),
        also: None,
    },
];
const REPLAY: GroupDef = group(text!("group.replay_buffer"), REPLAY_ROWS);
const REPLAY_ROWS: &[RowDef] = &[
    of(RowId::ClipLength, text!("row.clip_length"), None),
    of(RowId::KeepLast, text!("row.keep_last"), None),
    of(
        RowId::KeepItIn,
        text!("row.keep_it_in"),
        Some(|page| {
            let recording = &page.settings().recording;
            let wanted = recommended::storage(page, recording);
            let words = if wanted == BufferStorage::Memory { "RAM" } else { "SSD" };
            recommended::hint(recording.buffer_storage == wanted, words)
        }),
    ),
];
const KEYS: GroupDef = group(text!("setup.keys"), KEYS_ROWS);
const KEYS_ROWS: &[RowDef] = &[
    of(
        RowId::Key(HotkeyAction::SaveClip),
        text!("action.save_clip"),
        Some(|page| page.texts.save_hint.clone()),
    ),
    of(
        RowId::Key(HotkeyAction::SaveShortClip),
        text!("action.save_short_clip"),
        Some(|page| page.texts.short_hint.clone()),
    ),
    of(RowId::Key(HotkeyAction::Bookmark), text!("action.bookmark"), None),
    of(RowId::Key(HotkeyAction::ToggleRecording), text!("action.toggle_recording"), None),
    of(RowId::Key(HotkeyAction::ToggleReplayBuffer), text!("action.toggle_replay_buffer"), None),
];
const SOUND: GroupDef = group(text!("setup.sound"), SOUND_ROWS);
const SOUND_ROWS: &[RowDef] = &[
    of(RowId::OtherApps, text!("row.other_apps"), Some(|_| t!("setup.other_apps").to_owned())),
    of(RowId::Microphone, text!("row.microphone"), None),
    of(RowId::MicrophoneDevice, text!("setup.device"), None),
];
const APP: GroupDef = group(text!("group.app"), APP_ROWS);
const APP_ROWS: &[RowDef] = &[
    of(RowId::ClipSound, text!("row.clip_sound"), None),
    of(RowId::StartWithWindows, text!("row.start_with_windows"), None),
    of(RowId::Theme, text!("row.theme"), None),
];
const FOLDER: GroupDef = GroupDef {
    head: Some(Words::Of(|page| page.free.words(page.paths.clips_dir()))),
    ..group(text!("group.clips_folder"), FOLDER_ROWS)
};
const FOLDER_ROWS: &[RowDef] = &[RowDef {
    id: RowId::Folder,
    label: Words::Of(|page| page.texts.folder.clone()),
    hint: None,
    also: None,
}];
const SPACE: GroupDef = GroupDef {
    head: Some(Words::Fixed(text!("group.space_head"))),
    ..group(text!("group.space"), SPACE_ROWS)
};
const SPACE_ROWS: &[RowDef] = &[
    of(RowId::AutoBudget, text!("row.auto_budget"), Some(|page| super::used(page, true))),
    of(RowId::LongBudget, text!("row.long_budget"), Some(|page| super::used(page, false))),
    of(RowId::CleanUp, text!("setup.clean_up"), Some(|_| t!("row.clean_up_hint").to_owned())),
];

/// Below this width the columns stand under each other. Ours: a row with its dropdown stands whole.
const TWO_COLUMNS: f32 = 760.0;

/// The row that starts the setup again.
pub(super) fn row(ui: &mut Ui, page: &mut SettingsPage) -> Option<When> {
    if controls::button(ui, t!("button.start"), t!("row.set_up_start")) {
        page.request(Action::SetUp);
    }
    None
}

/// The languages in a list as wide as the room, for the welcome, each by its own name: whoever cannot
/// read the page finds theirs. It shows the one in use, also where Windows chose it.
pub(crate) fn language(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    let all: Vec<&Language> = LANGUAGES.iter().collect();
    let choices = Choices::of(&all, &bsp_i18n::language(), |language| language.name.to_owned());
    let label = panel::group_title(ui, t!("row.language")).id;
    let width = ui.available_width();
    let picked = controls::dropdown(ui, &choices, (t!("row.language"), label), width);
    if let Some(language) = picked.and_then(|at| LANGUAGES.get(at)) {
        page.draft.general.language = LanguageChoice::Of(language);
        page.commit(Field::Language, When::Now, now);
    }
}

/// The key that saves a clip, for the welcome: a click takes another one. What speaks against that key
/// stands under it.
pub(crate) fn save_key(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    let action = HotkeyAction::SaveClip;
    let field = Field::Hotkey(action);
    let changed = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_M;
        let (_, changed) = super::hotkey::cap(ui, page, action, t!("action.save_clip"));
        let ink = theme::palette(ui.ctx()).text_secondary;
        let words = egui::RichText::new(t!("setup.change_key")).font(TypeRole::Small.font());
        ui.add(egui::Label::new(words.color(ink)));
        changed
    });
    if let Some(when) = changed.inner {
        page.commit(field, when, now);
    }
    if page.message(field).is_some() {
        // A message keeps a card's padding: its icon stands under the key, its button ends the column.
        let at = ui.cursor().min;
        let place = Rect::from_min_size(at, vec2(ui.available_width(), f32::INFINITY));
        let place = place.expand2(vec2(panel::ROW_PAD_X, 0.0));
        let mut child = ui.new_child(UiBuilder::new().id_salt("save key").max_rect(place));
        crate::ui::export::message(&mut child, page, field, now);
        let height = child.min_rect().height();
        ui.advance_cursor_after_rect(Rect::from_min_size(at, vec2(ui.available_width(), height)));
    }
}

/// Draws `which` at `ui`'s cursor, as wide as it allows.
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, which: SetupPage, now: f64) {
    match which {
        SetupPage::Games => games::setup::show(ui, page, now),
        SetupPage::Recording => {
            pc::parts(ui, page);
            ui.add_space(tokens::SPACE_XL);
            pc::presets(ui, page, now);
            ui.add_space(tokens::SPACE_XL);
            columns(ui, page, [&[&VIDEO], &[&REPLAY]], now);
        }
        SetupPage::Extras => columns(ui, page, [&[&KEYS, &SOUND], &[&APP, &FOLDER, &SPACE]], now),
    }
}

/// `groups` side by side, or under each other where the page is narrow, with their info marks.
fn columns(ui: &mut Ui, page: &mut SettingsPage, groups: [&[&GroupDef]; 2], now: f64) {
    let top = ui.cursor().min;
    let width = ui.available_width();
    let is_wide = width >= TWO_COLUMNS;
    let column = if is_wide { (width - COLUMN_GAP) / 2.0 } else { width };
    let (mut at, mut bottom) = (top, top.y);
    page.view.explains = true;
    for (salt, groups) in groups.into_iter().enumerate() {
        let place = Rect::from_min_size(at, vec2(column, f32::INFINITY));
        let mut child = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(place));
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for (index, group) in groups.iter().enumerate() {
            if index > 0 {
                child.add_space(tokens::SPACE_XL);
            }
            super::group(&mut child, page, group, now);
        }
        let end = child.min_rect().bottom();
        bottom = bottom.max(end);
        at = if is_wide {
            pos2(at.x + column + COLUMN_GAP, top.y)
        } else {
            pos2(top.x, end + tokens::SPACE_XL)
        };
    }
    page.view.explains = false;
    ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(top.x + width, bottom)));
}
