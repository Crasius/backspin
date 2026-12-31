//! What a painter gives a view: letters, pixels and hands.

use std::any::Any;
use std::borrow::Cow;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Shape;
use backspin_contract::link::Cause;
use backspin_contract::view::{
    Cursor, Icon, Keys, Letters as Set, Look, Node, Picture, Played, PlayerNow, Reaction, Scrolls,
    Shows, Steer, TextStyle, Tone, Value, WordLine,
};

use crate::alive::World;
use crate::geometry::{Pos, Rect, Size};
use crate::hands::Event;
use crate::hands::above::Floating;
use crate::hands::drops::Carried;
use crate::id::Id;
use crate::look;
use crate::paint::surface::{Frame, Group, Rgba, Surface};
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

    /// Where the pieces of `words` stand when they are drawn in `rect`: each by its place among
    /// them, once for every line it is on.
    fn pieces(
        &mut self,
        on: &Self::Floor,
        words: &Words<'_>,
        rect: Rect,
        is_centred: bool,
    ) -> Vec<(usize, Rect)>;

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

    /// Whether a place for somebody else's content, as [`Kind::Region`] and [`Kind::Original`], or
    /// what a [`Kind::Item`] folds below it scrolls in a room that is lower than it
    /// ([`View::gives_way`]). A painter that shows only what its owner put there, and folds nothing,
    /// keeps this answer.
    ///
    /// [`Kind::Item`]: backspin_contract::view::Kind::Item
    /// [`Kind::Region`]: backspin_contract::view::Kind::Region
    /// [`Kind::Original`]: backspin_contract::view::Kind::Original
    fn own_gives_way(view: &mut View<'d, Self>, on: &Self::Floor, node: &'d Node) -> bool {
        node.children.iter().any(|child| view.gives_way(on, child))
    }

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

    /// What one of the theme's colours is.
    fn tint(&self, own: Color) -> Rgba;

    /// What a colour of an add-on is in the user's theme. The core has asked itself already what
    /// [`Hue::Ink`](backspin_contract::drawing::Hue::Ink) is; here it is the theme's words.
    fn color(&self, own: backspin_contract::drawing::Color) -> Rgba;

    /// Calls `then` once with a floor on which all that is drawn turns, grows, moves and fades as one
    /// ([`Group`]). What stands there is touched where the core says, whatever is done to it. While
    /// its opacity is zero the pointer finds none of the painter's own controls in it either, and
    /// the keyboard still does.
    fn group(
        view: &mut View<'d, Self>,
        on: &mut Self::Floor,
        group: &Group,
        then: impl FnOnce(&mut View<'d, Self>, &mut Self::Floor),
    );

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

    /// Scrolls in a room: asks `long` how high all of it is at the width it leaves beside its bar, or
    /// how wide where it scrolls across, and calls `draw` once with all of that, wherever it was
    /// scrolled to.
    fn scroll(
        view: &mut View<'d, Self>,
        on: &mut Self::Floor,
        scroll: Scrolled<'_>,
        long: impl FnOnce(&mut View<'d, Self>, &Self::Floor, f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut Self::Floor, Rect),
    );

    /// What of this floor is on the screen, or may be.
    fn seen(&self, on: &Self::Floor) -> Rect;

    /// All of the window the view is in.
    fn window(&self, on: &Self::Floor) -> Rect;

    /// Calls `then` once with a floor over all others, the hand's too where it takes any.
    fn above(
        view: &mut View<'d, Self>,
        on: &mut Self::Floor,
        floating: Floating,
        then: impl FnOnce(&mut View<'d, Self>, &mut Self::Floor),
    );

    /// Whether the user closes it in this frame: Escape, or a press beside it and its anchor.
    fn closes(&mut self, on: &Self::Floor, floating: Floating) -> bool;

    // Hands.

    /// What the user does in this frame with the node of `reach`, which stands under everything
    /// drawn after it. The painter also gives what its look has for every painter alike: the
    /// tooltip, the menu, the drag that begins there ([`Look::drags`]), its name for a screen reader
    /// ([`Reach::name`]) and
    /// what it is there ([`Reach::is`]). One without hands answers with nothing.
    fn touch(&mut self, on: &mut Self::Floor, reach: &Reach<'d>) -> Touch;

    /// What the hand carries over the app, if this view has anything to do with it
    /// ([`Carried::is_of`]). Who takes it and how the view looks meanwhile is the core's; once the
    /// view is drawn the painter asks it what comes of a drop ([`View::lands`]).
    fn carried(&self, on: &Self::Floor) -> Option<Arc<Carried>>;

    /// What the pointer did since the last frame, in its order. The core asks once a frame, and only
    /// for a view that has more to say about hands than a click.
    fn events(&mut self, on: &Self::Floor) -> Vec<Event>;

    /// Where the pointer is.
    fn pointer(&self, on: &Self::Floor) -> Option<Pos>;

    /// Whether nothing of another floor lies over this one at `at`: a popup, another window.
    fn is_free(&self, on: &Self::Floor, at: Pos) -> bool;

    /// Whether Ctrl, Shift and Alt are down.
    fn keys(&self, on: &Self::Floor) -> Keys;

    /// Whether `key`, in the form of [`backspin_contract::keys`] without what is held with it, was
    /// pressed in this frame while nobody types it, and `takes` says yes to what is held: then
    /// nobody else gets it.
    fn key(&mut self, on: &Self::Floor, key: &str, takes: &dyn Fn(Keys) -> bool) -> Option<Keys>;

    /// `key` belongs to what has the keyboard, where `takes` says yes to what is held: whoever is asked for
    /// it before the view is drawn again leaves it to the view.
    fn keeps(&mut self, _: &Self::Floor, _key: &str, _takes: &dyn Fn(Keys) -> bool) {}

    /// Whether the view is a page: its outermost node hears its keys without having the keyboard, so it is no
    /// stop for Tab.
    fn is_page(&self) -> bool {
        false
    }

    /// Whether a page hears `key` while nothing in it has the keyboard: nothing stands over it, and what else
    /// has the keyboard has no use for the key.
    fn page_hears(&self, _: &Self::Floor, _key: &str) -> bool {
        false
    }

    /// Where what has the keyboard stands, if it is on this floor, and whether the user moves with
    /// it: when the app draws its ring.
    fn focus(&self, on: &Self::Floor) -> Option<(Rect, bool)>;

    /// Whether the node touched as `id` ([`Self::touch`]) has the keyboard.
    fn has_focus(&self, on: &Self::Floor, id: Id) -> bool;

    /// Gives it the keyboard.
    fn focus_on(&mut self, on: &Self::Floor, id: Id);

    /// The pointer looks like this, for this frame.
    fn cursor(&mut self, on: &Self::Floor, own: Cursor);

    /// Scrolls what stands around this floor until `rect` is seen.
    fn scroll_to(&mut self, on: &mut Self::Floor, rect: Rect);

    /// The handle between two parts; what the user made of [`Slide::first`], or that.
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

    /// What is around the view in this frame.
    fn world(&self, on: &Self::Floor) -> World;

    /// Draws the view again in so many seconds, or in the next frame.
    fn again(&mut self, on: &Self::Floor, seconds: f64);

    /// A number in the user's language, with so many digits behind the point.
    fn number(&self, own: f64, digits: u8) -> String;

    /// What stands between a number and its decimals in the user's language.
    fn point(&self) -> char;

    /// Sends the add-on its own number of what happened, with what goes with it and who caused it.
    fn send(&mut self, action: u32, value: Value, cause: Cause);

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

    /// Whether the user selected this clip.
    fn is_picked(&self, clip: ClipId) -> bool;

    /// How the player called `key`, of which the view says `own`, is in this frame. What
    /// [`Stage::steers`] had it do is so from then on. A painter without players keeps this answer: the
    /// time that goes by plays them, and their pictures stand.
    fn player(&mut self, _key: &str, _own: &Played) -> Option<PlayerNow> {
        None
    }

    /// Has that player do something.
    fn steers(&mut self, _key: &str, _own: &Played, _to: Steer) {}

    /// The view as it was drawn changes when that player's time passes one of `at`, in seconds, and else not
    /// for as long as it plays.
    fn watches(&mut self, _key: &str, _own: &Played, _at: Vec<f64>) {}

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
    /// Where they are not all set alike: these, one after the other, and `text` is empty.
    pub pieces: &'a [Piece<'a>],
    pub letters: Letters,
    /// What is said of them beyond that; the size of a piece is its own.
    pub set: Set,
    pub is_strong: bool,
    /// One line, cut with an ellipsis; else they go on in the next.
    pub is_one_line: bool,
    pub color: Color,
}

impl<'a> Words<'a> {
    /// One line, all of it set alike.
    pub fn of(text: &'a str, letters: Letters, color: Color) -> Self {
        let (is_strong, is_one_line, set) = (false, true, Set::default());
        Self { text, pieces: &[], letters, set, is_strong, is_one_line, color }
    }
}

/// Words set in their own way among others.
#[derive(Clone, Debug)]
pub struct Piece<'a> {
    pub text: Cow<'a, str>,
    /// Before them ([`look::PIECE_ICON`]).
    pub icon: Option<&'a Icon>,
    pub color: Color,
    /// Behind them, with round corners ([`look::PIECE_PAD`]).
    pub fill: Option<Rgba>,
    pub set: Set,
    pub line: Option<WordLine>,
    /// They have the room of this, the widest they come to while they run, and stand at its start;
    /// empty for their own.
    pub widest: String,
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
    /// The page.
    Ground,
    /// One the core has found already.
    Own(Rgba),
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
    None,
    /// A small picture's.
    Tile,
    Small,
    /// A button's, and those of a plate and a picture.
    Control,
    /// A card's.
    Medium,
    /// As round as can be.
    Full,
    /// The add-on's own, in points: top left, top right, bottom right, bottom left.
    Own([u8; 4]),
}

impl Round {
    /// The radius in points; of the top left corner where each has its own.
    pub const fn radius(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Tile => 4.0,
            Self::Small => 6.0,
            Self::Control => 8.0,
            Self::Medium => 10.0,
            Self::Full => 255.0,
            Self::Own([own, ..]) => own as f32,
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
    /// The ground of one of the cards that stand over the app, with its shadow.
    Card {
        rect: Rect,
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
    /// Shapes of a drawing, which end at the edges of `frame`. A [`Shape::Part`] is not among them:
    /// the core draws it as a [`Self::Surface`] and what is in it. `ink` is what
    /// [`Hue::Ink`](backspin_contract::drawing::Hue::Ink) stands for in them.
    Shapes {
        shapes: &'a [Shape],
        frame: Frame,
        ink: Rgba,
    },
    /// A form with a ground, a line and a shade of the add-on's own.
    Surface(&'a Surface),
    /// What the app shows by itself on the surface of the node `of` ([`Stage::touch`]): its ring
    /// while the user moves with the keyboard, and where `is_felt` the hand over it and on it.
    Felt {
        rect: Rect,
        corners: [f32; 4],
        of: Id,
        is_felt: bool,
    },
    /// The app's small rounded word, `is_marked` while it is selected or a hand is over it.
    Chip {
        text: &'a str,
        icon: Option<&'a Icon>,
        tone: Tone,
        rect: Rect,
        is_marked: bool,
    },
    /// How far something is; without a number it only runs. `name` may be empty. The theme's accent
    /// where it names no colour.
    Bar {
        part: Option<f32>,
        rect: Rect,
        name: &'a str,
        color: Option<Rgba>,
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

/// Something a hand can do something with: a node, or a part of a drawing.
#[derive(Clone, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each says something of its own")]
pub struct Reach<'d> {
    pub look: &'d Look,
    pub on: &'d [Reaction],
    /// The words of its tooltip.
    pub hint: &'d str,
    pub id: Id,
    /// Where it is seen, or the box around that.
    pub rect: Rect,
    /// A click on it does something, else it only has a tooltip, a menu, or is dragged.
    pub is_clickable: bool,
    pub is_selected: bool,
    /// Whether the pointer finds it, for a form that does not fill its box; one it does not find
    /// still has the keyboard and a name.
    pub is_under: bool,
    /// Tab stops at it.
    pub is_stop: bool,
    /// It takes the wheel in this frame, and what scrolls around it does not.
    pub takes_wheel: bool,
    /// While it has the keyboard these arrows are its own.
    pub arrows: Arrows,
    pub is: Is,
    /// What a screen reader calls it.
    pub name: Cow<'d, str>,
}

/// Which arrows of the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrows {
    /// Left and Right.
    pub across: bool,
    /// Up and Down.
    pub down: bool,
}

/// What something is for a screen reader, and what it says there.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Is {
    #[default]
    Button,
    Link,
    /// On, off, or on for some.
    Switch(Option<bool>),
    /// One of several.
    Choice(bool),
    /// A number between two others, in the words a user reads.
    Number {
        at: f64,
        least: f64,
        most: f64,
        step: f64,
        words: String,
    },
    /// A place on a surface, in the words a user reads.
    Place {
        words: String,
    },
    /// Something with a name that does nothing by itself.
    Words,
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
            || look.disabled_because.is_some()
            || !look.hands.is_empty()
            || look.does.is_some();
        answers.then(|| Self {
            look,
            on: &node.on,
            hint: &look.hint,
            id,
            rect,
            is_clickable,
            is_selected,
            is_under: true,
            // The arrows move what can be dragged.
            is_stop: is_clickable || look.drags.is_some(),
            takes_wheel: false,
            arrows: Arrows::default(),
            is: Is::Button,
            name: look::name_of(node),
        })
    }
}

/// What the user did with something in this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each says something of its own")]
pub struct Touch {
    pub is_hovered: bool,
    /// Let go over it, or Enter or Space on it.
    pub is_clicked: bool,
    /// The second of two clicks.
    pub is_double_clicked: bool,
    /// Somebody clicks it without a hand and a key: a screen reader.
    pub is_asked: bool,
}

/// A room that scrolls.
#[derive(Clone, Copy, Debug)]
pub struct Scrolled<'a> {
    /// The node, whose floor it is.
    pub id: Id,
    pub rect: Rect,
    pub how: Scrolls,
    /// Where it comes to rest, how far along the way it scrolls, for one that snaps.
    pub stops: &'a [f32],
}

/// A handle between two parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    /// Where the hand takes it.
    pub rect: Rect,
    /// The first part is above the second, and it is its height that changes.
    pub is_down: bool,
    /// The width of the first part, its least and its most, and the one a double click gives back.
    pub first: f32,
    pub least: f32,
    pub most: f32,
    pub usual: f32,
}
