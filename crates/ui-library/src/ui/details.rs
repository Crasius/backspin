//! The details panel: 360 wide (until the user drags its edge) at the wall's right, the wall reflowing beside it. "Clip details"
//! with the clip's favourite star (the toggle every favourite shows, `buttons::favourite`) and the
//! close button, the clip's picture, its Name (Rename and F2 focus it), its Tags as chips with a
//! field to add one and the most used tags it lacks as suggestions, Game, Recorded, Length and
//! Size, and at the bottom Previous clip and Next clip. Every change saves at once through the
//! page's writes; the name when the field is left or Enter is pressed. Whether the panel is open
//! outlives a restart (the app keeps it). While it is open and no text field has the keyboard, Up
//! and Down step to the previous and next clip, and a click on a tile shows that clip here.

use bsp_i18n::t;
use bsp_model::clip::tags;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{
    Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};
use ui_theme::keys;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::chips::{self, TagGround};
use ui_widgets::controls::field;
use ui_widgets::layout::panel;

use super::{Page, picture};
use crate::logic::{Change, words};

/// The panel's left line, its padding and the gap between its blocks (`width: 360px;
/// border-left: 1px; padding: 20px; gap: 16px`, `border-box`: the content starts 21 in).
const BORDER: f32 = 1.0;
const PAD: f32 = 20.0;
const GAP: f32 = 16.0;
/// The head row (a head's controls), the picture (as wide as the content, 8 px corners).
const HEAD: f32 = tokens::HEAD_CONTROL;
const PICTURE_RADIUS: u8 = 8;
/// A label above its control (`.lb`: 16 high, 8 above the control).
const LABEL: f32 = 16.0;
const LABEL_GAP: f32 = 8.0;
/// Between a footer button's words and its key cap (`.bt`: `gap: 8px`).
const FOOTER_HINT_GAP: f32 = 8.0;
/// The tag box: 8 inside, chips 8 apart; the field's least width (`min-width: 80px`) and its
/// words 4 in (`padding: 0 4px`).
const BOX_PAD: f32 = 8.0;
const CHIP_GAP: f32 = 8.0;
const TAG_FIELD_MIN: f32 = 80.0;
const TAG_FIELD_PAD: i8 = 4;
/// How many suggestions show.
const SUGGESTIONS: usize = 3;
/// The footer's buttons, 8 apart.
const FOOTER_GAP: f32 = tokens::SPACE_S;

/// Which field takes the keyboard when the panel opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    None,
    Name,
    Tag,
}

/// The panel's state: open or not, the clip it shows and the fields' drafts.
#[derive(Default)]
pub(crate) struct Details {
    is_open: bool,
    clip: Option<ClipId>,
    name: String,
    /// The tag of the language [`Self::name`] was taken in: a clip without a title of the user's
    /// is named by its events, and a draft in the words of another language would be a rename.
    named_in: &'static str,
    tag: String,
    focus: Option<Focus>,
}

impl Details {
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn set_open(&mut self, is_open: bool) {
        self.is_open = is_open;
    }

    /// The clip the panel shows while open.
    pub fn shown(&self) -> Option<ClipId> {
        self.clip.filter(|_| self.is_open)
    }

    /// Shows `entry` (a click on its tile while the panel is open, Previous, Next).
    pub fn show_clip(&mut self, entry: &ClipEntry) {
        let language = bsp_i18n::language().tag;
        let is_other = self.clip != Some(entry.id);
        if is_other || self.named_in != language {
            self.name = words::title(&entry.sidecar);
            self.named_in = language;
        }
        if is_other {
            self.clip = Some(entry.id);
            self.tag.clear();
        }
    }

    /// Opens the panel on `entry` with `focus` (Edit details, Rename, Add tag).
    pub fn open_on(&mut self, entry: &ClipEntry, focus: Focus) {
        self.is_open = true;
        self.show_clip(entry);
        self.focus = Some(focus);
    }
}

