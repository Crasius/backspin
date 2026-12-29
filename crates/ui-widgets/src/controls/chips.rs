//! Small pills: tag chips with their remove cross and the "+ tag" suggestion chips (the clip
//! details and the viewer; the cross and the plus are icons), key hints (`.kc`, "Previous clip"
//! with the up arrow, [`super::key_face`]), filter chips (one per game or event kind; on or off),
//! badges (a state or a marker beside a name), count badges, and the copy chip (a value that copies
//! itself on a click and says so for a moment).
//!
//! A chip keeps its size in both states, so a row of filters never shifts when one turns on.
//! Badge text is the primary text on a raised surface and the tone is a dot beside it, so every
//! badge reads 4.5:1 whatever its tone, and the tone is never the colour of the words alone.

use bsp_i18n::{inside, t};
use egui::accesskit::Role;
use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::keys;
use ui_theme::narrow;
use ui_theme::text;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};

use crate::controls::key_face;
use crate::layout::row;

/// Inside a chip, beside its text (`.sug`: 10).
const CHIP_PADDING: f32 = tokens::GAP_10;
/// A tag chip: its text's left padding, its remove button and the gaps around that (`.tg`).
const TAG_LEFT: f32 = tokens::GAP_10;
const TAG_RIGHT: f32 = tokens::SPACE_XS;
const TAG_GAP: f32 = tokens::SPACE_2XS;
const REMOVE: f32 = 20.0;
/// The cross of a tag's remove button: a "×" in 13/600 draws about 7 by 7, and the cross spans half
/// its box ([`icons::X`]).
const CROSS: f32 = 14.0;
/// The plus before a suggestion's words: a "+" in 13 px is about 7 wide and 3.5 from the words.
const PLUS: f32 = 12.0;
const PLUS_GAP: f32 = 3.0;
const BADGE_HEIGHT: f32 = 20.0;
const BADGE_PADDING: f32 = 8.0;
/// The tone dot of a badge and its gap to the text.
const DOT: f32 = 6.0;
const DOT_GAP: f32 = 6.0;
/// Counts above this read "99+" (our own cap: a badge, not a statistic).
const COUNT_CAP: usize = 99;
/// How long the copy chip shows its check after a copy (our own number).
pub const COPIED_FOR: f64 = 1.5;

/// The tone of a badge's dot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Error,
    /// An event marker's own colour (kill, headshot).
    Marker(Color32),
}

impl Tone {
    /// The colour of `self` in `palette`.
    pub fn color(self, palette: &Palette) -> Color32 {
        match self {
            Self::Neutral => palette.text_secondary,
            Self::Accent => palette.accent,
            Self::Success => palette.success,
            Self::Warning => palette.warning,
            Self::Error => palette.error,
            Self::Marker(color) => color,
        }
    }
}

/// A filter pill: off, the suggestion chip's outline; on, the light inverse fill with dark words.
/// True in the response's `changed` when a click flipped `is_on`.
pub fn filter_chip(ui: &mut Ui, label: &str, is_on: &mut bool) -> Response {
    let palette = theme::palette(ui.ctx());
    let galley = text::line(ui, label, TypeRole::Chip.font(), Color32::PLACEHOLDER, f32::INFINITY);
    let size = vec2(galley.size().x + 2.0 * CHIP_PADDING, tokens::CONTROL_HEIGHT_SMALL);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *is_on = !*is_on;
        response.mark_changed();
    }
    let shown = *is_on;
    response.widget_info(|| WidgetInfo::selected(Role::Button, response.enabled(), shown, label));
    if ui.is_rect_visible(rect) {
        let resting = if shown { palette.inverse } else { Color32::TRANSPARENT };
        let fill = row::state_fill(ui, &response, resting);
        let stroke = Stroke::new(1.0, if shown { palette.inverse } else { palette.line_strong });
        ui.painter().rect(rect, tokens::RADIUS_LARGE, fill, stroke, StrokeKind::Inside);
        let ink = if shown { palette.on_inverse } else { palette.text_tint };
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
        crate::focus::ring_round(ui, &response, rect);
    }
    response
}

