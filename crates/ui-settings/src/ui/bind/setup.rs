//! The setup of a first start: the few settings worth a look before the first game, on two pages
//! the shell frames (its title, its foot with the way on). The rows are the settings pages' own
//! (`super::group`), so they save, warn and read as they do there; three of them say what is
//! recommended for this PC (`crate::page::encoder::recommended`) in the hint's place.
//!
//! - **Recording**: the video on the left; the replay buffer with the key that saves a clip and the
//!   microphone on the right.
//! - **Games** (`crate::ui::games::setup`): the games with auto clips, those that need one step of the
//!   user first.

use bsp_i18n::{t, text};
use bsp_model::settings::HotkeyAction;
use egui::{Rect, Ui, UiBuilder, pos2, vec2};
use ui_theme::theme::tokens;

use crate::page::encoder::recommended;
use crate::page::{Action, Page, SettingsPage};
use crate::save::When;
use crate::ui::table::{GroupDef, RowDef, RowId, Words};
use crate::ui::{COLUMN_GAP, controls, games};

/// A page of the setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SetupPage {
    Recording,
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
    of(
        RowId::Codec,
        text!("row.codec"),
        Some(|page| {
            let wanted = recommended::of(page).codec;
            recommended::hint(page.settings().recording.codec == wanted, wanted.label())
        }),
    ),
    of(
        RowId::FrameRate,
        text!("row.frame_rate"),
        Some(|page| {
            let wanted = recommended::of(page).frame_rate;
            let is_it = page.settings().recording.frame_rate == wanted;
            recommended::hint(is_it, &wanted.to_string())
        }),
    ),
    of(
        RowId::QualityBy,
        text!("row.quality"),
        Some(|page| {
            let is_it =
                page.settings().recording.rate_control == recommended::of(page).rate_control;
            recommended::hint(is_it, bsp_model::settings::RatePreset::Balanced.label())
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
    of(RowId::Key(HotkeyAction::SaveClip), text!("action.save_clip"), None),
    of(RowId::ClipLength, text!("row.clip_length"), None),
    of(RowId::KeepLast, text!("row.keep_last"), None),
];
const MICROPHONE: GroupDef = group(text!("row.microphone"), MICROPHONE_ROWS);
const MICROPHONE_ROWS: &[RowDef] = &[
    of(RowId::Microphone, text!("row.microphone"), None),
    of(RowId::MicrophoneDevice, text!("row.microphone_device"), None),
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

/// Draws `which` at `ui`'s cursor, as wide as it allows.
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, which: SetupPage, now: f64) {
    match which {
        SetupPage::Games => games::setup::show(ui, page, now),
        SetupPage::Recording => {
            let columns: [&[&GroupDef]; 2] = [&[&VIDEO], &[&REPLAY, &MICROPHONE]];
            let top = ui.cursor().min;
            let width = ui.available_width();
            let is_wide = width >= TWO_COLUMNS;
            let column = if is_wide { (width - COLUMN_GAP) / 2.0 } else { width };
            let (mut at, mut bottom) = (top, top.y);
            for (salt, groups) in columns.into_iter().enumerate() {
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
            ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(top.x + width, bottom)));
        }
    }
}
