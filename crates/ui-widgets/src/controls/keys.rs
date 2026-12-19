//! Hotkeys on screen: [`key_capture`] is the settings field that takes a new binding, [`fixed_cap`]
//! a key the app fixes (the viewer's and Trim's keys: "Space", "Left Right"), and [`key_cap`] a
//! binding shown the same way (`bsp_model::settings::Hotkey::cap_label`, "Ctrl + Shift + F8",
//! "Mouse 4"). Every cap shows its words through [`super::key_face`], which draws the arrow keys as
//! arrow icons.
//!
//! Both are `.key`: 32 high, at least 64 wide and as wide as their whole label with 12 beside it,
//! never cut (the row around them gives way), the key in 13/600 with proportional figures ("F8":
//! the `font` shorthand of `.key` resets the page's tabular figures). The capture field sits on the
//! field fill with the 1 px inset edge and a 2 px dark foot; a fixed cap has no fill, only the
//! edge, and its words in the tint colour. While the field listens it says "Press a key…" inside
//! the accent ring.
//!
//! A click (or Space and Enter while focused) starts listening, and the next
//! key with its modifiers, or a middle or side mouse button, becomes the binding; Escape cancels,
//! Backspace or Delete alone clears the binding. While it listens it takes the keys before
//! anything else sees them, so pressing Space binds Space instead of playing a clip; the app's
//! own shortcuts (Alt+Left, Ctrl+1, zoom, Mouse 4 and 5 as Back and Forward) stand down through
//! [`ui_theme::surfaces::capture_listens`], which the listening field marks every pass. Only the
//! window's own key events are read: the recorder registers the global hotkey (rule
//! `anticheat`, no hooks).

use std::borrow::Cow;

use bsp_model::settings::{Hotkey, HotkeyInput, Modifiers, MouseButton};
use egui::accesskit::Role;
use egui::{
    Color32, Event, EventFilter, FontId, Id, Key, PointerButton, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::keys::virtual_key;
use ui_theme::pointer;
use ui_theme::surfaces;
use ui_theme::theme::palette::mix;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, fonts};

use crate::controls::key_face;

/// A cap's padding and least width (`.key`).
const FIELD_PADDING: f32 = tokens::SPACE_M;
const FIELD_MIN_WIDTH: f32 = 64.0;
/// The capture field's dark foot (`.key`: `inset 0 -2px 0 #0e0e10`).
const DEPTH: f32 = 2.0;
const LISTENING: &str = "Press a key…";
const UNSET: &str = "Not set";
const CHANGE_TIP: &str = "Click, then press the new key";

/// `hotkey` as a fixed cap.
pub fn key_cap(ui: &mut Ui, hotkey: Hotkey) -> Response {
    fixed_cap(ui, &hotkey.cap_label())
}

/// A key the app fixes (module doc): the edge alone, its words in the tint colour; read as the
/// key's name.
pub fn fixed_cap(ui: &mut Ui, key: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let width = (key_face::width(ui, key, &cap_font()) + 2.0 * FIELD_PADDING).max(FIELD_MIN_WIDTH);
    let (rect, response) = ui.allocate_exact_size(vec2(width, tokens::ROW_CONTROL), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, key));
    if ui.is_rect_visible(rect) {
        let edge = Stroke::new(1.0, palette.line_strong);
        ui.painter().rect_stroke(rect, tokens::RADIUS_CONTROL, edge, StrokeKind::Inside);
        key_face::paint(ui, key, &cap_font(), palette.text_tint, rect.center());
    }
    response
}

/// A cap's words (module doc).
fn cap_font() -> FontId {
    let role = TypeRole::Group;
    FontId::new(role.size(), fonts::proportional_figures(role.weight()))
}

/// The capture field's cap in `rect`: its `face`, the dark foot and the 1 px inset edge.
fn paint_cap(ui: &Ui, rect: Rect, face: Color32, palette: &Palette) {
    let painter = ui.painter();
    painter.rect_filled(rect, tokens::RADIUS_CONTROL, palette.deep);
    let top = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - DEPTH));
    painter.rect_filled(top, tokens::RADIUS_CONTROL, face);
    let edge = Stroke::new(1.0, palette.line_strong);
    painter.rect_stroke(rect, tokens::RADIUS_CONTROL, edge, StrokeKind::Inside);
}

/// What a [`key_capture`] did this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capture {
    /// Nothing changed.
    Unchanged,
    /// The user set a new binding or cleared it (`None`); the caller saves it.
    Changed(Option<Hotkey>),
}

