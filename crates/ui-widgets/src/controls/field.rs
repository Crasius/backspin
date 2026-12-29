//! Text fields:
//!
//! - [`text_field`] (`.fld`, the clip's Name): 40 high (36 where the viewer's column shrinks it),
//!   the field fill with the 1 px inset edge, 12 beside the 14 px words, the placeholder in the
//!   secondary colour; while it has the focus the edge becomes the 2 px accent ring, with the
//!   pointer or the keyboard alike. The width the caller asks for is the least: a field grows to
//!   show its placeholder whole, up to the room its row leaves (a region hint "us-west-004 (from
//!   the bucket's endpoint)" was cut at 300 px).
//! - [`secret_field`]: the same field showing dots, for a key. Copy and Cut work on it as on any
//!   field: egui's masked editor gives nothing to the clipboard, so the field copies the selection
//!   itself.
//! - [`text_area`]: the same field with several lines.
//! - [`search_field`]: the library head's search (300 by 34 on the control fill, a 15 px magnifier,
//!   13 px words) and Settings' sidebar search (34 high on the panel fill with the 1 px edge, the
//!   magnifier as a 4 px glyph, the words 12 after the edge). Both show the placeholder in the dim
//!   text colour (`text_faint`, a `#757575` placeholder lifted to 4.5:1).
//!
//! The words are egui's own single-line editor without its frame, so the caret, selection and
//! clipboard behave as everywhere else; the field paints the frame around it and names it for
//! screen readers. The accent ring is the field's focus ring (`focus::drew_own_ring`).

use egui::{
    Align, Color32, FontId, Id, Layout, Rect, Response, Stroke, StrokeKind, TextEdit, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

/// The room before the words, and between the magnifier and them (`gap: 8`).
const PAD: f32 = tokens::SPACE_M;
const ICON_GAP: f32 = tokens::SPACE_S;

/// Where a search field sits (module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchLook {
    /// The library head: the control fill, no edge.
    Header,
    /// Settings' sidebar: the panel fill with the 1 px edge.
    Sidebar,
}

/// The field editing `text` at `size` (40 high, or what a narrow column leaves it: the viewer's
/// Name field is 36), showing `hint` while empty; `name` is its accessible name ("Clip name"). The
/// editor's response.
pub fn text_field(
    ui: &mut Ui,
    text: &mut String,
    (hint, name): (&str, &str),
    size: Vec2,
) -> Response {
    field(ui, text, (hint, name), size, false)
}

/// [`text_field`] that shows dots for what it holds: a key the user types (an add-on's secret key).
/// The words stay in `text` as typed; nothing here keeps or logs them.
pub fn secret_field(
    ui: &mut Ui,
    text: &mut String,
    (hint, name): (&str, &str),
    size: Vec2,
) -> Response {
    field(ui, text, (hint, name), size, true)
}

/// An editable heading. Leave the field ground off until focus so long clip names have
/// the whole header. The editor still owns its selection and keyboard focus.
pub fn title_field(ui: &mut Ui, text: &mut String, name: &str, size: Vec2) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let id = ui.make_persistent_id(("title field", name));
    let hint = (name, palette.text_secondary);
    let response = editor(ui, (id, rect), text, hint, (TypeRole::Title.font(), false));
    if response.has_focus() {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            egui::Stroke::new(tokens::RING_WIDTH, palette.accent),
        );
        crate::focus::drew_own_ring(ui.ctx(), id);
    }
    name_it(ui, &response, name);
    response.on_hover_text(format!("{text} (F2)"))
}

fn field(
    ui: &mut Ui,
    text: &mut String,
    (hint, name): (&str, &str),
    size: Vec2,
    masked: bool,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let size = vec2(fitted_width(ui, hint, size.x), size.y);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let id = ui.make_persistent_id(("text field", name));
    let has_focus = ui.memory(|memory| memory.has_focus(id));
    ui.painter().rect(
        rect,
        tokens::RADIUS_CONTROL,
        palette.field,
        frame_edge(has_focus, palette.line_strong, palette.accent),
        StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(PAD, 0.0));
    // The field fill takes the secondary colour: the dim text reads below 4.5:1 on it.
    let hint = (hint, palette.text_secondary);
    // Read before the editor runs: a Cut takes the selection out of `text`.
    let copied = (masked && has_focus).then(|| masked_copy(ui, id, text)).flatten();
    let response = editor(ui, (id, inner), text, hint, (TypeRole::Field.font(), masked));
    if let Some(copied) = copied {
        ui.ctx().copy_text(copied);
    }
    if response.has_focus() {
        crate::focus::drew_own_ring(ui.ctx(), response.id);
    }
    name_it(ui, &response, name);
    response
}

