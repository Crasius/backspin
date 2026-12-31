//! What the user's hands can do to a node, told apart to the last key, and what a node of its own
//! face is for them.
//!
//! - A [`Hand`] is one thing they can do ([`Gesture`]) and what it does: an action of the add-on,
//!   an [`Effect`] in the app, or both.
//! - A [`Behaviour`] makes a node a control: the app does the pointer, the keys, the focus and the
//!   words for a screen reader, and the node's children are its face. What the add-on draws there
//!   follows the value while the user turns it ([`super::Follows`]).
//! - [`Above`] is what opens over a node.
//!
//! **One of them answers.** The deepest node under the pointer that has the gesture hears it, and
//! what is around it does not. Of the hands of one node it is the one that says most about the keys
//! that are held; of two that say as much the later one. A drag and a hold are no click any more. A
//! double click is a click and then a double click.

use serde::{Deserialize, Serialize};

use super::{Align, Node};
use crate::is_default;
use crate::packed::{Packed, Row};

/// One thing the hands can do to a node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hand {
    pub what: Gesture,
    #[serde(skip_serializing_if = "is_default")]
    pub held: Held,
    /// The add-on's number for it ([`super::Value::Hand`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<u32>,
    /// What happens in the app at once, before the add-on hears of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub does: Vec<Effect>,
}

/// What the hands do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gesture {
    /// Pressed and let go without moving. Enter and Space on a node with the keyboard are a click
    /// with the left button.
    Click(Button),
    /// A click no second one follows. It comes when the time for one is over.
    Single(Button),
    Double(Button),
    /// Held down without moving, for so many milliseconds.
    Hold {
        button: Button,
        ms: u16,
    },
    Press(Button),
    Release(Button),
    /// Pressed and moved. Its start and its end ([`Phase`]) always come; of what is between them
    /// the newest, when the add-on is done with the one before.
    Drag {
        button: Button,
        /// Each message brings every place since the one before ([`HandAt::path`]): for a pen.
        #[serde(default, skip_serializing_if = "is_default")]
        has_path: bool,
    },
    Wheel,
    /// The pointer comes ([`super::Value::Bool`] on) and goes.
    Hover,
    /// A key while the node or something in it has the keyboard, in the form of [`crate::keys`]:
    /// `Delete`. A field takes the ones it types with first.
    Key(String),
    /// One this version does not know yet: never.
    #[default]
    #[serde(other)]
    Newer,
}

impl Gesture {
    /// Whether the user presses something: only that starts a player. The pointer that comes over a
    /// node and its wheel start none, for the user has decided nothing by them.
    pub const fn is_press(&self) -> bool {
        !matches!(self, Self::Wheel | Self::Hover | Self::Newer)
    }
}

/// A button of the mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
    Back,
    Forward,
    /// One this version does not know yet.
    #[serde(other)]
    Newer,
}

/// What is said of Ctrl, Shift and Alt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Held {
    #[serde(skip_serializing_if = "is_default")]
    pub ctrl: Need,
    #[serde(skip_serializing_if = "is_default")]
    pub shift: Need,
    #[serde(skip_serializing_if = "is_default")]
    pub alt: Need,
}

/// Whether a key has to be held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Need {
    /// It does not matter.
    #[default]
    Any,
    Yes,
    No,
}

impl Need {
    const fn takes(self, is_held: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Yes => is_held,
            Self::No => !is_held,
        }
    }
}

impl Held {
    /// None of them.
    pub const NONE: Self = Self { ctrl: Need::No, shift: Need::No, alt: Need::No };

    const fn all(self) -> [Need; 3] {
        [self.ctrl, self.shift, self.alt]
    }

    /// How much it says; `None` when `now` is something else.
    pub fn weight(self, now: Keys) -> Option<usize> {
        let mut pairs = self.all().into_iter().zip([now.ctrl, now.shift, now.alt]);
        let is_so = pairs.all(|(need, is_held)| need.takes(is_held));
        is_so.then(|| self.all().into_iter().filter(|need| *need != Need::Any).count())
    }
}

/// Which of the keys that go with others are down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    #[serde(skip_serializing_if = "is_default")]
    pub ctrl: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub shift: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub alt: bool,
}

