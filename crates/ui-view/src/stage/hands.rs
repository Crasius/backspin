//! The user's hands as the core asks for them ([`bsp_view::Stage`]): the pointer's way through this
//! frame, the keys, and who has the keyboard.
//!
//! The core finds out itself whom a hand of an add-on's own is for. egui knows only that something
//! is there ([`touch`]), which keeps what lies under it from answering, and gives the keyboard and a
//! screen reader their part.

use backspin_contract::view::{Button, Cursor, Keys};
use bsp_view::{Arrows, Event, Is, Pos, Reach};
use egui::accesskit::{Action, Role, Toggled};
use egui::{
    Context, CursorIcon, EventFilter, Id, Key, Modifiers, MouseWheelUnit, PointerButton, Rect,
    Response, Sense, Ui, WidgetInfo, vec2,
};
use ui_theme::surfaces;
use ui_theme::theme::style::WHEEL_LINE;
use ui_widgets::{focus, keeps};

use crate::stage::rect;

/// How much of its neighbours comes into view with a clip the keyboard is on, at most: a line of
/// theirs, or what a head that stays covers.
const NEXT: f32 = 48.0;
/// Lines of a page of the wheel.
const PAGE: f32 = 3.0;

const fn at(own: egui::Pos2) -> Pos {
    Pos::new(own.x, own.y)
}

pub(crate) const fn held(own: Modifiers) -> Keys {
    Keys { ctrl: own.command, shift: own.shift, alt: own.alt }
}

const fn button(own: PointerButton) -> Button {
    match own {
        PointerButton::Primary => Button::Left,
        PointerButton::Secondary => Button::Right,
        PointerButton::Middle => Button::Middle,
        PointerButton::Extra1 => Button::Back,
        PointerButton::Extra2 => Button::Forward,
    }
}

/// What the pointer did since the last frame, in its order. Nothing where the app takes no hand.
pub(crate) fn events(ui: &Ui) -> Vec<Event> {
    if !ui.is_enabled() {
        return Vec::new();
    }
    ui.input(|input| {
        let mut all: Vec<Event> = Vec::new();
        let pointer = input.pointer.latest_pos();
        for event in &input.events {
            let own = match event {
                egui::Event::PointerMoved(own) => Event::Moved(at(*own)),
                egui::Event::PointerButton { pos, button: own, pressed, modifiers } => {
                    let (own, pos, keys) = (button(*own), at(*pos), held(*modifiers));
                    if *pressed {
                        Event::Pressed(own, pos, keys)
                    } else {
                        Event::Released(own, pos, keys)
                    }
                }
                egui::Event::MouseWheel { unit, delta, modifiers, .. } => {
                    let notches = match unit {
                        MouseWheelUnit::Line => 1.0,
                        MouseWheelUnit::Point => 1.0 / WHEEL_LINE,
                        MouseWheelUnit::Page => PAGE,
                    };
                    // egui says how the content moves, the core how the wheel turns.
                    let by = [-delta.x * notches, -delta.y * notches];
                    if let Some(Event::Turned(before, ..)) = all.last_mut() {
                        *before = [before[0] + by[0], before[1] + by[1]];
                        continue;
                    }
                    let Some(pointer) = pointer else { continue };
                    Event::Turned(by, at(pointer), held(*modifiers))
                }
                egui::Event::WindowFocused(false)
                | egui::Event::Key { key: Key::Escape, pressed: true, .. } => Event::Gone,
                _ => continue,
            };
            all.push(own);
        }
        all
    })
}

pub(crate) fn pointer(ui: &Ui) -> Option<Pos> {
    let own = ui.input(|input| input.pointer.hover_pos());
    own.filter(|_| ui.is_enabled()).map(at)
}

/// Whether nothing of another layer lies over this one there. A layer that is laid over another one and is no
/// area of its own, as the clip viewer over the library, has the name of that one with egui.
pub(crate) fn is_free(ui: &Ui, at: Pos) -> bool {
    let own = ui.layer_id();
    let below = ui.memory(|memory| memory.areas().parent_layer(own));
    let top = ui.ctx().layer_id_at(egui::pos2(at.x, at.y));
    top.is_some_and(|top| top == own || Some(top) == below)
}

