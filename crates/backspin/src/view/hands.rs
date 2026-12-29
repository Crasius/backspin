//! What the user's hands do to a view, told apart to the last key:
//!
//! ```ignore
//! row(..)
//!     .on(Click, Self::open)
//!     .on(Click.ctrl(), Self::add_to_the_choice)
//!     .on(Click.middle(), Self::queue)
//!     .on(Drag, Self::scrub)                    // fn scrub(&self, hand: HandAt)
//!     .on(Key::DELETE, Self::remove)
//! ```
//!
//! **One of them answers**: the deepest view under the pointer that has the gesture, and of its
//! lines the one that says most about the keys that are held. A click with Ctrl runs `add_to_the_choice`
//! alone, one with Shift runs `open`. A drag and a hold are no click any more. A double click is a
//! click and then a double click; what must not happen before a second one says [`SingleClick`].

use backspin_contract::view::{Button, Effect, Gesture, HandAt, Held, Need};

use std::rc::Rc;

use crate::action::{Action, FromValue, Task, way};

/// Something a hand does. `Brings` is what the handler can take.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is nothing a hand does",
    label = "not a gesture",
    note = "a gesture is `Click`, `DoubleClick`, `SingleClick`, `Hold`, `Press`, `Release`, `Drag`, `Wheel`, `PointerOver` or a `Key::DELETE`, with `.ctrl()`, `.shift()` and `.alt()` behind it"
)]
pub trait Trigger {
    type Brings: FromValue;
    #[doc(hidden)]
    fn into_gesture(self) -> (Gesture, Held);
}

/// The keys that go with others.
macro_rules! held {
    ($($own:ty)*) => {$(
        impl $own {
            /// While Ctrl is held.
            #[must_use]
            pub const fn ctrl(mut self) -> Self {
                self.held.ctrl = Need::Yes;
                self
            }

            /// While Shift is held.
            #[must_use]
            pub const fn shift(mut self) -> Self {
                self.held.shift = Need::Yes;
                self
            }

            /// While Alt is held.
            #[must_use]
            pub const fn alt(mut self) -> Self {
                self.held.alt = Need::Yes;
                self
            }

            /// Not while Ctrl, Shift or Alt is held.
            #[must_use]
            pub const fn alone(mut self) -> Self {
                self.held = Held::NONE;
                self
            }
        }
    )*};
}

macro_rules! buttons {
    ($($own:ty)*) => {$(
        impl $own {
            /// With the right button. A right click opens the menu, where there is one.
            #[must_use]
            pub const fn right(mut self) -> Self {
                self.button = Button::Right;
                self
            }

            /// With the wheel's button.
            #[must_use]
            pub const fn middle(mut self) -> Self {
                self.button = Button::Middle;
                self
            }
        }
    )*};
}

/// Whichever of the keys that go with others is held.
const WHICHEVER: Held = Held { ctrl: Need::Any, shift: Need::Any, alt: Need::Any };

/// What a button of the mouse does at one place: [`Click`], [`Press`] ..
#[derive(Clone, Copy, Debug)]
pub struct Mouse {
    what: fn(Button) -> Gesture,
    button: Button,
    held: Held,
}

impl Mouse {
    const fn new(what: fn(Button) -> Gesture) -> Self {
        Self { what, button: Button::Left, held: WHICHEVER }
    }

    /// With the button at the side that goes back.
    #[must_use]
    pub const fn back(mut self) -> Self {
        self.button = Button::Back;
        self
    }

    /// With the button at the side that goes forward.
    #[must_use]
    pub const fn forward(mut self) -> Self {
        self.button = Button::Forward;
        self
    }
}

impl Trigger for Mouse {
    type Brings = HandAt;
    fn into_gesture(self) -> (Gesture, Held) {
        ((self.what)(self.button), self.held)
    }
}

