//! What a painter gives a view: letters, pixels and hands.

use std::any::Any;
use std::borrow::Cow;

use backspin_contract::drawing::Drawing;
use backspin_contract::view::{Icon, Node, Picture, Shows, TextStyle, Tone, Value};

use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::view::{View, is_clickable};

/// A painter (crate doc). `'d` is the tree's: a painter may keep its nodes until the frame ends.
///
/// Every method says what the core counts on. The ones that take the whole [`View`] draw something
/// that holds nodes itself, and give those back to it.
pub trait Stage<'d>: Sized {
    /// What it draws into, handed down from a node to its parts: for a framework that nests its
    /// places the one of a node (egui's `Ui`), `()` for one that needs none.
    type Floor;

    // Letters.

    /// How large `words` are in a room `width` wide; the same answer in every frame, and
    /// [`Paint::Words`] draws them as large.
    fn measure(&mut self, on: &Self::Floor, words: &Words<'_>, width: f32) -> Measured;

    // Its own parts: the app's controls, a tree's lines, clips, the player.

    /// How wide `node`, a part of the painter's own, likes to be.
    fn own_wide(view: &mut View<'d, Self>, on: &Self::Floor, node: &'d Node, id: Id) -> f32;

    /// How high a part of its own is at `width`.
    fn own_high(
        view: &mut View<'d, Self>,
        on: &Self::Floor,
        node: &'d Node,
        id: Id,
        width: f32,
    ) -> f32;

    /// Draws a part of its own in `rect` and does what the user does to it ([`View::act`],
    /// [`View::changed`]).
    fn own(view: &mut View<'d, Self>, on: &mut Self::Floor, node: &'d Node, id: Id, rect: Rect);

    /// How high settings that follow each other are, as the one card they stand in.
    fn settings_high(
        view: &mut View<'d, Self>,
        on: &Self::Floor,
        rows: &[(&'d Node, Id)],
        width: f32,
    ) -> f32;

    /// Draws that card.
    fn settings(
        view: &mut View<'d, Self>,
        on: &mut Self::Floor,
        rows: &[(&'d Node, Id)],
        rect: Rect,
    );

    // Pixels.

    /// Draws `what` over what was drawn before it.
    fn paint(&mut self, on: &mut Self::Floor, what: Paint<'_>);

    // Rooms.

    /// Calls `then` once with the floor of `node` in `rect`. What is in a node that says why it
    /// cannot be used answers no hand.
    fn inside(
        view: &mut View<'d, Self>,
        on: &mut Self::Floor,
        node: &'d Node,
        id: Id,
        rect: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Self::Floor),
    );

    /// Calls `then` once with a floor that shows and answers nothing beyond `rect`.
    fn cut(
        view: &mut View<'d, Self>,
        on: &mut Self::Floor,
        rect: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Self::Floor),
    );

    /// Scrolls down in `rect`, the room of the node `id`: asks `high` for the height at the width it
    /// leaves beside its bar, and calls `draw` once with all of that room, wherever it was scrolled
    /// to.
    fn scroll(
        view: &mut View<'d, Self>,
        on: &mut Self::Floor,
        id: Id,
        rect: Rect,
        high: impl FnOnce(&mut View<'d, Self>, &Self::Floor, f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut Self::Floor, Rect),
    );

    /// What of this floor is on the screen, or may be.
    fn seen(&self, on: &Self::Floor) -> Rect;

    // Hands.

    /// What the user does in this frame with the node of `reach`, which stands under everything
    /// drawn after it. The painter also gives what its look has for every painter alike: the
    /// tooltip, the menu, dragging and dropping, and its name for a screen reader
    /// ([`Reach::name`]). One without hands answers with nothing.
    fn touch(&mut self, on: &mut Self::Floor, reach: Reach<'d>) -> Touch;

    /// The handle between two parts; the place the user gave it, or the one it has.
    fn slide(&mut self, on: &mut Self::Floor, id: Id, slide: Slide) -> f32;

    /// Whether the user came to the place `id` in this frame: `true` once it is on the screen, `false`
    /// when their pointer is back in the window it never left. Nothing while the add-on would not
    /// hear of it.
    fn came(&mut self, on: &Self::Floor, id: Id) -> Option<bool>;

    /// Tells a screen reader what stands in `rect`, where no letters say it.
    fn says(&mut self, on: &mut Self::Floor, rect: Rect, role: Role, words: &str);

    // Memory.

    /// What was last kept under `id` as a `T`. The same `id` may keep one of each type.
    fn recall<T: Any + Clone + Send + Sync>(&self, on: &Self::Floor, id: Id) -> Option<T>;

    /// Keeps `value` under `id` for the frames that follow, or forgets it.
    fn keep<T: Any + Clone + Send + Sync>(&mut self, on: &Self::Floor, id: Id, value: Option<T>);

    // What it knows of the app, and tells it.

    /// Sends the add-on its own number of what the user did, with what goes with it.
    fn send(&mut self, action: u32, value: Value);

    /// Has the app keep what is typed into its own fields for `secrets`, all of them or, while one is
    /// empty, none, and empties the fields. The core never sees it.
    fn keep_typed(&mut self, on: &Self::Floor, secrets: &[String]);

    /// What the add-on opens in answer to what was just sent stands under `rect`, and gives the
    /// keyboard back to `id`.
    fn opens_under(&mut self, id: Id, rect: Rect);

    /// Puts the clips of `shows` on the wall.
    fn show(&mut self, shows: &Shows);

    /// Whether the wall shows them now.
    fn is_shown(&self, shows: &Shows) -> bool;

    /// How many clips the wall shows, in the app's words.
    fn shown_count(&self) -> String;
}

/// How words are set. The painter knows the sizes and the faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Letters {
    Style(TextStyle),
    /// The number of a [`Kind::Stat`](backspin_contract::view::Kind::Stat).
    Figure,
}

/// Words to measure or to draw.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    pub text: &'a str,
    pub letters: Letters,
    pub is_strong: bool,
    /// One line, cut with an ellipsis; else they go on in the next.
    pub is_one_line: bool,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measured {
    pub size: Size,
    /// How far below their top the first line is written.
    pub baseline: f32,
    pub lines: usize,
}

/// The theme's colours, by what they are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    /// None at all.
    Clear,
    /// Never [`Tone::Neutral`], which has no colour of its own ([`Color::toned`]).
    Tone(Tone),
    Text,
    Strong,
    Muted,
    /// An icon that is part of something to press.
    Control,
    /// A card, one step above the page.
    Panel,
    /// One step above a card: what is selected, and the ground of what is missing.
    Raise,
    Line,
    /// As far from the page as can be: the ring of a selected card.
    Inverse,
}

impl Color {
    /// The colour of `tone`, or `rest` where it says nothing.
    #[must_use]
    pub const fn toned(tone: Tone, rest: Self) -> Self {
        match tone {
            Tone::Neutral => rest,
            Tone::Accent | Tone::Good | Tone::Warning | Tone::Bad => Self::Tone(tone),
        }
    }
}

/// How round corners are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    /// A small picture's.
    Tile,
    Small,
    /// A button's, and those of a plate and a picture.
    Control,
    /// A card's.
    Medium,
    /// As round as can be.
    Full,
}

impl Round {
    /// The radius in points.
    pub const fn radius(self) -> f32 {
        match self {
            Self::Tile => 4.0,
            Self::Small => 6.0,
            Self::Control => 8.0,
            Self::Medium => 10.0,
            Self::Full => 255.0,
        }
    }
}

/// Who says the words that are drawn to a screen reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// They do, as this.
    As(Role),
    /// The node they are part of ([`Stage::touch`]) has said them already.
    By(Id),
    /// Somebody else has ([`Stage::says`]).
    Not,
}

/// What something is for a screen reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Words,
    Heading,
    Picture,
}

