//! Routing the app's input to a view (pointer, keyboard, text): which of this frame's events are
//! meant for the view, kept until the view answered them (`bsp_addon::frame`, Input is sent until
//! it is answered).
//!
//! - **Pointer.** The view gets the pointer while it is over one of its rectangles (this
//!   frame's anchors inside their clip rectangles, and the rectangles the view called its
//!   own) or while a button that went down there is still held. The app claims the anchors'
//!   rectangles with a widget of its own, so nothing underneath reacts.
//! - **Keyboard.** A press inside the view gives it the keyboard, a press elsewhere takes it.
//!   Keys, text and paste go to the view only while it holds the keyboard. Tab into a view
//!   hands it the keyboard with the contract's `Focus` event ([`Route::focus_in`]; the view's
//!   place in the app's focus order is `super`'s, Focus).
//! - **The clipboard.** The add-on's program has no clipboard of the user's: the app reads it. A
//!   paste goes to the view as egui's `Paste` with the text; Copy and Cut go as the keys `Copy` and
//!   `Cut` (egui's names), which the view's runner hands to egui as its clipboard events; the text
//!   a view copied comes back in its paint list, and the app puts it on the clipboard
//!   (`super::View`). Keys keep the frame-in's format, so a view built before them only sees a key
//!   it ignores.
//! - **Text from an input method** (Japanese, Chinese, Korean): what the method commits goes to
//!   the view as text. While the view's list says it wants the keyboard, the app asks the window
//!   for the input method at the view's place (`super::View::show`); the composition shows in
//!   the method's own window, not in the view's field.

use std::collections::VecDeque;

use bsp_addon::frame::{self, MAX_EVENTS};
use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Pos2, Rect};

/// An event of the app kept for a view.
pub enum Kept {
    Moved(Pos2),
    Button {
        at: Pos2,
        button: u8,
        pressed: bool,
        modifiers: u8,
    },
    Gone,
    Wheel {
        delta: egui::Vec2,
        modifiers: u8,
    },
    Key {
        name: &'static str,
        pressed: bool,
        repeat: bool,
        modifiers: u8,
    },
    Text(String),
    Paste(String),
    /// Tab reached the view: its first (`forward`) or last widget takes the keyboard.
    Focus {
        forward: bool,
    },
}

impl Kept {
    pub fn wire(&self) -> frame::Event<'_> {
        match *self {
            Self::Moved(at) => frame::Event::Moved { at: at.into() },
            Self::Button { at, button, pressed, modifiers } => {
                frame::Event::Button { at: at.into(), button, pressed, modifiers }
            }
            Self::Gone => frame::Event::Gone,
            Self::Wheel { delta, modifiers } => {
                frame::Event::Wheel { delta: delta.into(), modifiers }
            }
            Self::Key { name, pressed, repeat, modifiers } => {
                frame::Event::Key { name, pressed, repeat, modifiers }
            }
            Self::Text(ref text) => frame::Event::Text(text),
            Self::Paste(ref text) => frame::Event::Paste(text),
            Self::Focus { forward } => frame::Event::Focus { forward },
        }
    }
}

/// The wire's modifier bits; egui's `command` is Ctrl on Windows and counts as Ctrl.
fn bits(modifiers: Modifiers) -> u8 {
    let bit = |held: bool, bit: u8| if held { bit } else { 0 };
    bit(modifiers.shift, frame::SHIFT)
        | bit(modifiers.ctrl || modifiers.command, frame::CTRL)
        | bit(modifiers.alt, frame::ALT)
}

#[derive(Default)]
pub struct Route {
    /// The view holds the keyboard.
    pub focused: bool,
    /// A button went down over the view and is still held.
    dragging: bool,
    /// The pointer was over the view at the last event.
    over: bool,
    /// The unanswered events with the number of the frame-in that had them first.
    pub kept: VecDeque<(u64, Kept)>,
}

impl Route {
    fn keep(&mut self, number: u64, event: Kept) {
        if self.kept.len() == MAX_EVENTS {
            self.kept.pop_front();
        }
        self.kept.push_back((number, event));
    }

    /// Tab reached the view (module doc): it holds the keyboard from frame-in `number` on.
    pub fn focus_in(&mut self, number: u64, forward: bool) {
        self.focused = true;
        self.keep(number, Kept::Focus { forward });
    }

    /// Forgets the events the view answered: those of frame-ins up to `answered`.
    pub fn answered(&mut self, answered: u64) {
        while self.kept.front().is_some_and(|(number, _)| *number <= answered) {
            self.kept.pop_front();
        }
    }

    /// Keeps the events of this frame that are the view's, for frame-in `number`; `inside`
    /// tells whether a point is over the view. Returns whether it kept any.
    pub fn collect(
        &mut self,
        ctx: &egui::Context,
        number: u64,
        inside: impl Fn(Pos2) -> bool,
    ) -> bool {
        let before = self.kept.len();
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    Event::PointerMoved(at) => {
                        let over = inside(*at);
                        if over || self.dragging {
                            self.keep(number, Kept::Moved(*at));
                        } else if self.over {
                            self.keep(number, Kept::Gone);
                        }
                        self.over = over;
                    }
                    Event::PointerButton { pos, button, pressed, modifiers } => {
                        let over = inside(*pos);
                        if *pressed {
                            (self.focused, self.dragging) = (over, over);
                        }
                        if over || (self.dragging && !*pressed) {
                            let button = match button {
                                PointerButton::Primary => 0,
                                PointerButton::Secondary => 1,
                                _ => 2,
                            };
                            let (at, modifiers) = (*pos, bits(*modifiers));
                            self.keep(
                                number,
                                Kept::Button { at, button, pressed: *pressed, modifiers },
                            );
                        }
                        self.dragging &= *pressed;
                    }
                    Event::PointerGone if self.over => {
                        self.over = false;
                        self.keep(number, Kept::Gone);
                    }
                    Event::MouseWheel { delta, modifiers, .. } if self.over => {
                        self.keep(
                            number,
                            Kept::Wheel { delta: *delta, modifiers: bits(*modifiers) },
                        );
                    }
                    Event::Key { key, pressed, repeat, modifiers, .. } if self.focused => {
                        let (name, modifiers) = (key.name(), bits(*modifiers));
                        self.keep(
                            number,
                            Kept::Key { name, pressed: *pressed, repeat: *repeat, modifiers },
                        );
                    }
                    Event::Text(text) if self.focused => {
                        self.keep(number, Kept::Text(text.clone()));
                    }
                    Event::Paste(text) if self.focused => {
                        self.keep(number, Kept::Paste(text.clone()));
                    }
                    Event::Copy | Event::Cut if self.focused => {
                        let key = if *event == Event::Copy { Key::Copy } else { Key::Cut };
                        let (name, modifiers) = (key.name(), 0);
                        self.keep(
                            number,
                            Kept::Key { name, pressed: true, repeat: false, modifiers },
                        );
                    }
                    Event::Ime(ImeEvent::Commit(text)) if self.focused && !text.is_empty() => {
                        self.keep(number, Kept::Text(text.clone()));
                    }
                    _ => {}
                }
            }
        });
        self.kept.len() != before
    }
}

/// Whether `at` lies in one of `rects`.
pub fn within(rects: &[Rect], at: Pos2) -> bool {
    rects.iter().any(|rect| rect.contains(at))
}