macro_rules! words {
    ($($(#[$doc:meta])* $name:ident: $own:ty = $value:expr;)*) => {$(
        $(#[$doc])*
        #[expect(non_upper_case_globals, reason = "it is read as a word: `.on(Click, ..)`")]
        pub const $name: $own = $value;
    )*};
}

words! {
    /// Pressed and let go without moving; Enter and Space on a view with the keyboard too.
    Click: Mouse = Mouse::new(Gesture::Click);
    /// A click no second one follows. It comes a moment later than [`Click`], so only for what must
    /// not happen before a double click.
    SingleClick: Mouse = Mouse::new(Gesture::Single);
    DoubleClick: Mouse = Mouse::new(Gesture::Double);
    /// The button goes down.
    Press: Mouse = Mouse::new(Gesture::Press);
    /// The button is let go, wherever.
    Release: Mouse = Mouse::new(Gesture::Release);
    /// Held down for half a second without moving; `Hold.ms(900)` for longer.
    Hold: Holding = Holding { button: Button::Left, held: WHICHEVER, ms: 500 };
    /// Pressed and moved. The handler hears the start, the end, and of what is between them the
    /// newest once it is done with the one before ([`HandAt::phase`]). `Drag.with_path()` for a
    /// pen: each time every place since the last.
    Drag: Dragging = Dragging { button: Button::Left, held: WHICHEVER, has_path: false };
    /// The wheel turns over it. What is around it does not scroll then.
    Wheel: Wheeling = Wheeling { held: WHICHEVER };
    /// The pointer comes (`true`) and goes: `fn look(&self, is_over: bool)`. To only look
    /// different, `.when(Hover, ..)` needs no handler.
    PointerOver: Over = Over(());
}

/// [`Hold`]
#[derive(Clone, Copy, Debug)]
pub struct Holding {
    button: Button,
    held: Held,
    ms: u16,
}

impl Holding {
    /// For so many milliseconds.
    #[must_use]
    pub const fn ms(mut self, own: u16) -> Self {
        self.ms = own;
        self
    }
}

impl Trigger for Holding {
    type Brings = HandAt;
    fn into_gesture(self) -> (Gesture, Held) {
        (Gesture::Hold { button: self.button, ms: self.ms }, self.held)
    }
}

/// [`Drag`]
#[derive(Clone, Copy, Debug)]
pub struct Dragging {
    button: Button,
    held: Held,
    has_path: bool,
}

impl Dragging {
    /// Each time every place since the last one ([`HandAt::path`]).
    #[must_use]
    pub const fn with_path(mut self) -> Self {
        self.has_path = true;
        self
    }
}

impl Trigger for Dragging {
    type Brings = HandAt;
    fn into_gesture(self) -> (Gesture, Held) {
        (Gesture::Drag { button: self.button, has_path: self.has_path }, self.held)
    }
}

/// [`Wheel`]
#[derive(Clone, Copy, Debug)]
pub struct Wheeling {
    held: Held,
}

impl Trigger for Wheeling {
    type Brings = HandAt;
    fn into_gesture(self) -> (Gesture, Held) {
        (Gesture::Wheel, self.held)
    }
}

/// [`PointerOver`]
#[derive(Clone, Copy, Debug)]
pub struct Over(());

impl Trigger for Over {
    type Brings = bool;
    fn into_gesture(self) -> (Gesture, Held) {
        (Gesture::Hover, WHICHEVER)
    }
}

/// A key, while the view or something in it has the keyboard: `.on(Key::DELETE, Self::remove)`,
/// `.on(Key::S.ctrl(), Self::save)`. A field takes the ones it types with first.
#[derive(Clone, Copy, Debug)]
pub struct Key {
    name: &'static str,
    held: Held,
}

macro_rules! keys {
    ($($name:ident $key:literal)*) => {
        impl Key {
            $(
                #[doc = concat!("`", $key, "`")]
                pub const $name: Self = Self { name: $key, held: Held::NONE };
            )*

            #[cfg(test)]
            const ALL: &'static [Self] = &[$(Self::$name),*];
        }
    };
}

keys! {
    A "A" B "B" C "C" D "D" E "E" F "F" G "G" H "H" I "I" J "J" K "K" L "L" M "M"
    N "N" O "O" P "P" Q "Q" R "R" S "S" T "T" U "U" V "V" W "W" X "X" Y "Y" Z "Z"
    DIGIT_0 "0" DIGIT_1 "1" DIGIT_2 "2" DIGIT_3 "3" DIGIT_4 "4"
    DIGIT_5 "5" DIGIT_6 "6" DIGIT_7 "7" DIGIT_8 "8" DIGIT_9 "9"
    F1 "F1" F2 "F2" F3 "F3" F4 "F4" F5 "F5" F6 "F6"
    F7 "F7" F8 "F8" F9 "F9" F10 "F10" F11 "F11" F12 "F12"
    ENTER "Enter" ESCAPE "Escape" SPACE "Space" TAB "Tab" BACKSPACE "Backspace"
    INSERT "Insert" DELETE "Delete" HOME "Home" END "End" PAGE_UP "PageUp" PAGE_DOWN "PageDown"
    UP "ArrowUp" DOWN "ArrowDown" LEFT "ArrowLeft" RIGHT "ArrowRight"
    COMMA "Comma" PERIOD "Period" MINUS "Minus" PLUS "Plus"
}

impl Trigger for Key {
    type Brings = HandAt;
    fn into_gesture(self) -> (Gesture, Held) {
        (Gesture::Key(self.name.to_owned()), self.held)
    }
}

held!(Mouse Holding Dragging Wheeling Key);
buttons!(Mouse Holding Dragging);

/// Something that happens in the app at once, without the add-on.
#[derive(Clone, Debug)]
pub struct Does(pub(super) Effect);

impl<A> Action<(), A, way::InTheApp> for Does {
    fn start(&self, _: Rc<()>, _: A) -> Option<Task> {
        None
    }

    fn does(&self) -> Option<Effect> {
        Some(self.0.clone())
    }

    fn is_heard(&self) -> bool {
        false
    }
}

/// Both: `(more.flip(), Self::opened)`.
impl<T: 'static, A, M, F: Action<T, A, M>> Action<T, A, way::Both<M>> for (Does, F) {
    fn start(&self, this: Rc<T>, value: A) -> Option<Task> {
        self.1.start(this, value)
    }

    fn does(&self) -> Option<Effect> {
        self.0.does_in_the_app()
    }
}

impl Does {
    fn does_in_the_app(&self) -> Option<Effect> {
        Some(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_name_the_app_knows() {
        for key in Key::ALL {
            let known = backspin_contract::keys::normal(key.name);
            assert_eq!(known.as_deref(), Some(key.name));
        }
    }

    #[test]
    fn a_gesture_says_which_keys_it_needs() {
        let (what, held) = Click.middle().ctrl().into_gesture();
        assert_eq!(what, Gesture::Click(Button::Middle));
        assert_eq!(held, Held { ctrl: Need::Yes, ..Held::default() });
        assert_eq!(Key::S.ctrl().into_gesture().1, Held { ctrl: Need::Yes, ..Held::NONE });
        assert_eq!(Click.alone().into_gesture().1, Held::NONE);
    }
}