/// Which of `hands` hears `gesture` with these keys held: the one that says most about them, of two
/// that say as much the later one.
pub fn answering(hands: &[Hand], gesture: impl Fn(&Gesture) -> bool, now: Keys) -> Option<usize> {
    let all = hands.iter().enumerate().filter(|(_, own)| gesture(&own.what));
    let heard = all.filter_map(|(at, own)| Some((own.held.weight(now)?, at)));
    heard.max().map(|(_, at)| at)
}

/// What a hand does in the app by itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    /// A flag is what it was not; a clock or a player runs or stands.
    Flip(String),
    /// A flag, a number, the place of a clock or the second of a player.
    Set(String, f64),
    /// A player runs, or stands.
    Play(String, bool),
    /// A player stands so many pictures further on, or back.
    Step(String, i32),
    /// A player runs so many times as fast.
    Speed(String, f32),
    /// The add-on hears the second of this player, as it was when the hand did it, in place of
    /// what else the hand brings.
    Says(String),
}

/// How far something with a start and an end is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Phase {
    /// All of it at once: a click, a turn of the wheel.
    #[default]
    Whole,
    Start,
    Move,
    End,
    /// It ended without meaning it: Escape, or what it was about is gone.
    Cancel,
    /// Something this version does not know yet.
    #[serde(other)]
    Newer,
}

/// What a hand did: the value of its action.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandAt {
    /// Where the pointer is, in points from the top left of the node, in a drawing in its units.
    /// For a key its middle.
    pub at: [f32; 2],
    /// The same in shares of the node: 1 is its right, and its foot.
    pub part: [f32; 2],
    /// The key of what lies under the hand besides what it drags, the topmost one that has a key:
    /// the port a cable ends on. An area has the one of `.area(key, ..)`.
    #[serde(skip_serializing_if = "is_default")]
    pub over: String,
    /// Where it began.
    #[serde(skip_serializing_if = "is_default")]
    pub from: [f32; 2],
    /// Since the message before: how far a drag went, how many notches the wheel turned, to the
    /// right and down.
    #[serde(skip_serializing_if = "is_default")]
    pub by: [f32; 2],
    /// Every place since the message before, for a drag that asked for them. The app thins what is
    /// more than [`HandAt::PLACES`].
    #[serde(skip_serializing_if = "is_default")]
    pub path: Packed<Place>,
    #[serde(skip_serializing_if = "is_default")]
    pub phase: Phase,
    #[serde(skip_serializing_if = "is_default")]
    pub button: Button,
    #[serde(skip_serializing_if = "is_default")]
    pub keys: Keys,
    /// The app's number for a hand from its start to its end; zero for one that is over at once.
    /// Whoever heard its start hears its end, whatever the view shows then.
    #[serde(skip_serializing_if = "is_default")]
    pub grip: u32,
}

impl HandAt {
    pub const PLACES: usize = 1024;

    /// How far it is from where it began.
    pub fn total(&self) -> [f32; 2] {
        [self.at[0] - self.from[0], self.at[1] - self.from[1]]
    }
}

/// A place of [`HandAt::path`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place(pub [f32; 2]);

impl Row for Place {
    type Bytes = [u8; 8];
    const LEN: usize = 8;

    fn to_bytes(self) -> [u8; 8] {
        let mut bytes = [0; 8];
        for (own, part) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(self.0) {
            *own = part.to_le_bytes();
        }
        bytes
    }

    fn from_bytes(bytes: [u8; 8]) -> Option<Self> {
        let mut place = [0.0; 2];
        for (own, part) in place.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *own = f32::from_le_bytes(*part);
        }
        Some(Self(place))
    }
}

/// What a node is for the hands, whatever its face looks like.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Behaviour {
    /// A button. Its click is [`super::On::Click`] or a [`Hand`].
    Press,
    /// Something that is on or off; `None` for some of what it is about. [`super::On::Change`] with
    /// [`super::Value::Bool`].
    Toggle { is_on: Option<bool> },
    /// One of several, of which the nearest [`Behaviour::Walk`] around it holds all.
    /// [`super::On::Click`].
    Pick { is_on: bool },
    /// A number the user turns. [`super::On::Change`] with [`super::Value::Number`].
    Range(Range),
    /// A place on a surface. [`super::On::Change`] with [`super::Value::Point`].
    Point(Point),
    /// One stop for Tab: the arrows go from one of the controls in it to the next.
    Walk { way: Walk },
}

