//! The details card keeps the clip facts above both pages. Overlay settings replace the
//! details and file actions, leaving the full picture available for placement.
//!
//! **The copy's line.** The panel says what the clip's copies do, as the library's card does
//! (`ui_library::logic::upload`), from what the app sets every frame ([`CopyLine`]): the quiet
//! cloud of a clip with a copy elsewhere, or the upload's icon and its short words ("Queued",
//! "42 %", "Waits: game running", "Upload failed", "Uploaded"), with the whole sentence as its
//! tooltip and its spoken name, and "Try again" after a failure. A wait shows its whole sentence
//! instead (why, and what ends it) where that fits. Its words end in an ellipsis where they would
//! not fit, and a row that leaves them less than [`WORDS_ROOM`] keeps only its icon and "Try
//! again" as an icon.

//!
//! **Panels of add-ons.** While an add-on has something to say beside this clip, tabs under the
//! facts switch between the clip's own details and its panel ([`pages`]); where the tabs do not fit
//! they are one dropdown. The choice holds from clip to clip, and a clip the chosen panel has
//! nothing for shows its details. A panel whose add-on has colours of its own wears them, down to
//! the ground between the tabs and the foot (`ui_view::looks`).

use backspin_contract::place::Content;
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Color32, Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole, viewer};
use ui_theme::theme::{self, icons};
use ui_view::looks;
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::{dropdown, tabs};

use super::super::act::Intent;
use super::super::adds::{self, Stands};
use super::super::parts::{self, SIDE_PAD};
use super::super::{Stage, overlay, presets};
use crate::logic::keys::Command;

/// The room between the head's and the foot's buttons.
const GAP: f32 = tokens::SPACE_S;
/// The least room the copy's words keep before only its icon stays (our own: "Waits: game"
/// and an ellipsis).
const WORDS_ROOM: f32 = 96.0;

/// What the open clip's copies do now (module doc, The copy's line).
#[derive(Clone, Debug, PartialEq)]
pub struct CopyLine {
    pub icon: icons::Icon,
    /// The short words after the icon; `None` for the quiet cloud.
    pub words: Option<String>,
    /// The longer words shown in place of `words` where they fit whole: a wait's sentence.
    pub long: Option<String>,
    /// The whole sentence: the tooltip and the spoken name.
    pub said: String,
    /// Inked in the warning colour (a failure, a warning line).
    pub is_warning: bool,
    /// "Try again" stands after it: the upload failed.
    pub retry: bool,
}

