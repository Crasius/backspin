//! What a card, a group and the timeline show.

use std::collections::BTreeMap;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Moment, Span};
use backspin_contract::drawing::Drawing;
use backspin_contract::layer::Drawn;
use backspin_contract::message::Level;
use backspin_contract::place::{Badge, Card, NamedPicture};
use backspin_contract::view::{Icon, Picture, Tone};
use backspin_contract::{decode, encode};
use serde::de::DeserializeOwned;

use crate::action::Handler;
use crate::run;
use crate::view::{Entry, IntoView, View, entries};

/// The frame an overlay paints, in the pixels it has on the screen or in the video.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub at: Span,
    pub width: f32,
    pub height: f32,
    /// The rest of how it is to be drawn: the size of a point, the values of its look, its pieces.
    pub drawn: Rc<Drawn>,
}

impl Frame {
    /// The values of the look the user chose ([`Layer::looks`]) as a struct of the add-on's own:
    /// its fields are their keys.
    ///
    /// [`Layer::looks`]: backspin_contract::layer::Layer::looks
    pub fn look<T: DeserializeOwned + Default>(&self) -> T {
        decode(&encode(&self.drawn.values)).unwrap_or_else(|error| {
            run::say_once(Level::Warning, "look", &format!("The look does not read: {error}"));
            T::default()
        })
    }
}

/// The clips of each key, in the order of its first clip.
pub(super) fn grouped(
    clips: &[Clip],
    key: impl Fn(&Clip) -> Option<String>,
) -> Vec<(String, Vec<&Clip>)> {
    let mut groups: Vec<(String, Vec<&Clip>)> = Vec::new();
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    for clip in clips {
        let Some(key) = key(clip) else { continue };
        let place = *places.entry(key.clone()).or_insert(groups.len());
        match groups.get_mut(place) {
            Some((_, own)) => own.push(clip),
            None => groups.push((key, vec![clip])),
        }
    }
    groups
}

/// What stands over a group of clips on the wall ([`Setup::wall`](super::Setup::wall)). It has one
/// form for every game, so a wall of several games stays calm. Over a single clip there is no
/// heading: its title and line stand on the card.
///
/// ```ignore
/// Heading::new(&own.champion)
///     .picture(asset(format!("pictures/{}.png", own.champion)))
///     .line(format!("{} · {}", own.queue, own.length))
///     .chip(if own.won { "Victory" } else { "Defeat" }, if own.won { Tone::Good } else { Tone::Bad })
/// ```
#[derive(Default)]
pub struct Heading {
    drawn: backspin_contract::place::Heading,
    single_game_view: Option<View>,
    menu: Vec<Entry>,
    in_one_line: bool,
}

impl Heading {
    pub fn new(title: impl Into<String>) -> Self {
        let mut own = Self::default();
        own.drawn.title = title.into();
        own
    }

    /// Before the title.
    #[must_use]
    pub fn picture(mut self, picture: Picture) -> Self {
        self.drawn.picture = Some(picture);
        self
    }

    /// Quieter words behind the title.
    #[must_use]
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.drawn.line = line.into();
        self
    }

    /// A short word with a tone.
    #[must_use]
    pub fn chip(mut self, text: impl Into<String>, tone: Tone) -> Self {
        self.drawn.chips.push(Badge { text: text.into(), tone, ..Badge::default() });
        self
    }

    /// A small picture at the end, with its name.
    #[must_use]
    pub fn small_picture(mut self, picture: Picture, name: impl Into<String>) -> Self {
        self.drawn.pictures.push(NamedPicture { picture, name: name.into() });
        self
    }

    /// A small drawing at the end, 96 by 24 points: how a score went, how close a match was.
    /// `Drawing::new(96.0, 24.0).line(points, 2.0, Tone::Accent)`
    #[must_use]
    pub fn drawing(mut self, drawing: Drawing) -> Self {
        self.drawn.drawing = Some(drawing);
        self
    }

    /// A view of your own in place of the whole heading, while only this game is on the wall.
    /// Among other games the title and what stands beside it are shown all the same.
    #[must_use]
    pub fn single_game_view(mut self, view: impl IntoView) -> Self {
        self.single_game_view = Some(view.into_view());
        self
    }

    /// Its menu.
    #[must_use]
    pub fn menu(mut self, entries: impl IntoIterator<Item = Entry>) -> Self {
        self.menu.extend(entries);
        self
    }

    /// Its clips in one line that scrolls sideways.
    #[must_use]
    pub fn clips_in_one_line(mut self) -> Self {
        self.in_one_line = true;
        self
    }

    pub(super) fn into_group(
        self,
        key: String,
        clips: Vec<ClipId>,
        handlers: &mut Vec<Handler>,
    ) -> backspin_contract::place::Group {
        let mut heading = self.drawn;
        heading.single_game_view =
            self.single_game_view.map(|view| Box::new(view.into_node(handlers)));
        let menu = entries(self.menu, handlers);
        backspin_contract::place::Group { key, clips, heading, in_one_line: self.in_one_line, menu }
    }
}

/// A small mark with an icon: `badge(Icon::STAR).hint("Best of the day")`.
pub fn badge(icon: Icon) -> Badge {
    Badge { icon: Some(icon), ..Badge::default() }
}

/// Something on the timeline ([`Setup::moments`](super::Setup::moments),
/// [`Setup::lane`](super::Setup::lane)).
///
/// ```ignore
/// Mark::on(moment).label("Triple kill").detail(column(kills.iter().map(Self::kill)))
/// ```
pub struct Mark {
    moment: Moment,
    detail: Option<View>,
}

impl Mark {
    /// A moment of its own.
    pub fn new(kind: impl Into<String>, at: Span) -> Self {
        let moment = Moment { kind: kind.into(), at, ..Moment::default() };
        Self { moment, detail: None }
    }

    /// More about a moment the clip has.
    pub fn on(moment: &Moment) -> Self {
        Self { moment: moment.clone(), detail: None }
    }

    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.moment.label = label.into();
        self
    }

    /// How long it goes on.
    #[must_use]
    pub fn lasts(mut self, length: Span) -> Self {
        self.moment.length = length;
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.moment.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.moment.tone = tone;
        self
    }

    /// Stands below the preview while the pointer rests on it.
    #[must_use]
    pub fn detail(mut self, view: impl crate::view::IntoView) -> Self {
        self.detail = Some(view.into_view());
        self
    }

    pub(super) fn into_mark(self, handlers: &mut Vec<Handler>) -> backspin_contract::place::Mark {
        let detail = self.detail.map(|view| view.into_node(handlers));
        backspin_contract::place::Mark { moment: self.moment, detail }
    }
}

/// What an add-on says on a clip's card ([`Setup::card`](super::Setup::card)):
/// `CardFace::new().title("Ace").badge(badge(Icon::TROPHY))`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardFace(pub(crate) Card);

impl CardFace {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stands in the place of the title when the user gave the clip none.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.0.title = title.into();
        self
    }

    /// The second line.
    #[must_use]
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.0.line = line.into();
        self
    }

    /// A mark in the picture's corner.
    #[must_use]
    pub fn badge(mut self, badge: Badge) -> Self {
        self.0.badges.push(badge);
        self
    }

    /// A small round picture before the words.
    #[must_use]
    pub fn picture(mut self, picture: Picture) -> Self {
        self.0.picture = Some(picture);
        self
    }
}