/// Where a tag chip sits: inside the details' tag box (a field) it takes the raised fill; on a
/// panel (the viewer) the field fill with the inset edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagGround {
    Field,
    Panel,
}

/// What a [`tag_chip`] answered: the chip and its remove button.
pub struct TagChip {
    pub chip: Response,
    pub remove: Response,
}

/// A tag (`.tg`): its words and a round remove button "×" named "Remove tag {tag}".
pub fn tag_chip(ui: &mut Ui, tag: &str, ground: TagGround) -> TagChip {
    let palette = theme::palette(ui.ctx());
    // Wrap at whole chips. A single long tag must still leave its remove button in reach.
    let room = ui.max_rect().width() - TAG_LEFT - TAG_GAP - REMOVE - TAG_RIGHT;
    let galley = text::line(ui, tag, TypeRole::Chip.font(), palette.text_primary, room.max(0.0));
    let elided = galley.elided;
    let size = vec2(
        TAG_LEFT + galley.size().x + TAG_GAP + REMOVE + TAG_RIGHT,
        tokens::CONTROL_HEIGHT_SMALL,
    );
    let (rect, chip) = ui.allocate_exact_size(size, Sense::hover());
    chip.widget_info(|| WidgetInfo::labeled(Role::Label, true, tag));
    let button = Rect::from_center_size(
        pos2(rect.right() - TAG_RIGHT - REMOVE / 2.0, rect.center().y),
        vec2(REMOVE, REMOVE),
    );
    let name = t!("chip.remove_tag", tag);
    let remove = ui.interact(button, chip.id.with("remove"), Sense::click());
    remove.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if ui.is_rect_visible(rect) {
        let (fill, stroke) = match ground {
            TagGround::Field => (palette.raise, Stroke::NONE),
            TagGround::Panel => (palette.field, Stroke::new(1.0, palette.line_strong)),
        };
        ui.painter().rect(rect, tokens::RADIUS_LARGE, fill, stroke, StrokeKind::Inside);
        let at = pos2(rect.left() + TAG_LEFT, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_primary);
        let lit = row::state_fill(ui, &remove, Color32::TRANSPARENT);
        ui.painter().rect_filled(button, tokens::RADIUS_PILL, lit);
        crate::glyph::paint(ui, icons::X, button.center(), CROSS, palette.text_secondary);
        crate::focus::ring_round(ui, &remove, button);
    }
    let chip = if elided { chip.on_hover_text(tag) } else { chip };
    TagChip { chip, remove: remove.on_hover_text(name) }
}

/// The width of a [`tag_chip`] of `tag` where there is room, for rows that plan theirs.
pub fn tag_width(ui: &Ui, tag: &str) -> f32 {
    let words = crate::elide::width(ui, tag, TypeRole::Chip.font());
    TAG_LEFT + words + TAG_GAP + REMOVE + TAG_RIGHT
}

/// The width of a [`suggestion_chip`] of `label` where there is room.
pub fn suggestion_width(ui: &Ui, label: &str) -> f32 {
    let words = crate::elide::width(ui, label, TypeRole::Chip.font());
    PLUS + PLUS_GAP + words + 2.0 * CHIP_PADDING
}

/// A suggestion (`.sug`): the plus and `label` on an outline, in the tint colour, named
/// "+ {label}"; a click adds it.
pub fn suggestion_chip(ui: &mut Ui, label: &str) -> Response {
    let ink = theme::palette(ui.ctx()).text_tint;
    outline_chip(ui, label, ink)
}

/// The viewer's "+ Add tag": the suggestion's outline with the quieter ink.
pub fn add_chip(ui: &mut Ui, label: &str) -> Response {
    let ink = theme::palette(ui.ctx()).text_secondary;
    outline_chip(ui, label, ink)
}