/// One thing to draw.
#[derive(Clone, Copy, Debug)]
pub enum Paint<'a> {
    /// A ground with a line of that width inside its edge. While it is the plate of the node with
    /// that id ([`Stage::touch`]), a hand over it and on it shows on its colour.
    Plate {
        rect: Rect,
        round: Round,
        fill: Color,
        of: Option<Id>,
        edge: Option<(f32, Color)>,
    },
    /// One point high, between two places at the same height.
    Line {
        from: Pos,
        to: Pos,
        color: Color,
    },
    Disc {
        center: Pos,
        radius: f32,
        color: Color,
    },
    /// Where [`look::words_at`] puts them in `rect`; the whole of them under the pointer when they
    /// are cut.
    Words {
        words: Words<'a>,
        rect: Rect,
        is_centred: bool,
        said: Said,
    },
    /// A section's title, from the top left of `rect`.
    Title {
        text: &'a str,
        rect: Rect,
    },
    /// The app's icon, as large as `side`; a plain ring for a name the app does not know. Where it
    /// `may_be_sign` and is the name of a clip's moment, it is drawn as the filmstrip has it, in the
    /// moment's colour unless a tone says another.
    Icon {
        icon: &'a Icon,
        center: Pos,
        side: f32,
        color: Color,
        may_be_sign: bool,
    },
    /// Cut to `rect` without changing its shape; the first letters of `name` where there is none.
    Picture {
        picture: &'a Picture,
        rect: Rect,
        round: Round,
        name: &'a str,
    },
    /// As large as fits into `rect`, in the middle of it.
    Drawing {
        drawing: &'a Drawing,
        rect: Rect,
    },
    /// The app's small rounded word, `is_marked` while it is selected or a hand is over it.
    Chip {
        text: &'a str,
        icon: Option<&'a Icon>,
        tone: Tone,
        rect: Rect,
        is_marked: bool,
    },
    /// How far something is; without a number it only runs. `name` may be empty.
    Bar {
        part: Option<f32>,
        rect: Rect,
        name: &'a str,
    },
    /// The place of content that is on its way.
    Skeleton {
        rect: Rect,
        round: Round,
    },
    /// A code to scan, for the node `id`. `name` may be empty.
    Code {
        data: &'a str,
        rect: Rect,
        id: Id,
        name: &'a str,
    },
}