/// [`text_field`] with an icon before its words: a magnifier for a search in a view.
pub fn icon_field(
    ui: &mut Ui,
    text: &mut String,
    (hint, name): (&str, &str),
    (icon, size): (icons::Icon, Vec2),
) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let id = ui.make_persistent_id(("icon field", name));
    let has_focus = ui.memory(|memory| memory.has_focus(id));
    let edge = frame_edge(has_focus, palette.line_strong, palette.accent);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, palette.field, edge, StrokeKind::Inside);
    let center = pos2(rect.left() + PAD + tokens::ICON_INLINE / 2.0, rect.center().y);
    crate::glyph::paint(ui, icon, center, tokens::ICON_INLINE, palette.text_secondary);
    let left = center.x + tokens::ICON_INLINE / 2.0 + ICON_GAP;
    let inner = Rect::from_min_max(pos2(left, rect.top()), rect.max - vec2(PAD, 0.0));
    let hint = (hint, palette.text_secondary);
    let response = editor(ui, (id, inner), text, hint, (TypeRole::Field.font(), false));
    if response.has_focus() {
        crate::focus::drew_own_ring(ui.ctx(), response.id);
    }
    name_it(ui, &response, name);
    response
}

/// A field of several lines, `size` large: the words wrap at its width and scroll with the caret;
/// Enter starts a new line. The editor's response.
pub fn text_area(
    ui: &mut Ui,
    text: &mut String,
    (hint, name): (&str, &str),
    size: Vec2,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let id = ui.make_persistent_id(("text area", name));
    let has_focus = ui.memory(|memory| memory.has_focus(id));
    let edge = frame_edge(has_focus, palette.line_strong, palette.accent);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, palette.field, edge, StrokeKind::Inside);
    let inner = rect.shrink2(vec2(PAD, tokens::SPACE_S));
    // Its words start at the top, whatever way the row it stands in is laid out.
    let builder = UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min));
    let mut inside = ui.new_child(builder);
    let response = {
        let ui = &mut inside;
        ui.visuals_mut().weak_text_color = Some(palette.text_secondary);
        let area = egui::ScrollArea::vertical().id_salt(id).auto_shrink(false);
        area.show(ui, |ui| {
            let font = TypeRole::Field.font();
            // As many lines as fit: the words start at its top.
            let line = ui.ctx().fonts_mut(|fonts| fonts.row_height(&font));
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few lines"
            )]
            let rows = (inner.height() / line).round().max(1.0) as usize;
            ui.add(
                TextEdit::multiline(text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .font(font.clone())
                    .text_color(palette.text_primary)
                    .hint_text(egui::RichText::new(hint).font(font))
                    .desired_width(ui.available_width())
                    .desired_rows(rows),
            )
        })
        .inner
    };
    if response.has_focus() {
        crate::focus::drew_own_ring(ui.ctx(), response.id);
    }
    name_it(ui, &response, name);
    response
}

/// The width of a field asked to be `width` wide (module doc): wide enough to show `hint` whole,
/// within the room `ui` has left less what a row's label keeps beside it
/// ([`tokens::ROW_LABEL_KEEP`]). The value the user types scrolls inside the field instead: it
/// changes with every key, and a field that grew with it would move its row.
fn fitted_width(ui: &Ui, hint: &str, width: f32) -> f32 {
    if hint.is_empty() {
        return width;
    }
    let ink = theme::palette(ui.ctx()).text_secondary;
    let words = ui_theme::text::line(ui, hint, TypeRole::Field.font(), ink, f32::INFINITY).size().x;
    // One pixel more than the words: egui's editor wraps a line that fills its width exactly.
    let needed = (words + 2.0 * PAD + 1.0).ceil();
    width.max(needed.min(ui.available_width() - tokens::ROW_LABEL_KEEP))
}

/// [`text_field`] in a settings row: [`tokens::ROW_FIELD_WIDTH`] at most, giving way so the row's
/// label keeps [`tokens::ROW_LABEL_KEEP`].
pub fn row_text_field(ui: &mut Ui, text: &mut String, (hint, name): (&str, &str)) -> Response {
    let size = row_size(ui);
    field(ui, text, (hint, name), size, false)
}

/// [`secret_field`] in a settings row, sized as [`row_text_field`].
pub fn row_secret_field(ui: &mut Ui, text: &mut String, (hint, name): (&str, &str)) -> Response {
    let size = row_size(ui);
    field(ui, text, (hint, name), size, true)
}

/// The size of a text field in a settings row: [`tokens::ROW_FIELD_WIDTH`] at most, less when the
/// row's label would keep less than [`tokens::ROW_LABEL_KEEP`] beside it, never under a stepper's
/// width; [`tokens::ROW_CONTROL`] high.
fn row_size(ui: &Ui) -> Vec2 {
    let room = ui.available_width() - tokens::ROW_LABEL_KEEP;
    let width = tokens::ROW_FIELD_WIDTH.min(room).max(tokens::ROW_STEPPER_WIDTH);
    vec2(width, tokens::ROW_CONTROL)
}