/// The panel in `rect` (module doc): its head, its info rows, the side panel's rows through
/// `rows` in the room between, and its foot.
pub(in super::super) fn show(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    rect: Rect,
    rows: impl FnOnce(&mut Ui, &mut Stage<'_>, Rect),
) {
    let inner = rect.shrink(1.0);
    // On the narrow card the pinned rows leave room to read a complete group of controls.
    let compact = rect.width() < viewer::PANEL;
    let inset = if compact { tokens::SPACE_S } else { 0.0 };
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), viewer::PANEL_HEAD - inset));
    if let Some(part) = stage.session.overlay.as_ref().and_then(|overlay| overlay.edit.selected) {
        let back = ui_widgets::layout::panel::page_head_in(ui, head, |ui| {
            let back = Button::secondary(t!("hint.back"))
                .with_icon(icons::CARET_LEFT)
                .head()
                .named(t!("viewer.back_to_details"))
                .tooltip(t!("viewer.back_to_details"))
                .show(ui);
            ui_widgets::layout::panel::head_title(ui, t!("overlay.name"));
            back.clicked()
        });
        if back {
            stage.intents.push(Intent::Back);
        }
        let info = Rect::from_min_size(
            head.left_bottom() + vec2(SIDE_PAD, tokens::SPACE_S),
            vec2(inner.width() - 2.0 * SIDE_PAD, viewer::INFO_ROW),
        );
        facts(ui, stage, info);
        let start = pos2(rect.left(), info.bottom() + tokens::SPACE_S);
        overlay::inspector::show(ui, stage, Rect::from_min_max(start, rect.max), part);
        return;
    }
    let foot_top = (inner.bottom() - (viewer::PANEL_FOOT - inset)).max(head.bottom());
    let foot = Rect::from_min_max(pos2(inner.left(), foot_top), inner.max);
    head_row(ui, stage, head.shrink2(vec2(SIDE_PAD - tokens::SPACE_S, 0.0)));
    let title = Rect::from_min_size(head.left_bottom(), vec2(inner.width(), tokens::BAR_CONTROL));
    ui_widgets::within(ui, title, |ui| super::name(ui, stage, title.height()));
    let gap = if compact { 0.0 } else { tokens::SPACE_XS };
    let mut top = title.bottom() + gap;
    let row = |top: f32| {
        Rect::from_min_size(
            pos2(inner.left() + SIDE_PAD, top),
            vec2(inner.width() - 2.0 * SIDE_PAD, viewer::INFO_ROW),
        )
    };
    let meta = stage.session.meta.clone();
    meta_line(ui, &meta, row(top));
    top += viewer::INFO_ROW + gap;
    facts(ui, stage, row(top));
    top += viewer::INFO_ROW;
    if let Some(line) = stage.session.copy_line.clone() {
        if copy_row(ui, line, row(top)) {
            stage.intents.push(Intent::TryUploadAgain);
        }
        top += viewer::INFO_ROW;
    }
    let palette = theme::palette(ui.ctx());
    let line = Stroke::new(1.0, palette.line);
    let mut between = Rect::from_min_max(
        pos2(inner.left(), top + tokens::SPACE_S + 2.0 * gap),
        pos2(inner.right(), foot.top()),
    );
    let mut chosen = None;
    if !stage.here.panels.is_empty() {
        let row = Rect::from_min_size(between.min, vec2(between.width(), tabs::TAB_HEIGHT));
        chosen = pages(ui, stage, row.shrink2(vec2(SIDE_PAD - tokens::SPACE_M, 0.0)));
        between.min.y = row.bottom() + 1.0;
    }
    ui.painter().hline(inner.shrink(SIDE_PAD).x_range(), between.top() - 0.5, line);
    match chosen {
        Some(chosen) => added(ui, stage, chosen, between),
        None => rows(ui, stage, between.expand2(vec2(1.0, 0.0))),
    }
    ui.painter().hline(inner.shrink(SIDE_PAD).x_range(), foot.top() + 0.5, line);
    foot_row(ui, stage, foot.shrink2(vec2(SIDE_PAD - tokens::SPACE_S, 0.0)));
}

/// The pages of the panel in `row` (module doc, Panels of add-ons): the panel chosen, by its place,
/// or `None` for the clip's own details.
fn pages(ui: &mut Ui, stage: &mut Stage<'_>, row: Rect) -> Option<usize> {
    let panels = &stage.here.panels;
    let at = stage
        .panel
        .as_ref()
        .and_then(|name| panels.iter().position(|panel| adds::name_of(&panel.added) == *name));
    let titles = panels.iter().map(|panel| panel.added.contribution.title.as_str());
    let labels: Vec<&str> = std::iter::once(t!("viewer.details")).chain(titles).collect();
    let mut selected = at.map_or(0, |at| at + 1);
    let changed = ui_widgets::within(ui, row, |ui| {
        if tabs::tabs_width(ui, &labels) <= row.width() {
            return tabs::tabs(ui, ui.scope_id().with("viewer pages"), &labels, &mut selected);
        }
        let look = dropdown::Look::Panel(row.width());
        dropdown::choose(ui, look, &labels, &mut selected, t!("viewer.pages"))
    });
    let chosen = selected.checked_sub(1).filter(|at| *at < panels.len());
    if changed {
        *stage.panel =
            chosen.and_then(|at| panels.get(at)).map(|panel| adds::name_of(&panel.added));
    }
    chosen
}

/// The add-on's panel at place `at`, scrolling in `rect` when it is higher.
fn added(ui: &mut Ui, stage: &mut Stage<'_>, at: usize, rect: Rect) {
    let Some(Stands { added, content }) = stage.here.panels.get(at) else { return };
    let (Some(Content::View(node)), Some(painter)) = (content.as_deref(), &mut stage.painter)
    else {
        return;
    };
    let about = adds::about(stage.session.entry.id);
    let places = painter.places;
    let has_ground = places.look_of(&added.addon).is_some();
    let draw = |ui: &mut Ui| {
        if has_ground {
            ui.painter().rect_filled(rect, 0, theme::palette(ui.ctx()).panel);
        }
        ui.push_id(adds::name_of(added), |ui| {
            super::detail_scroll(ui, rect, about.clone(), false).show(ui, |ui| {
                let pad = vec2(SIDE_PAD, tokens::SPACE_M);
                let width = rect.width() - 2.0 * pad.x;
                let height = painter.height(ui, (added, &about), node, width);
                let (whole, _) = ui
                    .allocate_exact_size(vec2(rect.width(), height + 2.0 * pad.y), Sense::hover());
                ui_widgets::within(ui, whole.shrink2(pad), |ui| {
                    painter.node(ui, added, &about, node);
                });
            });
        });
    };
    ui_widgets::within(ui, rect, |ui| looks::dressed(places, ui, &added.addon, draw));
}