fn outline_chip(ui: &mut Ui, label: &str, ink: Color32) -> Response {
    let palette = theme::palette(ui.ctx());
    let room = ui.max_rect().width() - PLUS - PLUS_GAP - 2.0 * CHIP_PADDING;
    let galley = text::line(ui, label, TypeRole::Chip.font(), ink, room.max(0.0));
    let elided = galley.elided;
    let content = PLUS + PLUS_GAP + galley.size().x;
    let size = vec2(content + 2.0 * CHIP_PADDING, tokens::CONTROL_HEIGHT_SMALL);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, response.enabled(), format!("+ {label}"))
    });
    if ui.is_rect_visible(rect) {
        let fill = row::state_fill(ui, &response, Color32::TRANSPARENT);
        let stroke = Stroke::new(1.0, palette.line_strong);
        ui.painter().rect(rect, tokens::RADIUS_LARGE, fill, stroke, StrokeKind::Inside);
        let left = rect.left() + CHIP_PADDING;
        crate::glyph::paint(ui, icons::PLUS, pos2(left + PLUS / 2.0, rect.center().y), PLUS, ink);
        let at = pos2(left + PLUS + PLUS_GAP, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, ink);
        crate::focus::ring_round(ui, &response, rect);
    }
    if elided { response.on_hover_text(label) } else { response }
}

/// The width of a key hint showing `key`, for rows that plan their room.
pub fn key_hint_width(ui: &Ui, key: &str, weight: TextWeight) -> f32 {
    key_face::width(ui, key, &key_font(weight)) + 2.0 * tokens::KEY_HINT_PAD + 2.0
}

/// The key's words: 11 px in `weight`, the weight of the words before the cap (`.kc` sets only its
/// size, so on Save it is 600, on "Set start" 500).
fn key_font(weight: TextWeight) -> egui::FontId {
    egui::FontId::new(TypeRole::Key.size(), fonts::family(weight))
}

/// A key hint (`.kc`) with its left edge and vertical centre at `left_center`: the key in 11 px
/// secondary words of `weight` inside a 1 px edge with 4 px corners; `on_light` for one on the
/// primary button's light fill, whose words draw a weight lighter in the same room
/// ([`TextWeight::lighter`]). Its rect.
pub fn paint_key_hint(
    ui: &Ui,
    key: &str,
    left_center: egui::Pos2,
    (on_light, weight): (bool, TextWeight),
) -> Rect {
    let palette = theme::palette(ui.ctx());
    let (ink, edge, drawn) = if on_light {
        (palette.on_inverse_faint, palette.inverse_edge, weight.lighter())
    } else {
        (palette.text_secondary, palette.edge, weight)
    };
    let size = vec2(key_hint_width(ui, key, weight), tokens::KEY_HINT_HEIGHT + 2.0);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - size.y / 2.0), size);
    let stroke = Stroke::new(1.0, edge);
    ui.painter().rect_stroke(rect, tokens::RADIUS_TILE, stroke, StrokeKind::Inside);
    key_face::paint(ui, key, &key_font(drawn), ink, rect.center());
    rect
}

/// A key hint on its own in regular words, read as the key's name.
pub fn key_hint(ui: &mut Ui, key: &str) -> Response {
    let size = vec2(key_hint_width(ui, key, TextWeight::Regular), tokens::KEY_HINT_HEIGHT + 2.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, keys::said(key)));
    if ui.is_rect_visible(rect) {
        let left_center = pos2(rect.left(), rect.center().y);
        paint_key_hint(ui, key, left_center, (false, TextWeight::Regular));
    }
    response
}