/// An add-on can receive a selection and Copy or Cut in one pass. Apply the selection
/// events up to the command with egui's cursor rules. Only dots enter the font cache.
fn masked_copy(ui: &Ui, id: Id, text: &str) -> Option<String> {
    let command = ui.input(|input| {
        input.events.iter().position(|event| matches!(event, egui::Event::Copy | egui::Event::Cut))
    })?;
    let dots =
        std::iter::repeat_n(egui::epaint::text::PASSWORD_REPLACEMENT_CHAR, text.chars().count());
    let galley =
        ui.painter().layout_no_wrap(dots.collect(), TypeRole::Field.font(), Color32::WHITE);
    let mut range = egui::text_edit::TextEditState::load(ui.ctx(), id)?.cursor.range(&galley)?;
    let os = ui.ctx().os();
    ui.input(|input| {
        for event in input.events.iter().take(command) {
            range.on_event(os, event, &galley, id);
        }
    });
    (!range.is_empty()).then(|| range.slice_str(text).to_owned())
}

/// The narrowest [`search_field`] that shows its `hint` whole.
pub fn search_width(ui: &Ui, hint: &str) -> f32 {
    let words = crate::elide::width(ui, hint, TypeRole::Body.font()).ceil();
    2.0 * PAD + tokens::ICON_INLINE + ICON_GAP + words
}

/// A search field `width` wide in `look` editing `query`, showing `hint` while empty.
pub fn search_field(
    ui: &mut Ui,
    query: &mut String,
    (hint, look): (&str, SearchLook),
    width: f32,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, tokens::HEAD_CONTROL), egui::Sense::hover());
    let id = ui.make_persistent_id(("search field", hint));
    let (fill, edge, icon_size, pad) = match look {
        SearchLook::Header => (palette.control, Stroke::NONE, tokens::ICON_INLINE, PAD),
        SearchLook::Sidebar => {
            (palette.panel, Stroke::new(1.0, palette.line), tokens::ICON_INLINE, PAD)
        }
    };
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
    let icon_ink = match look {
        SearchLook::Header => palette.text_secondary,
        SearchLook::Sidebar => palette.text_faint,
    };
    let center = pos2(rect.left() + pad + icon_size / 2.0, rect.center().y);
    crate::glyph::paint(ui, icons::MAGNIFYING_GLASS, center, icon_size, icon_ink);
    let inner = Rect::from_min_max(
        pos2(center.x + icon_size / 2.0 + ICON_GAP, rect.top()),
        pos2(rect.right() - pad, rect.bottom()),
    );
    // Both searches sit on a surface that carries the dim text at 4.5:1 (control, panel).
    let shown = (hint, palette.text_faint);
    let response = editor(ui, (id, inner), query, shown, (TypeRole::Body.font(), false));
    if response.has_focus() {
        let ring = Stroke::new(tokens::RING_WIDTH, palette.accent);
        ui.painter().rect_stroke(rect, tokens::RADIUS_CONTROL, ring, StrokeKind::Inside);
        crate::focus::drew_own_ring(ui.ctx(), response.id);
    }
    name_it(ui, &response, hint);
    response
}

/// The 1 px edge at rest, the 2 px accent ring while focused.
fn frame_edge(has_focus: bool, rest: Color32, accent: Color32) -> Stroke {
    if has_focus { Stroke::new(tokens::RING_WIDTH, accent) } else { Stroke::new(1.0, rest) }
}

/// egui's frameless single-line editor in `rect` (centred on its height), under `id`, showing
/// `hint` in its colour while empty; `masked` shows dots for the words.
fn editor(
    ui: &mut Ui,
    (id, rect): (Id, Rect),
    text: &mut String,
    (hint, hint_ink): (&str, Color32),
    (font, masked): (FontId, bool),
) -> Response {
    let palette = theme::palette(ui.ctx());
    let line = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let slot = Rect::from_center_size(rect.center(), vec2(rect.width(), line));
    crate::within(ui, slot, |ui| {
        // egui paints a hint in the style's weak text colour whatever colour the hint carries.
        ui.visuals_mut().weak_text_color = Some(hint_ink);
        let hint = egui::RichText::new(hint).font(font.clone());
        ui.add(
            TextEdit::singleline(text)
                .id(id)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(font)
                .text_color(palette.text_primary)
                .hint_text(hint)
                .password(masked)
                .desired_width(rect.width()),
        )
    })
}