/// Takes the press of `key` when `takes` says yes to what is held with it. While the user types,
/// what a field takes itself is the field's.
pub(crate) fn key(ui: &Ui, key: &str, takes: &dyn Fn(Keys) -> bool) -> Option<Keys> {
    let key = Key::from_name(key)?;
    let is_typing = ui_theme::keys::is_typing(ui.ctx());
    let is_for_words = |keys: Keys| {
        let edits = [
            Key::A,
            Key::C,
            Key::V,
            Key::X,
            Key::Y,
            Key::Z,
            Key::Home,
            Key::End,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::Backspace,
            Key::Delete,
        ];
        let is_named = matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6)
            || matches!(key, Key::F7 | Key::F8 | Key::F9 | Key::F10 | Key::F11 | Key::F12);
        !is_named && (!(keys.ctrl || keys.alt) || edits.contains(&key))
    };
    ui.input_mut(|input| {
        let place = input.events.iter().position(|event| match event {
            egui::Event::Key { key: own, pressed: true, modifiers, .. } => {
                let keys = held(*modifiers);
                *own == key && !(is_typing && is_for_words(keys)) && takes(keys)
            }
            _ => false,
        })?;
        match input.events.remove(place) {
            egui::Event::Key { modifiers, .. } => Some(held(modifiers)),
            _ => None,
        }
    })
}

/// Whether a page in `ui` hears `key` while nothing in it has the keyboard. What the user walks to with the
/// keys elsewhere keeps those that press it and lead on; after a click there they are the page's.
pub(crate) fn page_hears(ui: &Ui, key: &str) -> bool {
    const ITS: [&str; 6] = ["Enter", "Space", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"];
    let ctx = ui.ctx();
    let is_covered =
        ctx.memory(|memory| memory.top_modal_layer().is_some()) || surfaces::popup_is_open(ctx);
    let is_walked = || focus::is_visible(ctx) && ctx.memory(|memory| memory.focused().is_some());
    ui.is_enabled() && !is_covered && !(ITS.contains(&key) && is_walked())
}

/// Where what has the keyboard stands on this layer, and whether its ring shows.
pub(crate) fn focused(ui: &Ui) -> Option<(Rect, bool)> {
    let ctx = ui.ctx();
    let own = ui_theme::keys::focused(ctx)?;
    (own.layer_id == ui.layer_id()).then(|| (own.rect, focus::is_visible(ctx)))
}

pub(crate) fn has_focus(ctx: &Context, id: Id) -> bool {
    ctx.memory(|memory| memory.has_focus(id))
}

pub(crate) fn focus_on(ctx: &Context, id: Id) {
    ctx.memory_mut(|memory| memory.request_focus(id));
    ctx.request_repaint();
}

pub(crate) const fn cursor(own: Cursor) -> CursorIcon {
    match own {
        Cursor::Arrow => CursorIcon::Default,
        Cursor::Hand => CursorIcon::PointingHand,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Cross => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::SizeAcross => CursorIcon::ResizeHorizontal,
        Cursor::SizeDown => CursorIcon::ResizeVertical,
        Cursor::Forbidden => CursorIcon::NotAllowed,
    }
}

/// Whether a screen reader clicks the widget `id`. egui says so only of one the pointer finds.
pub(crate) fn is_asked(ui: &Ui, id: Id) -> bool {
    ui.is_enabled() && ui.input(|input| input.has_accesskit_action_request(id, Action::Click))
}

/// While what `response` is of has the keyboard these arrows are its own. The other ones do not lead away from
/// it either, and are the page's.
pub(crate) fn keep_arrows(ui: &Ui, response: &Response, own: Arrows) {
    if !response.has_focus() || own == Arrows::default() {
        return;
    }
    let arrows = |across, down| EventFilter {
        horizontal_arrows: across,
        vertical_arrows: down,
        ..EventFilter::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, arrows(true, true)));
    keeps::keep_all(ui.ctx(), arrows(own.across, own.down));
}