/// The settings field of one hotkey: shows `binding` (or "Not set") and takes a new one.
/// `name` is the action it triggers ("Save clip").
pub fn key_capture(ui: &mut Ui, binding: Option<Hotkey>, name: &str) -> (Response, Capture) {
    let palette = theme::palette(ui.ctx());
    let id = ui.make_persistent_id(("key capture", name));
    let was_listening = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    let mut is_listening = was_listening;
    // Sized by what it says as the pass starts; a pass that changes that asks for one more. A key
    // cap never cuts its label: it takes its full width whatever room it was given, and the row
    // around it gives way (its text wraps, or the cap moves under it).
    let width = key_face::width(ui, &shown_text(is_listening, binding), &cap_font());
    let width = (width + 2.0 * FIELD_PADDING).max(FIELD_MIN_WIDTH);
    let size = vec2(width, tokens::ROW_CONTROL);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let mut capture = Capture::Unchanged;
    if is_listening {
        // Tab, the arrows and Escape are keys to bind (or cancel), not focus moves.
        let filter =
            EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
        match listen(ui) {
            Heard::Nothing => {}
            Heard::Cancel => is_listening = false,
            Heard::Binding(heard) => {
                capture = Capture::Changed(heard);
                is_listening = false;
            }
        }
        // As a popup: a press elsewhere, on the window's frame, or a lost focus ends it.
        if pointer::closes_popup(ui.ctx(), rect, None) {
            is_listening = false;
        }
    } else if response.clicked() {
        is_listening = true;
        response.request_focus();
    }
    ui.data_mut(|data| data.insert_temp(id, is_listening));
    if is_listening {
        // The app's own navigation and zoom keys stand down while any field listens.
        surfaces::mark_capturing(ui, rect);
    }
    let shown = match capture {
        Capture::Changed(heard) => heard,
        Capture::Unchanged => binding,
    };
    if is_listening != was_listening || shown != binding {
        ui.ctx().request_repaint();
    }
    let text = shown_text(is_listening, shown);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, response.enabled(), name);
        info.current_text_value = Some(text.clone().into_owned());
        info
    });
    if ui.is_rect_visible(rect) {
        let hover = crate::layout::row::hover_amount(ui, &response);
        paint_cap(ui, rect, mix(palette.field, palette.raise, hover), &palette);
        let color = if shown.is_some() && !is_listening {
            palette.text_primary
        } else {
            palette.text_secondary
        };
        // Centred on the whole cap: the foot is an inset shadow that takes no room.
        key_face::paint(ui, &text, &cap_font(), color, rect.center());
        ring(ui, &response, rect, is_listening);
    }
    (response.on_hover_text(CHANGE_TIP), capture)
}

/// What the field says: the binding's label, or a fixed text while it listens or has none.
fn shown_text(is_listening: bool, binding: Option<Hotkey>) -> Cow<'static, str> {
    match (is_listening, binding) {
        (true, _) => Cow::Borrowed(LISTENING),
        (false, Some(hotkey)) => Cow::Owned(hotkey.cap_label()),
        (false, None) => Cow::Borrowed(UNSET),
    }
}

/// The accent ring around the cap while it listens or shows the keyboard focus, with the cap's
/// own corners.
fn ring(ui: &Ui, response: &Response, rect: Rect, is_listening: bool) {
    let has_ring = response.has_focus() && crate::focus::is_visible(ui.ctx());
    if !is_listening && !has_ring {
        return;
    }
    let stroke = Stroke::new(tokens::FOCUS_WIDTH, theme::palette(ui.ctx()).accent);
    let around = rect.expand(tokens::FOCUS_GAP);
    ui.painter().rect_stroke(around, tokens::RADIUS_CONTROL + 2, stroke, StrokeKind::Outside);
    if response.has_focus() {
        crate::focus::drew_own_ring(ui.ctx(), response.id);
    }
}

enum Heard {
    Nothing,
    Cancel,
    Binding(Option<Hotkey>),
}

/// Takes this frame's key and button presses away from everything else and reads the first.
fn listen(ui: &Ui) -> Heard {
    ui.input_mut(|input| {
        let events = std::mem::take(&mut input.events);
        let mut heard = Heard::Nothing;
        for event in events {
            if !matches!(heard, Heard::Nothing) {
                continue;
            }
            heard = match event {
                Event::Key { key: Key::Escape, pressed: true, modifiers, .. }
                    if modifiers.is_none() =>
                {
                    Heard::Cancel
                }
                Event::Key {
                    key: Key::Backspace | Key::Delete, pressed: true, modifiers, ..
                } if modifiers.is_none() => Heard::Binding(None),
                Event::Key { key, pressed: true, modifiers, .. } => virtual_key(key)
                    .map_or(Heard::Nothing, |vk| {
                        Heard::Binding(Some(Hotkey::key(modifiers_of(modifiers), vk)))
                    }),
                Event::PointerButton { button, pressed: true, modifiers, .. } => mouse(button)
                    .map_or(Heard::Nothing, |button| {
                        Heard::Binding(Some(Hotkey {
                            modifiers: modifiers_of(modifiers),
                            input: HotkeyInput::Mouse(button),
                        }))
                    }),
                _ => Heard::Nothing,
            };
        }
        heard
    })
}

fn mouse(button: PointerButton) -> Option<MouseButton> {
    match button {
        PointerButton::Middle => Some(MouseButton::Middle),
        PointerButton::Extra1 => Some(MouseButton::X1),
        PointerButton::Extra2 => Some(MouseButton::X2),
        PointerButton::Primary | PointerButton::Secondary => None,
    }
}