/// A node a hand can do something with.
#[derive(Clone, Copy, Debug)]
pub struct Reach<'d> {
    pub node: &'d Node,
    pub id: Id,
    pub rect: Rect,
    /// A click on it does something, else it only has a tooltip, a menu, or is dragged.
    pub is_clickable: bool,
    pub is_selected: bool,
}

impl<'d> Reach<'d> {
    /// The reach of `node`, `None` when no hand does anything with it.
    pub(crate) fn of(node: &'d Node, id: Id, rect: Rect, is_selected: bool) -> Option<Self> {
        let look = &node.look;
        let is_clickable = is_clickable(node);
        let answers = is_clickable
            || !look.menu.is_empty()
            || look.drags.is_some()
            || look.takes.is_some()
            || !look.hint.is_empty()
            || look.disabled_because.is_some();
        answers.then_some(Self { node, id, rect, is_clickable, is_selected })
    }

    /// What a screen reader calls it.
    pub fn name(&self) -> Cow<'d, str> {
        look::name_of(self.node)
    }
}

/// What the user did with something in this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touch {
    pub is_hovered: bool,
    /// Let go over it, or Enter or Space on it.
    pub is_clicked: bool,
    /// The second of two clicks.
    pub is_double_clicked: bool,
}

/// A handle between two parts side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    /// Where the hand takes it.
    pub rect: Rect,
    /// The width of the first part, its least and its most, and the one a double click gives back.
    pub width: f32,
    pub least: f32,
    pub most: f32,
    pub usual: f32,
}