/// The wall's rect and the panel's in `full` (the panel at the right, while it is open `width` wide).
pub(super) fn split(full: Rect, width: Option<f32>) -> (Rect, Option<Rect>) {
    let Some(width) = width else { return (full, None) };
    let left = (full.right() - width).max(full.left());
    (full.with_max_x(left), Some(full.with_min_x(left)))
}

/// Draws the panel into `rect`.
pub(super) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>) {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, 0, palette.panel);
    ui.painter().vline(rect.left() + 0.5, rect.y_range(), Stroke::new(1.0, palette.line));
    let order = page.order();
    let details = &mut page.state.details;
    let clip = details.clip.filter(|clip| order.contains(clip)).or_else(|| order.first().copied());
    let inner = rect.shrink(PAD).with_min_x(rect.left() + BORDER + PAD);
    let entry = clip.and_then(|clip| page.model.entry(clip)).cloned();
    head(ui, Rect::from_min_size(inner.min, vec2(inner.width(), HEAD)), page, entry.as_ref());
    let Some(entry) = entry else {
        return;
    };
    page.state.details.show_clip(&entry);
    let below = inner.with_min_y(inner.top() + HEAD + GAP);
    let mut ui = ui.new_child(UiBuilder::new().id_salt("library details").max_rect(below));
    ui.spacing_mut().item_spacing = vec2(0.0, GAP);
    picture_block(&mut ui, page, &entry);
    name_block(&mut ui, page, &entry);
    tags_block(&mut ui, page, &entry);
    let end = inner.bottom() - tokens::BAR_CONTROL;
    facts(&mut ui, end, &entry, (page.offset_minutes, page.today));
    footer(&mut ui, inner, page, (&order, entry.id));
    steps(&ui, page, (&order, entry.id));
}

/// "Clip details", the panel's heading for a screen reader too, the clip's favourite star and the
/// close button in `row`.
fn head(ui: &mut Ui, row: Rect, page: &mut Page<'_>, entry: Option<&ClipEntry>) {
    let palette = theme::palette(ui.ctx());
    let words = t!("details.title");
    let title = text::line(ui, words, TypeRole::Heading.font(), palette.text_primary, row.width());
    let at = pos2(row.left(), row.center().y - title.size().y / 2.0);
    let heading = ui.interact(
        Rect::from_min_size(at, title.size()),
        egui::Id::unique("library details title"),
        Sense::hover(),
    );
    heading.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, words));
    ui.ctx().accesskit_node_builder(heading.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_label(words);
    });
    ui.painter().galley(at, title, palette.text_primary);
    let close = Rect::from_min_size(pos2(row.right() - HEAD, row.top()), Vec2::splat(HEAD));
    let closed = ui_widgets::within(ui, close, |ui| {
        Button::icon(icons::X, t!("details.close")).head().show(ui)
    });
    if closed.clicked() {
        page.state.details.set_open(false);
    }
    let Some(entry) = entry else { return };
    let star = close.translate(vec2(-(HEAD + tokens::SPACE_XS), 0.0));
    let is_on = entry.sidecar.favourite;
    let pending = page.model.is_pending(entry.id);
    let clicked = ui_widgets::within(ui, star, |ui| {
        if pending {
            ui.disable();
        }
        buttons::favourite(is_on).head().show(ui).clicked()
    });
    if clicked {
        page.changes.push((entry.id, Change::Favourite(!is_on)));
    }
}