/// A small label with a dot in `tone` before it.
pub fn badge(ui: &mut Ui, label: &str, tone: Tone) -> Response {
    let palette = theme::palette(ui.ctx());
    let galley = text::line(ui, label, TypeRole::Small.font(), palette.text_primary, f32::INFINITY);
    let size = vec2(BADGE_PADDING + DOT + DOT_GAP + galley.size().x + BADGE_PADDING, BADGE_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, tokens::RADIUS_PILL, palette.raise);
        let dot = pos2(rect.left() + BADGE_PADDING + DOT / 2.0, rect.center().y);
        ui.painter().circle_filled(dot, DOT / 2.0, tone.color(&palette));
        let at = pos2(dot.x + DOT / 2.0 + DOT_GAP, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_primary);
    }
    response
}

/// A word on its own ("Ranked", "Victory"): the badge's pill, with an icon in the tone's colour in
/// place of the dot when it has one, and neither while the tone is neutral.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Word<'a> {
    pub text: &'a str,
    pub icon: Option<icons::Icon>,
    pub tone: Tone,
}

impl Word<'_> {
    /// The width of the mark before the words, with its gap.
    fn mark(&self) -> f32 {
        match (self.icon, self.tone) {
            (Some(_), _) if self.text.is_empty() => tokens::ICON_SMALL,
            (Some(_), _) => tokens::ICON_SMALL + tokens::SPACE_XS,
            (None, Tone::Neutral) => 0.0,
            (None, _) => DOT + DOT_GAP,
        }
    }

    fn galley(&self, ui: &Ui, room: f32) -> std::sync::Arc<egui::Galley> {
        let ink = theme::palette(ui.ctx()).text_primary;
        text::line(ui, self.text, TypeRole::Chip.font(), ink, room)
    }

    /// The size [`Self::show`] takes where there is room.
    pub fn size(&self, ui: &Ui) -> egui::Vec2 {
        let words = self.galley(ui, f32::INFINITY).size().x;
        vec2((2.0 * BADGE_PADDING + self.mark() + words).ceil(), BADGE_HEIGHT)
    }

    /// Draws it, its words cut to the room `ui` has.
    pub fn show(&self, ui: &mut Ui) -> Response {
        let size = self.size(ui);
        let size = vec2(size.x.min(ui.available_width()), size.y);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, self.text));
        let galley = self.galley(ui, size.x - 2.0 * BADGE_PADDING - self.mark());
        let is_cut = galley.elided;
        if ui.is_rect_visible(rect) {
            let palette = theme::palette(ui.ctx());
            ui.painter().rect_filled(rect, tokens::RADIUS_PILL, palette.raise);
            let left = rect.left() + BADGE_PADDING;
            let mark = pos2(left, rect.center().y);
            if let Some(icon) = self.icon {
                let size = tokens::ICON_SMALL;
                let center = mark + vec2(size / 2.0, 0.0);
                crate::glyph::paint(ui, icon, center, size, self.tone.color(&palette));
            } else if self.tone != Tone::Neutral {
                let center = mark + vec2(DOT / 2.0, 0.0);
                ui.painter().circle_filled(center, DOT / 2.0, self.tone.color(&palette));
            }
            let at = pos2(left + self.mark(), rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, palette.text_primary);
        }
        if is_cut { response.on_hover_text(self.text) } else { response }
    }
}

/// A count in a light pill ("3", "99+"); `name` says what it counts, for screen readers
/// ("3 new clips").
pub fn count_badge(ui: &mut Ui, count: usize, name: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let shown = count_text(count);
    let galley =
        text::line(ui, &shown, TypeRole::Section.font(), palette.on_inverse, f32::INFINITY);
    let size = vec2((galley.size().x + BADGE_PADDING).max(BADGE_HEIGHT), BADGE_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{count} {name}")));
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, tokens::RADIUS_PILL, palette.inverse);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, palette.on_inverse);
    }
    response
}

fn count_text(count: usize) -> String {
    if count > COUNT_CAP { format!("{COUNT_CAP}+") } else { count.to_string() }
}