/// A number the user turns: with the pointer, the wheel while it has the keyboard, the arrows,
/// Page up and down for ten steps, Home and End.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Range {
    /// What it is. Another one than before takes the place of what the user made of it.
    pub at: f64,
    pub least: f64,
    pub most: f64,
    /// Zero for none.
    #[serde(skip_serializing_if = "is_default")]
    pub step: f64,
    /// `%`, for a screen reader.
    #[serde(skip_serializing_if = "is_default")]
    pub unit: String,
    #[serde(skip_serializing_if = "is_default")]
    pub by: Turn,
    /// The [`super::Live::key`] that is this number too, for a look outside of it.
    #[serde(skip_serializing_if = "is_default")]
    pub live: String,
    /// The add-on hears it once, when the user lets go, and not all the way there.
    #[serde(skip_serializing_if = "is_default")]
    pub is_told_at_the_end: bool,
}

/// How the pointer turns a [`Range`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Turn {
    /// The place across is the number.
    #[default]
    Across,
    /// The place from the foot up is.
    Up,
    /// A drag up makes it more: so many points from one end to the other. Shift goes a tenth as
    /// fast.
    Drag(f32),
    /// The direction from its middle is, between these two in degrees from the top.
    Around(f32, f32),
    /// It has so many cells beside each other, and the cell is the number: stars.
    Cells(u16),
}

/// A place the user moves on a surface: with the pointer and with the arrows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    /// Across and down.
    pub at: [f64; 2],
    pub least: [f64; 2],
    pub most: [f64; 2],
    #[serde(skip_serializing_if = "is_default")]
    pub step: [f64; 2],
    /// As [`Range::live`]; [`super::Follows::is_down`] asks for the second number.
    #[serde(skip_serializing_if = "is_default")]
    pub live: String,
    #[serde(skip_serializing_if = "is_default")]
    pub is_told_at_the_end: bool,
}

/// Where the arrows go in a [`Behaviour::Walk`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Walk {
    #[default]
    Across,
    Down,
    /// To the nearest one in that direction: a calendar.
    Both,
}

/// What opens over a node: beside it, over all that is around it, and inside the window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Above {
    /// The flag ([`super::Live::key`]) that says whether it is open. Escape and a click elsewhere
    /// put it off, and the keyboard goes in and comes back.
    ///
    /// Empty: it opens while the pointer rests on the node or the keyboard is on it, and takes no
    /// click.
    #[serde(skip_serializing_if = "is_default")]
    pub flag: String,
    #[serde(skip_serializing_if = "is_default")]
    pub side: Side,
    /// Along that side.
    #[serde(skip_serializing_if = "is_default")]
    pub align: Align,
    /// It stands without the app's surface under it, for one with a look of its own.
    #[serde(skip_serializing_if = "is_default")]
    pub is_bare: bool,
    pub node: Node,
}

/// The side of a node something opens on, if there is room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    #[default]
    Below,
    Over,
    Left,
    Right,
}

#[cfg(test)]
mod tests {
    use super::{Button, Gesture, Hand, Held, Keys, Need, answering};

    fn hand(ctrl: Need, shift: Need) -> Hand {
        let held = Held { ctrl, shift, alt: Need::Any };
        Hand { what: Gesture::Click(Button::Left), held, ..Hand::default() }
    }

    #[test]
    fn the_hand_that_says_most_about_the_keys_answers() {
        let click = |own: &Gesture| *own == Gesture::Click(Button::Left);
        let keys = |ctrl, shift| Keys { ctrl, shift, alt: false };
        let plain = hand(Need::Any, Need::Any);
        let (ctrl, shift) = (hand(Need::Yes, Need::Any), hand(Need::Any, Need::Yes));
        let both = hand(Need::Yes, Need::Yes);

        let all = [ctrl.clone(), both, plain, shift.clone()];
        for (now, expected) in [
            (keys(false, false), 2),
            (keys(true, false), 0),
            (keys(false, true), 3),
            (keys(true, true), 1),
        ] {
            assert_eq!(answering(&all, click, now), Some(expected), "{now:?}");
        }
        assert_eq!(answering(&[ctrl.clone(), shift], click, keys(true, true)), Some(1), "later");
        assert_eq!(answering(&[ctrl], click, keys(false, true)), None);
        assert_eq!(answering(&all, |own| *own == Gesture::Wheel, keys(false, false)), None);
        assert_eq!(Held::NONE.weight(keys(true, false)), None);
    }
}