/// The clip's picture, 16 by 9 (320 by 180 in the panel's first width) with a 1 px ring. It is 1
/// wider than the content, so it takes only the content's width: the controls below keep theirs.
fn picture_block(ui: &mut Ui, page: &mut Page<'_>, entry: &ClipEntry) {
    let wide = ui.available_width() + 1.0;
    let size = vec2(wide, (wide * 9.0 / 16.0).round());
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
    let rect = Rect::from_min_size(slot.min, size);
    let ctx = ui.ctx().clone();
    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
    let here = page.model.is_here(entry.id);
    let thumb = page.thumbs.thumb(entry, here, size.x * ctx.pixels_per_point(), pass, now);
    let palette = theme::palette(ui.ctx());
    if let crate::thumbs::Thumb::Ready { texture, size, .. } = thumb {
        egui::Image::from_texture(egui::load::SizedTexture::new(texture, size))
            .uv(picture::cover(size, rect.size()))
            .corner_radius(PICTURE_RADIUS)
            .paint_at(ui, rect);
    } else {
        ui.painter().rect_filled(rect, PICTURE_RADIUS, palette.control);
    }
    ui.painter().rect_stroke(
        rect,
        PICTURE_RADIUS,
        Stroke::new(1.0, palette.line),
        StrokeKind::Outside,
    );
}

/// A label above a control (`.lb`: 12/600 in a 16 px line box, its half-leading floored as the
/// browser floors it, `ui_theme::text::half_leading`).
fn label(ui: &mut Ui, words: &str) {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LABEL), Sense::hover());
    let galley =
        text::line(ui, words, TypeRole::Section.font(), palette.text_secondary, rect.width());
    let at = pos2(rect.left(), rect.top() + text::half_leading(LABEL, &galley));
    ui.painter().galley(at, galley, palette.text_secondary);
}

/// Name and its field; the rename goes out when the field is left or Enter is pressed.
fn name_block(ui: &mut Ui, page: &mut Page<'_>, entry: &ClipEntry) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = LABEL_GAP;
        label(ui, t!("details.name_label"));
        let width = ui.available_width();
        let details = &mut page.state.details;
        let name = t!("details.name");
        let id = ui.make_persistent_id(("text field", name));
        if details.focus == Some(Focus::Name) {
            // Rename and F2 select the whole name, so typing replaces it.
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = egui::text::CCursorRange::select_all_str(&details.name);
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
            ui.memory_mut(|memory| memory.request_focus(id));
            details.focus = None;
        }
        let size = egui::vec2(width, tokens::FIELD_HEIGHT);
        let response = field::text_field(ui, &mut details.name, (name, name), size);
        let entered = response.lost_focus();
        let (escaped, keyed) = ui.input(|input| {
            let escaped = input.key_pressed(Key::Escape);
            (escaped, escaped || input.key_pressed(Key::Enter))
        });
        let escaped = entered && escaped;
        if entered && keyed {
            // Enter and Escape hand the keyboard back to the tile.
            ui.memory_mut(|memory| memory.request_focus(super::tile::tile_id(entry.id)));
        }
        let current = words::title(&entry.sidecar);
        if escaped {
            details.name.clone_from(&current);
        } else if entered {
            let name = details.name.trim().to_owned();
            if name.is_empty() {
                details.name.clone_from(&current);
            } else if name != current {
                page.changes.push((entry.id, Change::Title(name)));
            }
        }
    });
}