/// egui's modifiers as a binding's; egui does not report the Windows key.
pub fn modifiers_of(modifiers: egui::Modifiers) -> Modifiers {
    [
        (modifiers.ctrl, Modifiers::CTRL),
        (modifiers.alt, Modifiers::ALT),
        (modifiers.shift, Modifiers::SHIFT),
    ]
    .into_iter()
    .filter(|(is_down, _)| *is_down)
    .fold(Modifiers::NONE, |all, (_, bit)| all.union(bit))
}

/// Whether the capture field of `name` is listening, for tests and for views that pause their
/// own shortcuts meanwhile.
pub fn is_listening(ui: &Ui, name: &str) -> bool {
    let id: Id = ui.make_persistent_id(("key capture", name));
    ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use bsp_model::settings::{Hotkey, Modifiers as Bits};
    use egui::epaint::Shape;
    use egui::{Color32, Key, Modifiers, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::{self, tokens};

    use super::{Capture, fixed_cap, key_cap, key_capture};

    #[test]
    fn the_next_key_with_its_modifiers_becomes_the_binding() {
        let binding = Rc::new(Cell::new(Some(Hotkey::key(Bits::NONE, 0x77))));
        let shared = binding.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 100.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                if let Some(hotkey) = shared.get() {
                    key_cap(ui, hotkey);
                }
                fixed_cap(ui, "Space");
                let (_, capture) = key_capture(ui, shared.get(), "Save clip");
                if let Capture::Changed(heard) = capture {
                    shared.set(heard);
                }
            });
        harness.run();
        assert!(harness.query_by_label("F8").is_some(), "the key cap shows the binding");
        let space = harness.get_by_label("Space").rect();
        assert_eq!(space.height(), tokens::ROW_CONTROL, "a fixed cap is a .key");
        assert!(space.width() >= 64.0, "at least 64 wide: {space:?}");
        harness.get_by_label("Save clip").click();
        harness.run();
        harness.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::S);
        harness.run();
        assert_eq!(binding.get(), Some(Hotkey::key(Bits::CTRL.union(Bits::SHIFT), 0x53)));
        assert!(harness.query_by_label("Ctrl + Shift + S").is_some(), "the spaced plus");
        harness.get_by_label("Save clip").click();
        harness.run();
        harness.key_press(Key::Backspace);
        harness.run();
        assert_eq!(binding.get(), None, "Backspace clears the binding");
    }

    #[test]
    fn the_capture_field_is_a_key_cap_that_rings_while_it_listens() {
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 100.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                let _field = key_capture(ui, Some(Hotkey::key(Bits::NONE, 0x77)), "Save clip");
            });
        harness.run();
        let cap = harness.get_by_label("Save clip").rect();
        assert_eq!(cap.height(), tokens::ROW_CONTROL, "system.css .key");
        assert!((64.0..80.0).contains(&cap.width()), "sized to F8, at least 64: {cap:?}");
        let palette = theme::DARK;
        let fills = rect_fills(&harness);
        assert!(fills.contains(&palette.field), "the cap's face: {fills:?}");
        assert!(fills.contains(&palette.deep), "its dark foot: {fills:?}");
        harness.get_by_label("Save clip").click();
        harness.run();
        let listening = harness.get_by_label("Save clip").rect();
        assert!(listening.width() > cap.width(), "room for its prompt: {listening:?}");
        let ringed = harness.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect) if rect.stroke.color == palette.accent)
        });
        assert!(ringed, "the accent ring while it listens");
    }

    fn rect_fills(harness: &Harness<'_>) -> Vec<Color32> {
        let shapes = &harness.output().shapes;
        shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) => Some(rect.fill),
                _ => None,
            })
            .collect()
    }

    /// As the menus: the listening field waited for a finished click elsewhere, so a held press and
    /// a lost focus left it listening, and the next key the user pressed for something else became
    /// the binding.
    #[test]
    fn a_press_elsewhere_and_a_lost_focus_end_the_listening() {
        let f8 = Some(Hotkey::key(Bits::NONE, 0x77));
        let binding = Rc::new(Cell::new(f8));
        let shared = binding.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 100.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let (_, capture) = key_capture(ui, shared.get(), "Save clip");
                if let Capture::Changed(heard) = capture {
                    shared.set(heard);
                }
            });
        harness.run();
        let listen = |harness: &mut Harness<'_>| {
            harness.get_by_label("Save clip").click();
            harness.run();
        };
        let press_s = |harness: &mut Harness<'_>| {
            harness.key_press(Key::S);
            harness.run();
            binding.replace(f8)
        };
        listen(&mut harness);
        assert_eq!(press_s(&mut harness), Some(Hotkey::key(Bits::NONE, 0x53)), "it listens");
        listen(&mut harness);
        let away = egui::pos2(380.0, 90.0);
        harness.hover_at(away);
        harness.drag_at(away);
        harness.step();
        harness.step();
        assert_eq!(press_s(&mut harness), f8, "a held press elsewhere ended the listening");
        harness.drop_at(away);
        harness.run();
        listen(&mut harness);
        harness.input_mut().focused = false;
        harness.run();
        harness.input_mut().focused = true;
        harness.run();
        assert_eq!(press_s(&mut harness), f8, "a lost focus ended the listening");
    }
}