/// Screen readers hear the field by `name`, not by its placeholder.
fn name_it(ui: &Ui, response: &Response, name: &str) {
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(name));
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use egui::epaint::Shape;
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::{self, tokens};

    use super::{SearchLook, search_field, secret_field, text_field};

    #[test]
    fn typing_lands_in_the_field_and_the_focused_field_rings_in_the_accent() {
        let state = Rc::new(RefCell::new((String::from("Triple on B site"), String::new())));
        let shared = state.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 160.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let (name, query) = &mut *shared.borrow_mut();
                text_field(ui, name, ("Name", "Clip name"), vec2(320.0, 36.0));
                search_field(ui, query, ("Search clips or tags", SearchLook::Header), 300.0);
            });
        harness.run();
        let words = harness.get_by_label("Clip name").rect();
        assert!(words.height() < 36.0, "inside the 36 px frame: {words:?}");
        let frame = harness.output().shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Rect(rect) if rect.fill == theme::DARK.field => Some(rect.rect),
            _ => None,
        });
        assert_eq!(frame.map(|rect| rect.size()), Some(vec2(320.0, 36.0)), "the field's size");
        let faint = theme::DARK.text_faint;
        let placeholder = harness.output().shapes.iter().any(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == "Search clips or tags" => {
                let section = text.galley.job.sections[0].format.color;
                section == faint || text.override_text_color == Some(faint)
            }
            _ => false,
        });
        assert!(placeholder, "the placeholder in the dim text");
        harness.get_by_label("Search clips or tags").click();
        harness.run();
        harness.get_by_label("Search clips or tags").type_text("mirage");
        harness.run();
        assert_eq!(state.borrow().1, "mirage");
        let ringed = harness.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect)
                if rect.stroke.color == theme::DARK.accent && rect.stroke.width == tokens::RING_WIDTH)
        });
        assert!(ringed, "the focused search shows the 2 px accent ring");
    }

    /// Regression: Cloud storage's Region field cut its hint at 300 px.
    #[test]
    fn a_field_grows_to_show_its_placeholder_whole_within_its_room() {
        let hint = "us-west-004 (from the bucket's endpoint)";
        let frame_at = |room: f32| {
            let mut harness = Harness::builder()
                .with_size(vec2(room, 80.0))
                .with_context_setup(|ctx| {
                    ui_theme::test_support::install(ctx);
                    crate::install(ctx);
                })
                .build_ui(move |ui| {
                    text_field(ui, &mut String::new(), (hint, "Region"), vec2(300.0, 32.0));
                });
            harness.run();
            let whole = harness.output().shapes.iter().any(|clipped| {
                matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == hint
                    && text.galley.rows.len() == 1 && !text.galley.elided)
            });
            let frame = harness.output().shapes.iter().find_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) if rect.fill == theme::DARK.field => Some(rect.rect),
                _ => None,
            });
            (whole, frame.map_or(0.0, |rect| rect.width()))
        };
        let (whole, width) = frame_at(900.0);
        assert!(whole && width > 300.0, "grown to show the hint: {width}");
        let (_, width) = frame_at(320.0);
        assert!(width <= 320.0, "never wider than its room: {width}");
    }

    /// Copy and Cut work on a masked key field; egui's masked editor alone gives the clipboard
    /// nothing.
    #[test]
    fn copy_and_cut_give_a_masked_fields_selection_to_the_clipboard() {
        let key = Rc::new(RefCell::new(String::new()));
        let shared = key.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                secret_field(
                    ui,
                    &mut shared.borrow_mut(),
                    ("The key", "Secret key"),
                    vec2(320.0, 36.0),
                );
            });
        harness.run();
        harness.get_by_label("Secret key").click();
        harness.run();
        let copied = |harness: &mut Harness<'_>, event: egui::Event, together: bool| {
            // An add-on can receive several frames of input in one pass. The harness
            // normally gives each queued event a frame of its own.
            if together {
                harness.input_mut().events.push(egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                });
            } else {
                harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
                harness.run();
            }
            harness.input_mut().events.push(event);
            harness.step();
            harness.output().platform_output.commands.iter().find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
        };
        for together in [false, true] {
            harness.get_by_label("Secret key").type_text("K005-secret");
            harness.run();
            let expected = Some("K005-secret".to_owned());
            assert_eq!(
                copied(&mut harness, egui::Event::Copy, together),
                expected,
                "together={together}"
            );
            assert_eq!(*key.borrow(), "K005-secret", "a copy leaves the key");
            harness.key_press(egui::Key::ArrowRight);
            harness.run();
            assert_eq!(
                copied(&mut harness, egui::Event::Cut, together),
                expected,
                "together={together}"
            );
            harness.run();
            assert_eq!(*key.borrow(), "", "a cut takes it out");
        }
    }
}