/// Tags: the box with the chips and the field to add one, then the suggestions.
fn tags_block(ui: &mut Ui, page: &mut Page<'_>, entry: &ClipEntry) {
    let own = entry.sidecar.tags.clone();
    let suggested: Vec<String> =
        page.tags.suggestions(&own, SUGGESTIONS).map(str::to_owned).collect();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = LABEL_GAP;
        label(ui, t!("details.tags"));
        let palette = theme::palette(ui.ctx());
        let width = ui.available_width();
        let top = ui.cursor().top();
        let inner_width = width - 2.0 * BOX_PAD;
        let height = box_height(ui, &own, inner_width);
        let rect = Rect::from_min_size(pos2(ui.cursor().left(), top), vec2(width, height));
        ui.painter().rect(
            rect,
            tokens::RADIUS_CONTROL,
            palette.field,
            Stroke::new(1.0, palette.line_strong),
            StrokeKind::Inside,
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink(BOX_PAD)));
        child.spacing_mut().item_spacing = Vec2::splat(CHIP_GAP);
        // Rows as high as the chips: the theme's 32 px interact height would centre them 2 lower
        // than the box pad.
        child.spacing_mut().interact_size.y = tokens::CONTROL_HEIGHT_SMALL;
        let mut removed = None;
        child.horizontal_wrapped(|ui| {
            for tag in &own {
                if chips::tag_chip(ui, tag, TagGround::Field).remove.clicked() {
                    removed = Some(tag.clone());
                }
            }
            let slot = field_slot(ui);
            tag_field(ui, slot, page, (entry.id, &own));
        });
        ui.advance_cursor_after_rect(rect);
        if let Some(tag) = removed {
            page.changes.push((entry.id, Change::Tags(tags::without_tag(own.clone(), &tag))));
        }
        if !suggested.is_empty() {
            // One row as high as the chips (`ui.horizontal` would take the taller interact
            // height and push what follows down).
            let row = vec2(width, tokens::CONTROL_HEIGHT_SMALL);
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(row, layout, |ui| {
                ui.spacing_mut().item_spacing.x = CHIP_GAP;
                for tag in &suggested {
                    if chips::suggestion_chip(ui, tag).clicked() {
                        page.changes
                            .push((entry.id, Change::Tags(tags::with_tag(own.clone(), tag))));
                    }
                }
            });
        }
    });
}

/// Where the tag field goes in the box's wrapping row: the rest of the chips' last row, or a row
/// of its own under them when less than its least width is left (as [`box_height`] counts).
fn field_slot(ui: &Ui) -> Rect {
    let remaining = ui.available_rect_before_wrap();
    let row = tokens::CONTROL_HEIGHT_SMALL;
    let (left, top) = if remaining.width() >= TAG_FIELD_MIN {
        (remaining.left(), remaining.top())
    } else {
        (ui.max_rect().left(), remaining.top() + row + CHIP_GAP)
    };
    Rect::from_min_max(pos2(left, top), pos2(ui.max_rect().right(), top + row))
}

/// The field that adds a tag to clip `id` holding `own`, in `slot`. It is drawn into the slot,
/// not added to the wrapping row: that would move it down for a rounding overshoot.
fn tag_field(ui: &mut Ui, slot: Rect, page: &mut Page<'_>, (id, own): (ClipId, &[String])) {
    let details = &mut page.state.details;
    let response = ui_widgets::within(ui, slot, |ui| {
        // The theme's floor for a text edit's height is the interact height; this one is the
        // chips' 28.
        ui.spacing_mut().interact_size.y = tokens::CONTROL_HEIGHT_SMALL;
        // egui paints the hint in the weak text colour: every hint is the dim text.
        ui.visuals_mut().weak_text_color = Some(theme::palette(ui.ctx()).text_faint);
        ui.add(
            TextEdit::singleline(&mut details.tag)
                .id(Id::unique("library add tag"))
                .hint_text(t!("details.add_tag"))
                .font(TypeRole::Body.font())
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(TAG_FIELD_PAD, 0)))
                .align(egui::Align2::LEFT_CENTER)
                .min_size(slot.size())
                .desired_width(slot.width()),
        )
    });
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(t!("details.add_tag")));
    if details.focus == Some(Focus::Tag) {
        response.request_focus();
        details.focus = None;
    }
    let entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    if entered && !details.tag.trim().is_empty() {
        let next = tags::with_tag(own.to_vec(), &details.tag);
        details.tag.clear();
        if next != own {
            page.changes.push((id, Change::Tags(next)));
        }
        response.request_focus();
    }
}

/// The tag box's height for `own` chips and the field in `width` (rows of 28, 8 apart).
fn box_height(ui: &Ui, own: &[String], width: f32) -> f32 {
    let mut rows = 1_usize;
    let mut x = 0.0;
    for tag in own {
        let chip = text::line(ui, tag, TypeRole::Chip.font(), egui::Color32::WHITE, f32::INFINITY)
            .size()
            .x
            + 36.0;
        if x > 0.0 && x + chip > width {
            rows += 1;
            x = 0.0;
        }
        x += chip + CHIP_GAP;
    }
    if x > 0.0 && x + TAG_FIELD_MIN > width {
        rows += 1;
    }
    let rows_f = super::layout::float(rows);
    2.0 * BOX_PAD + rows_f * tokens::CONTROL_HEIGHT_SMALL + (rows_f - 1.0) * CHIP_GAP
}