/// Position, favourite and close. The file actions have their own row at the foot.
fn head_row(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let is_favourite = stage.session.is_favourite();
    let favourite = buttons::favourite(is_favourite).head();
    let close = Button::icon(icons::X, t!("full.close_key")).head();
    let right = favourite.width(ui) + close.width(ui) + GAP;
    ui_widgets::within(ui, rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(tokens::SPACE_S);
            let room = (ui.available_width() - right - GAP).max(0.0);
            parts::words(
                ui,
                &stage.session.place,
                (TypeRole::Body.font(), palette.text_secondary),
                room,
            );
            let undo = Button::icon(icons::ARROW_COUNTER_CLOCKWISE, t!("viewer.undo")).head();
            if stage.session.organizer.undo.is_some()
                && ui.available_width() >= right + GAP + undo.width(ui)
                && undo.show(ui).clicked()
            {
                stage.intents.push(Intent::Undo);
            }
            push_right(ui, right);
            if favourite.show(ui).clicked() {
                stage.intents.push(Intent::Favourite(!is_favourite));
            }
            if close.show(ui).clicked() {
                stage.intents.push(Intent::Back);
            }
        });
    });
}

/// Reserve size and duration first. Only the recording description can elide.
fn facts(ui: &mut Ui, stage: &Stage<'_>, rect: Rect) {
    let details = &stage.session.details;
    let palette = theme::palette(ui.ctx());
    let mut x = rect.left();
    let fields = [
        (t!("viewer.size"), &details.size),
        (t!("trim.length"), &details.length),
        (t!("viewer.saved_by"), &details.saved_by),
    ];
    for (n, (label, value)) in fields.into_iter().enumerate() {
        let color = if n == 0 { palette.text_strong } else { palette.text_secondary };
        let face = if n == 0 { TypeRole::Control } else { TypeRole::Body };
        let line = text::line(ui, value, face.font(), color, (rect.right() - x).max(0.0));
        let words =
            Rect::from_center_size(pos2(x + line.size().x / 2.0, rect.center().y), line.size());
        let shown = ui.interact(words, ui.scope_id().with(("clip fact", n)), Sense::hover());
        shown.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label}: {value}")));
        if line.elided {
            shown.on_hover_text(value);
        }
        ui.painter().galley(words.min, line, color);
        x = words.right() + tokens::GAP_10;
        if n < 2 {
            ui.painter().circle_filled(
                pos2(x, rect.center().y),
                tokens::SPACE_2XS,
                palette.text_secondary,
            );
            x += tokens::GAP_10;
        }
    }
}

/// Room so that what follows, `width` wide, ends at the row's right; the parts still draw left
/// to right, the keyboard's order.
fn push_right(ui: &mut Ui, width: f32) {
    let spare = ui.available_width() - width;
    if spare > 0.0 {
        ui.add_space(spare);
    }
}

/// The clip's meta line in `rect`, cut with an ellipsis and the whole as its tooltip.
fn meta_line(ui: &mut Ui, meta: &str, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let ink = palette.text_secondary;
    let galley = text::line(ui, meta, TypeRole::Body.font(), ink, rect.width());
    let is_cut = galley.elided;
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let shown = Rect::from_min_size(at, galley.size());
    ui.painter().galley(at, galley, ink);
    let response = ui.interact(shown, ui.scope_id().with("viewer meta"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, meta));
    if is_cut {
        response.on_hover_text(meta);
    }
}

/// The copy's line in `rect` (module doc); whether "Try again" was clicked.
fn copy_row(ui: &mut Ui, line: CopyLine, rect: Rect) -> bool {
    let line = fitted(ui, line, rect.width());
    let bare = copy_width(ui, &line, None);
    let spare = rect.width() - bare;
    let words_room = (spare >= WORDS_ROOM).then_some(spare);
    ui_widgets::within(ui, rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
            copy_line(ui, &line, words_room)
        })
        .inner
    })
}

