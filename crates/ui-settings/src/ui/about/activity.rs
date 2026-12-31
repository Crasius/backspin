//! The activity log (UW-02) in a dialog that About's Activity row opens: what happened in the
//! background, newest first, with its time and level, in a card, in the app's dialog; one about files
//! has "Open folder" at its end
//! (`ui_widgets::layout::dialog`). Copy all puts the whole log with its dates on the clipboard for
//! a report; Close, Escape and a click on the veil close it, and Close has the focus when it opens,
//! so Enter closes it from the keyboard. There is no Clear: the log keeps only its last
//! `ACTIVITY_BOUND` entries, and clearing could not be taken back.

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{Id, Rect, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::layout::dialog;

use crate::activity::{Entry, Level};
use crate::page::{Action, SettingsPage};
use crate::ui::card::{self, Words};
use crate::ui::controls;

/// The most the list takes before it scrolls (our own number: room above and below it in the
/// smallest window); the dialog is the wide one (`dialog::WIDE`, a log line of about 70
/// characters).
const LIST_HEIGHT: f32 = 360.0;
pub(crate) const TITLE: Text = text!("row.activity");
/// The Close button's name for screen readers.
pub(crate) const CLOSE: Text = text!("activity.close");
const SAYS: Text = text!("activity.says");
const EMPTY: Text = text!("activity.none");
/// The entries' inset in the card (a row's `padding: 0 16px`).
const INSET: f32 = tokens::SPACE_L;

/// Whether the dialog stands open, and whether it opened this frame (Close takes the focus).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Dialog {
    #[default]
    Closed,
    Opening,
    Open,
}

/// Draws the dialog while it stands open (module doc).
pub(crate) fn show(ui: &Ui, page: &mut SettingsPage) {
    if page.view.activity == Dialog::Closed {
        return;
    }
    let is_new = page.view.activity == Dialog::Opening;
    let mut opens = None;
    let modal = dialog::show(ui.ctx(), Id::unique("ui-settings activity"), dialog::WIDE, |ui| {
        dialog::title(ui, TITLE.get());
        dialog::text(ui, SAYS.get());
        dialog::gap(ui);
        card::card(ui, None, |ui, card| {
            if page.activity.is_empty() {
                card.row(ui, Words::new(EMPTY.get(), None), tokens::SETTINGS_ROW, |_, _| ());
                return;
            }
            ScrollArea::vertical().max_height(LIST_HEIGHT).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    for (index, entry) in page.activity.newest_first().enumerate() {
                        let id = Id::unique(("ui-settings activity", index));
                        if line(ui, entry, id) {
                            opens.clone_from(&entry.folder);
                        }
                    }
                },
            );
        });
        dialog::foot(ui, |ui| buttons(ui, page, is_new))
    });
    let is_closed = modal.inner || modal.should_close();
    if let Some(folder) = opens {
        page.request(Action::OpenFolder(folder));
    }
    page.view.activity = if is_closed { Dialog::Closed } else { Dialog::Open };
}

/// Close and Copy all, laid out from the foot's right end; true when Close was pressed.
fn buttons(ui: &mut Ui, page: &SettingsPage, is_new: bool) -> bool {
    let has_entries = !page.activity.is_empty();
    // Named apart from the window's own Close in the title bar.
    let close = Button::primary(t!("button.close")).named(CLOSE.get()).show(ui);
    if is_new {
        close.request_focus();
    }
    let copy = ui
        .add_enabled_ui(has_entries, |ui| {
            Button::secondary(t!("button.copy_all")).with_icon(icons::COPY).show(ui).clicked()
        })
        .inner;
    if copy {
        ui.ctx().copy_text(page.activity.to_text());
    }
    close.clicked()
}

/// One entry: its time, its level's icon (named for screen readers) and its text, wrapped, and "Open
/// folder" where it is about files; whether that was pressed.
fn line(ui: &mut Ui, entry: &Entry, id: Id) -> bool {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let left = ui.cursor().left() + INSET;
    let time =
        text::line(ui, &entry.time, TypeRole::Field.font(), palette.text_secondary, f32::INFINITY);
    let (icon, color) = match entry.level {
        Level::Info => (icons::INFO, palette.text_secondary),
        Level::Warning => (icons::WARNING, palette.warning),
        Level::Error => (icons::WARNING_CIRCLE, palette.error),
    };
    let icon_left = left + time.size().x + tokens::SPACE_M;
    let text_left = icon_left + tokens::ICON_SMALL + tokens::SPACE_S;
    let right = ui.cursor().left() + width - INSET;
    let opens = t!("activity.open_folder");
    let of_button =
        entry.folder.as_ref().map(|_| buttons::inline_action_width(ui, opens) + tokens::SPACE_M);
    let room = (right - of_button.unwrap_or_default() - text_left).max(1.0);
    let body =
        controls::wrapped(ui, &entry.text, TypeRole::Body.font(), palette.text_primary, room);
    let height = body.size().y.max(time.size().y) + 2.0 * tokens::SPACE_S;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let top = rect.top() + tokens::SPACE_S;
    let time_rect = Rect::from_min_size(pos2(left, top), time.size());
    let response = ui.interact(time_rect, id.with("time"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &entry.time));
    ui.painter().galley(time_rect.min, time, palette.text_secondary);
    let center = pos2(icon_left + tokens::ICON_SMALL / 2.0, time_rect.center().y);
    let icon_rect = Rect::from_center_size(center, vec2(tokens::ICON_SMALL, tokens::ICON_SMALL));
    let response = ui.interact(icon_rect, id.with("level"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, entry.level.word()));
    ui_widgets::glyph::paint(ui, icon, center, tokens::ICON_SMALL, color);
    let text_rect = Rect::from_min_size(pos2(text_left, top), body.size());
    let response = ui.interact(text_rect, id.with("text"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &entry.text));
    ui.painter().galley(text_rect.min, body, palette.text_primary);
    entry.folder.is_some()
        && buttons::inline_action(ui, pos2(right, center.y), (opens, opens), true).clicked()
}
