//! The painter's own parts: the app's controls, and what is made of several of them. The core knows
//! what they are beside others; how large and how drawn the painter says.

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Kind, Look, Node, Picture, PlayerPart};

use super::{Gives, Here, Nature, Stands, Widget, least_of_widest, widest};
use crate::id::Id;
use crate::look::{
    APP_PART, LEAST_BLOCK, LEAST_FIELD, LEAST_TABS, PLAY_BUTTON, PLAYER_BAR, PLAYER_STRIP, SURFACE,
};
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::View;

/// The width of what a user searches and files with.
const FIND: f32 = 320.0;
/// How wide a clip of a wall stands in a picture.
const CLIP: f32 = 160.0;

/// One of the app's controls: a button, a switch, a field, a choice.
pub(crate) struct Control {
    /// How narrow it can be; `None` for one that keeps its width.
    least: Option<f32>,
    is_block: bool,
    /// See [`Nature::hugs`].
    hugs: bool,
}

impl Control {
    pub const AS_IT_IS: Self = Self { least: None, is_block: false, hugs: true };
    pub const SELECT: Self = Self { least: Some(LEAST_FIELD), is_block: false, hugs: true };
    pub const TABS: Self = Self { least: Some(LEAST_TABS), is_block: true, hugs: true };

    /// A field; an area of several lines is as wide as the column it stands in.
    pub const fn field(lines: u16) -> Self {
        Self { least: Some(LEAST_FIELD), is_block: lines > 1, hugs: false }
    }
}

impl Widget for Control {
    fn nature(&self, _: &Node) -> Nature {
        let stands = Stands::Control;
        Nature { is_block: self.is_block, is_exact: true, hugs: self.hugs, stands, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        S::own_wide(view, on, node, id)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        let wide = view.wide(on, node, id);
        self.least.map_or(wide, |least| wide.min(least))
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}

/// A line that is switched as a whole, and the button that looks like a search.
pub(crate) struct Tick;

impl Widget for Tick {
    fn nature(&self, _: &Node) -> Nature {
        Nature { stands: Stands::Line, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        FIND
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_BLOCK)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}

/// A field with what it finds, rows to pick from, and small words with a field behind them.
pub(crate) struct Finds {
    /// It can stand alone, and its lines scroll then.
    pub is_finder: bool,
}

impl Widget for Finds {
    fn nature(&self, node: &Node) -> Nature {
        let gives =
            if self.is_finder && node.look.is_alone { Gives::Way } else { Gives::WithParts };
        Nature { gives, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        FIND
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_BLOCK)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}

/// A line that reads as one sentence.
pub(crate) struct Sentence;

impl Widget for Sentence {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        S::own_wide(view, on, node, id)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_BLOCK)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}

/// The list beside the wall: lines of a tree under one of the app's own.
pub(crate) struct Shelf;

impl Widget for Shelf {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        widest(view, on, at)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}

/// Clips as the library shows them.
pub(crate) struct Clips<'a> {
    pub clips: &'a [ClipId],
    pub in_one_line: bool,
}

impl Widget for Clips<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        APP_PART
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_BLOCK)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let picture = |clip: &ClipId| {
            let mut own = Node::from(Kind::Picture(Picture::Clip(*clip)));
            own.look.width = Some(CLIP);
            own
        };
        let kind = if self.in_one_line { Kind::Row } else { Kind::Wrap };
        Some((kind, self.clips.iter().map(picture).collect()))
    }
}

/// A clip's player or a part of it.
pub(crate) struct Player {
    pub clip: ClipId,
    pub part: PlayerPart,
    /// The view steers it; else it is the clip's picture.
    pub is_steered: bool,
}

impl Player {
    fn picture_high(width: f32) -> f32 {
        (width * 9.0 / 16.0).floor()
    }
}

impl Widget for Player {
    fn nature(&self, _: &Node) -> Nature {
        let gives = match self.part {
            PlayerPart::Whole | PlayerPart::Picture => Gives::Way,
            PlayerPart::Strip | PlayerPart::Controls | PlayerPart::PlayButton => Gives::WithParts,
        };
        Nature { gives, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        if self.part == PlayerPart::PlayButton { PLAY_BUTTON } else { APP_PART }
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_BLOCK)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        match self.part {
            PlayerPart::Whole if self.is_steered => Self::picture_high(width) + PLAYER_BAR,
            PlayerPart::Whole | PlayerPart::Picture => Self::picture_high(width),
            PlayerPart::Strip => PLAYER_STRIP,
            PlayerPart::Controls => PLAYER_BAR,
            PlayerPart::PlayButton => PLAY_BUTTON,
        }
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        match self.part {
            PlayerPart::Whole | PlayerPart::Picture => {
                Some((Kind::Picture(Picture::Clip(self.clip)), Vec::new()))
            }
            // Controls are left out of a picture.
            PlayerPart::Strip | PlayerPart::Controls | PlayerPart::PlayButton => None,
        }
    }
}

/// One of the cards that stand over the app. The painter knows what stands in it beside its children.
pub(crate) struct Surface;

impl Widget for Surface {
    fn nature(&self, _: &Node) -> Nature {
        let stands = Stands::Surface;
        Nature { pad: SURFACE, gives: Gives::Way, stands, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        widest(view, on, at)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Card, parts.read()))
    }
}

/// A place whose content is somebody else's: a region with what other add-ons have in it, an area of
/// the app, or what stood there before an add-on wrapped or replaced it. Its children are what
/// stands there while nobody replaces it.
pub(crate) struct Area;

impl Widget for Area {
    fn nature(&self, _: &Node) -> Nature {
        Nature { gives: Gives::AsItIs, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        S::own_wide(view, on, node, id)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        if at.0.children.is_empty() {
            return view.wide(on, at.0, at.1).min(LEAST_BLOCK);
        }
        least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let own = parts.read();
        (!own.is_empty()).then_some((Kind::Column, own))
    }
}