/// `line` with its long words as its words when they fit whole in `room`.
fn fitted(ui: &Ui, mut line: CopyLine, room: f32) -> CopyLine {
    if let Some(long) = line.long.take() {
        let galley = text::line(ui, &long, TypeRole::Body.font(), Color32::WHITE, f32::INFINITY);
        if galley.size().x + copy_width(ui, &line, None) <= room {
            line.words = Some(long);
        }
    }
    line
}

/// The room the copy's line takes: its icon, its words cut to `words_room` and "Try again";
/// `None` without the words and with "Try again" as an icon.
fn copy_width(ui: &Ui, line: &CopyLine, words_room: Option<f32>) -> f32 {
    let is_compact = words_room.is_none();
    let words = line.words.as_deref().zip(words_room).map_or(0.0, |(words, room)| {
        let galley = text::line(ui, words, TypeRole::Body.font(), Color32::WHITE, room);
        tokens::SPACE_XS + galley.size().x
    });
    let retry = if line.retry { tokens::SPACE_S + try_again(is_compact).width(ui) } else { 0.0 };
    icons::SIZE + words + retry
}

fn try_again(is_compact: bool) -> Button<'static> {
    if is_compact {
        Button::icon(icons::ARROW_CLOCKWISE, t!("viewer.upload_again"))
    } else {
        Button::secondary(t!("try_again"))
            .with_icon(icons::ARROW_CLOCKWISE)
            .tooltip(t!("viewer.upload_again"))
    }
}

/// The copy's line (module doc), its words cut to what is left of `words_room` after "Try
/// again"; whether "Try again" was clicked.
fn copy_line(ui: &mut Ui, line: &CopyLine, words_room: Option<f32>) -> bool {
    let is_compact = words_room.is_none();
    let palette = theme::palette(ui.ctx());
    let ink = if line.is_warning { palette.warning } else { palette.text_secondary };
    let retry_room =
        if line.retry { tokens::SPACE_S + try_again(is_compact).width(ui) } else { 0.0 };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_XS;
        let (rect, _) = ui.allocate_exact_size(vec2(icons::SIZE, icons::SIZE), Sense::hover());
        icons::paint(ui.painter(), line.icon, rect.center(), icons::SIZE, ink);
        let mut whole = rect;
        if let Some((words, room)) = line.words.as_ref().zip(words_room) {
            let galley =
                text::line(ui, words, TypeRole::Body.font(), ink, (room - retry_room).max(0.0));
            let (at, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(at.min, galley, ink);
            whole = whole.union(at);
        }
        let said = line.said.clone();
        let response = ui.interact(whole, ui.scope_id().with("copy line"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        response.on_hover_text(line.said.as_str());
    });
    line.retry && try_again(is_compact).show(ui).clicked()
}

/// Delete at the left, Copy and Show in folder at the right (module doc).
fn foot_row(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    ui_widgets::within(ui, rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(tokens::SPACE_S);
            let delete =
                Button::icon(icons::TRASH, t!("viewer.delete_key")).bar().named(t!("menu.delete"));
            if delete.show(ui).clicked() {
                stage.intents.push(Intent::Command(Command::Delete));
            }
            let copy = Button::icon(icons::COPY, t!("viewer.copy_key"));
            let folder = Button::icon(icons::FOLDER_SIMPLE, t!("show_in_folder"));
            let width = ui.available_width() - copy.width(ui) - folder.width(ui) - 2.0 * GAP;
            let tip = stage.list_blocker.unwrap_or(presets::TIP.get());
            let export = Button::primary(t!("viewer.export"))
                .with_icon(icons::EXPORT)
                .bar()
                .min_width(width)
                .pressed(stage.list.is_open)
                .tooltip(tip);
            let shown = ui.add_enabled_ui(stage.list_blocker.is_none(), |ui| export.show(ui)).inner;
            let shown = shown.on_disabled_hover_text(tip);
            presets::list(ui, stage, &shown, shown.clicked());
            if copy.show(ui).clicked() {
                stage.intents.push(Intent::CopyFile);
            }
            if folder.show(ui).clicked() {
                stage.intents.push(Intent::ShowInFolder);
            }
        });
    });
}