/// `value` (a path, a file name) in a chip at most `max_width` wide that copies it on a click;
/// a check replaces the copy icon for [`COPIED_FOR`] seconds. `label` names the value ("Path").
pub fn copy_chip(ui: &mut Ui, label: &str, value: &str, max_width: f32) -> Response {
    let palette = theme::palette(ui.ctx());
    let id = ui.make_persistent_id(("copy chip", label));
    let now = ui.input(|input| input.time);
    let copied_at = ui.data(|data| data.get_temp::<f64>(id));
    let left = copied_at.map(|at| COPIED_FOR - (now - at)).filter(|left| *left > 0.0);
    let text_room = (max_width - 2.0 * CHIP_PADDING - icons::SIZE - DOT_GAP).max(0.0);
    let galley = text::line(ui, value, TypeRole::Small.font(), palette.text_secondary, text_room);
    let size = vec2(
        2.0 * CHIP_PADDING + icons::SIZE + DOT_GAP + galley.size().x,
        tokens::CONTROL_HEIGHT_SMALL,
    );
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        ui.ctx().copy_text(value.to_owned());
        ui.data_mut(|data| data.insert_temp(id, now));
        ui.ctx().request_repaint_after_secs(narrow(COPIED_FOR));
    } else if let Some(left) = left {
        ui.ctx().request_repaint_after_secs(narrow(left));
    } else if copied_at.is_some() {
        ui.data_mut(|data| data.remove::<f64>(id));
    }
    let is_copied = response.clicked() || left.is_some();
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(
            Role::Button,
            response.enabled(),
            t!("chip.copy", what = inside(label)),
        );
        info.current_text_value = Some(value.to_owned());
        info
    });
    if ui.is_rect_visible(rect) {
        let fill = row::state_fill(ui, &response, palette.field);
        ui.painter().rect(
            rect,
            tokens::RADIUS_LARGE,
            fill,
            Stroke::new(1.0, palette.line_strong),
            StrokeKind::Inside,
        );
        let slot = Rect::from_center_size(
            pos2(rect.left() + CHIP_PADDING + icons::SIZE / 2.0, rect.center().y),
            vec2(icons::SIZE, icons::SIZE),
        );
        let (icon, color) = if is_copied {
            (icons::CHECK, palette.success)
        } else {
            (icons::COPY, palette.text_secondary)
        };
        crate::glyph::paint(ui, icon, slot.center(), icons::SIZE, color);
        let is_cut = galley.elided;
        let at = pos2(slot.right() + DOT_GAP, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, palette.text_secondary);
        if is_cut {
            response = response.on_hover_text(value);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::accesskit::Toggled;
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::{Tone, badge, copy_chip, count_badge, filter_chip};

    #[test]
    fn a_chip_keeps_its_size_when_it_turns_on_and_the_copy_chip_copies() {
        let is_on = Rc::new(Cell::new(false));
        let shared = is_on.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(500.0, 160.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let mut on = shared.get();
                filter_chip(ui, "Headshots", &mut on);
                shared.set(on);
                badge(ui, "Recording", Tone::Error);
                count_badge(ui, 3, "new clips");
                copy_chip(
                    ui,
                    "Path",
                    r"D:\Clips\Counter-Strike 2\2026-11-06 21-14-03 clutch.mp4",
                    240.0,
                );
            });
        harness.run();
        let before = harness.get_by_label("Headshots").rect();
        harness.get_by_label("Headshots").click();
        harness.run();
        assert!(is_on.get());
        assert_eq!(harness.get_by_label("Headshots").rect(), before, "same size on and off");
        assert_eq!(
            harness.get_by_label("Headshots").accesskit_node().toggled(),
            Some(Toggled::True),
            "a pressed toggle button"
        );
        assert!(harness.query_by_label("3 new clips").is_some());
        harness.get_by_label("Copy path").click();
        // One frame, so its output still holds the copy command.
        harness.step();
        let copied = harness.output().platform_output.commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text.ends_with("clutch.mp4")));
        assert!(copied, "the click copies the whole value");
        let found = ui_theme::test_support::clip_check::untold_elisions(&mut harness);
        assert!(found.is_empty(), "{found:#?}");
    }
}