/// Game, Recorded, Length and Size: those that end above `end`, the footer's top, in a low window.
fn facts(ui: &mut Ui, end: f32, entry: &ClipEntry, (offset_minutes, today): (i32, words::Day)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let sidecar = &entry.sidecar;
        let recorded = words::recorded(sidecar.created, offset_minutes, today);
        for (name, value) in [
            (t!("details.game"), sidecar.game_name.as_str()),
            (t!("details.recorded"), recorded.as_str()),
            (t!("details.length"), &sidecar.duration.to_string()),
            (t!("details.size"), &entry.size.to_string()),
        ] {
            if ui.cursor().top() + tokens::DETAIL_ROW <= end {
                panel::detail_row(ui, name, value);
            }
        }
    });
}

/// Previous clip and Next clip at the panel's bottom, with the 1 px inset edge (`.bt`).
fn footer(ui: &mut Ui, inner: Rect, page: &mut Page<'_>, (order, clip): (&[ClipId], ClipId)) {
    let height = tokens::BAR_CONTROL;
    let half = (inner.width() - FOOTER_GAP) / 2.0;
    let row = Rect::from_min_size(
        pos2(inner.left(), inner.bottom() - height),
        vec2(inner.width(), height),
    );
    let place = order.iter().position(|&each| each == clip);
    let previous =
        place.and_then(|place| place.checked_sub(1)).and_then(|at| order.get(at).copied());
    let next = place.and_then(|place| order.get(place + 1).copied());
    let left = Rect::from_min_size(row.min, vec2(half, height));
    let right = Rect::from_min_size(pos2(row.right() - half, row.top()), vec2(half, height));
    let back = ui_widgets::within(ui, left, |ui| {
        if previous.is_none() {
            ui.disable();
        }
        Button::secondary(t!("details.previous"))
            .outlined()
            .key_hint("Up")
            .hint_gap(FOOTER_HINT_GAP)
            .bar()
            .min_width(half)
            .show(ui)
            .clicked()
    });
    let on = ui_widgets::within(ui, right, |ui| {
        if next.is_none() {
            ui.disable();
        }
        Button::secondary(t!("details.next"))
            .outlined()
            .key_hint("Down")
            .hint_gap(FOOTER_HINT_GAP)
            .bar()
            .min_width(half)
            .show(ui)
            .clicked()
    });
    let to = if back {
        previous
    } else if on {
        next
    } else {
        None
    };
    if let Some(to) = to {
        step_to(page, to);
    }
}

/// Up and Down while the panel is open and no text field has the keyboard.
fn steps(ui: &Ui, page: &mut Page<'_>, (order, clip): (&[ClipId], ClipId)) {
    if !ui.is_enabled() || keys::is_typing(ui.ctx()) || page.state.confirming.is_some() {
        return;
    }
    let (up, down) = ui.input_mut(|input| {
        (
            input.consume_key(Modifiers::NONE, Key::ArrowUp),
            input.consume_key(Modifiers::NONE, Key::ArrowDown),
        )
    });
    let place = order.iter().position(|&each| each == clip);
    let to = match (up, down, place) {
        (true, _, Some(place)) => place.checked_sub(1).and_then(|at| order.get(at)),
        (_, true, Some(place)) => order.get(place + 1),
        _ => None,
    };
    if let Some(&to) = to {
        step_to(page, to);
        ui.ctx().request_repaint();
    }
}

/// Shows `clip` in the panel and brings its tile into view.
fn step_to(page: &mut Page<'_>, clip: ClipId) {
    if let Some(entry) = page.model.entry(clip) {
        page.state.details.show_clip(entry);
        page.state.grid.reveal = Some(clip);
    }
}