/// Puts what `reach` says into egui as the widget `id`.
pub(crate) fn touch(ui: &Ui, reach: &Reach<'_>, id: Id) -> Response {
    let is_pressed = reach.is_clickable || !reach.look.menu.is_empty();
    // Whoever has a hand of its own takes the pointer from what lies under it.
    let has_hands = !reach.look.hands.is_empty() || reach.look.does.is_some();
    let mut sense = if is_pressed || has_hands { Sense::click() } else { Sense::hover() };
    if reach.look.drags.is_some() || reach.look.clip.is_some() || has_hands {
        sense |= Sense::drag();
    }
    sense.set(Sense::FOCUSABLE, reach.is_stop);
    // One that the pointer does not find is still there for the keyboard.
    let place = rect(reach.rect);
    let response = if reach.is_under {
        ui.interact(place, id, sense)
    } else {
        ui.interact(place, id, sense & Sense::FOCUSABLE)
    };
    keep_arrows(ui, &response, reach.arrows);
    if reach.takes_wheel {
        ui.input_mut(|input| input.smooth_scroll_delta = egui::Vec2::ZERO);
    }
    if reach.is_clickable || reach.is_stop {
        say(ui, reach, &response);
    }
    if reach.look.clip.is_some() {
        ui.ctx().accesskit_node_builder(id, |own| own.set_selected(reach.is_selected));
        follow(ui, &response);
    }
    response
}

/// Brings a clip into view as the keyboard comes to it, with some of the next one: a list has only
/// the clips that are seen, and so the keyboard goes on.
pub(crate) fn follow(ui: &Ui, response: &Response) {
    if !response.has_focus() || !focus::is_visible(ui.ctx()) {
        return;
    }
    // egui says that a widget gained the focus only where it did so while that was drawn.
    let last = Id::unique("ui-view the clip with the keyboard");
    let before = ui.data(|data| data.get_temp::<Id>(last));
    if before != Some(response.id) {
        ui.data_mut(|data| data.insert_temp(last, response.id));
        let next = vec2(0.0, response.rect.height().min(NEXT));
        ui.scroll_to_rect(response.rect.expand2(next), None);
    }
}

/// What a screen reader hears of it.
fn say(ui: &Ui, reach: &Reach<'_>, response: &Response) {
    let (name, is_on) = (reach.name.as_ref(), response.enabled());
    response.widget_info(|| match &reach.is {
        Is::Button if reach.look.clip.is_some() => WidgetInfo::labeled(Role::Button, is_on, name),
        Is::Button => WidgetInfo::selected(Role::Button, is_on, reach.is_selected, name),
        Is::Link => WidgetInfo::labeled(Role::Link, is_on, name),
        Is::Switch(own) => WidgetInfo::selected(Role::Switch, is_on, *own == Some(true), name),
        Is::Choice(own) => WidgetInfo::selected(Role::RadioButton, is_on, *own, name),
        Is::Number { at, .. } => WidgetInfo::slider(is_on, *at, name),
        Is::Place { .. } => WidgetInfo::labeled(Role::Slider, is_on, name),
        Is::Words => WidgetInfo::labeled(Role::Group, is_on, name),
    });
    match &reach.is {
        Is::Number { least, most, step, words, .. } => {
            ui.ctx().accesskit_node_builder(response.id, |own| {
                own.set_min_numeric_value(*least);
                own.set_max_numeric_value(*most);
                if *step > 0.0 {
                    own.set_numeric_value_step(*step);
                }
                own.set_value(words.as_str());
            });
        }
        Is::Place { words } => {
            ui.ctx().accesskit_node_builder(response.id, |own| own.set_value(words.as_str()));
        }
        Is::Switch(None) => {
            ui.ctx().accesskit_node_builder(response.id, |own| own.set_toggled(Toggled::Mixed));
        }
        _ => {}
    }
    if reach.is_clickable && is_on {
        ui.ctx().accesskit_node_builder(response.id, |own| own.add_action(Action::Click));
    }
}
