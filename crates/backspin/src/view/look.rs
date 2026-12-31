//! How a widget stands and looks: what follows any of them.

use backspin_contract::drawing::Drawing;
use backspin_contract::view::{Align, Dist, Icon, Kind, Length, Pads, Room, Tone, Weight};

use super::area::Area;
use super::style::named;
use super::{IntoView, View};
use crate::settings::Secret;

/// Points and nothing more.
fn plain(own: &Length) -> Option<f32> {
    (!own.is_share && own.to.follows.is_none()).then_some(own.to.at)
}

impl<V> View<V> {
    /// Between its children: `.gap(Space::Small)`, `.gap(6.0)`.
    #[must_use]
    pub fn gap(mut self, gap: impl Into<Dist>) -> Self {
        let gap = gap.into();
        self.look.gap = named(gap);
        self.set_room(|room| room.gap = named(gap).is_none().then_some([gap; 2]));
        self
    }

    /// Around its children: `.pad(Space::Large)`, `.pad(Pads::of(12.0, 6.0))`.
    #[must_use]
    pub fn pad(mut self, pad: impl Into<Pads>) -> Self {
        let pad = pad.into();
        let space = named(pad.top).filter(|_| Pads::from(pad.top) == pad);
        self.look.pad = space;
        self.set_room(|room| room.pad = space.is_none().then_some(pad));
        self
    }

    /// Changes its room, which it only has once something says more than the older words can.
    fn set_room(&mut self, change: impl FnOnce(&mut Room)) {
        let mut room = self.look.room.take().unwrap_or_default();
        change(&mut room);
        self.look.room = (*room != Room::default()).then_some(room);
    }

    /// Where its children stand across the direction they run in.
    #[must_use]
    pub fn align(mut self, align: Align) -> Self {
        self.look.align = align;
        self
    }

    /// Takes the space left over.
    #[must_use]
    pub fn grow(mut self) -> Self {
        self.look.grow = 1.0;
        self
    }

    /// In points, `.width(240.0)`, or a share of the room it is given, `.width(share(0.5))`.
    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        let width = width.into();
        self.look.width = plain(&width);
        self.set_room(|room| room.width = plain(&width).is_none().then_some(width));
        self
    }

    /// As [`View::width`].
    #[must_use]
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        let height = height.into();
        self.look.height = plain(&height);
        self.set_room(|room| room.height = plain(&height).is_none().then_some(height));
        self
    }

    /// No wider than this, in points.
    #[must_use]
    pub fn max_width(mut self, width: f32) -> Self {
        self.look.max_width = Some(width);
        self
    }

    /// A square of this side, for a picture or an icon.
    #[must_use]
    pub fn size(self, side: f32) -> Self {
        self.width(side).height(side)
    }

    /// What its colour says: `.tone(Tone::Good)`.
    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.look.tone = tone;
        self
    }

    /// Bolder.
    #[must_use]
    pub fn strong(mut self) -> Self {
        self.look.is_strong = true;
        self
    }

    /// One step back, for words that matter less.
    #[must_use]
    pub fn muted(mut self) -> Self {
        self.look.is_muted = true;
        self
    }

    /// Digits of one width, for numbers that stand below each other.
    #[must_use]
    pub fn number(mut self) -> Self {
        self.look.is_number = true;
        self
    }

    /// A picture as a circle.
    #[must_use]
    pub fn round(mut self) -> Self {
        self.look.is_round = true;
        self
    }

    /// One line, cut with an ellipsis when it is too long.
    #[must_use]
    pub fn one_line(mut self) -> Self {
        self.look.is_one_line = true;
        self
    }

    /// Looks picked, for a row or a card among others.
    #[must_use]
    pub fn selected(mut self, is_selected: bool) -> Self {
        self.look.is_selected = is_selected;
        self
    }

    /// The other words a button has at times, so that it is as wide as the longest from the start.
    #[must_use]
    pub fn room_for(mut self, others: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.look.room_for = others.into_iter().map(Into::into).collect();
        self
    }

    /// The secrets a click on it keeps before its handler runs, as they stand in this view's
    /// [`secret_field`](super::secret_field)s: all of them or, while one is empty, none.
    #[must_use]
    pub fn keeps<'s>(mut self, secrets: impl IntoIterator<Item = &'s Secret>) -> Self {
        self.look.keeps = secrets.into_iter().map(Secret::name).collect();
        self
    }

    /// The button at the end of a [`message`](super::message) that does something about it.
    #[must_use]
    pub fn fix(mut self, button: impl IntoView) -> Self {
        self.children.push(button.into_view());
        self
    }

    /// Quieter words at the end of a [`meter`](super::meter): `3 of 12`.
    #[must_use]
    pub fn detail(mut self, words: impl Into<String>) -> Self {
        if let Kind::Meter { detail, .. } = &mut self.kind {
            *detail = words.into();
        }
        self
    }

    /// Cannot be used, and says why. Empty where something beside it says so.
    #[must_use]
    pub fn disabled(mut self, because: impl Into<String>) -> Self {
        self.look.disabled_because = Some(because.into());
        self
    }

    /// The same while `is_so`: `.disabled_if(self.is_busy.get(), t!("busy"))`.
    #[must_use]
    pub fn disabled_if(self, is_so: bool, because: impl Into<String>) -> Self {
        if is_so { self.disabled(because) } else { self }
    }

    /// Its tooltip; what a screen reader says of an icon or a picture.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.look.hint = hint.into();
        self
    }

    /// What a screen reader says in place of its words: `All tags` on a button `All`.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.look.name = name.into();
        self
    }

    /// The icon of a button, a chip, a menu, an item or a field.
    #[must_use]
    #[track_caller]
    pub fn icon(mut self, icon: Icon) -> Self {
        if let Kind::Button { icon: held, .. }
        | Kind::Chip { icon: held, .. }
        | Kind::Menu { icon: held, .. }
        | Kind::Item { icon: held, .. }
        | Kind::Tick { icon: held, .. }
        | Kind::Sentence { icon: held, .. }
        | Kind::Field { icon: held, .. } = &mut self.kind
        {
            *held = Some(icon);
        } else {
            self.misused(
                "icon",
                "`button`, `chip`, `menu`, `item`, `tick`, `sentence` and `field`",
            );
        }
        self
    }

    /// The one button that matters here.
    #[must_use]
    #[track_caller]
    pub fn primary(self) -> Self {
        self.weight(Weight::Primary)
    }

    /// A button without a surface until the pointer is over it.
    #[must_use]
    #[track_caller]
    pub fn quiet(self) -> Self {
        self.weight(Weight::Quiet)
    }

    /// A button that takes something away for good.
    #[must_use]
    #[track_caller]
    pub fn danger(self) -> Self {
        self.weight(Weight::Danger)
    }

    #[track_caller]
    fn weight(mut self, own: Weight) -> Self {
        if let Kind::Button { weight, .. } = &mut self.kind {
            *weight = own;
        } else {
            self.misused("primary/quiet/danger", "`button(..)`");
        }
        self
    }

    /// It is at work: a button turns, and `.when(Busy, ..)` holds.
    #[must_use]
    pub fn busy(mut self, is_busy: bool) -> Self {
        match &mut self.kind {
            Kind::Button { is_busy: held, .. } => *held = is_busy,
            _ => self.look.is_busy = is_busy,
        }
        self
    }

    /// It can be read, marked and copied, and not changed.
    #[must_use]
    pub fn read_only(mut self) -> Self {
        self.look.is_read_only = true;
        self
    }

    /// What scrolls around it goes to where it is seen, once, when this begins to be true.
    #[must_use]
    pub fn comes_into_view(mut self, now: bool) -> Self {
        self.look.comes_into_view = now;
        self
    }

    /// The place of a [`super::tick`] among its kind: the app gives neighbours different colours.
    #[must_use]
    #[track_caller]
    pub fn hue(mut self, place: u32) -> Self {
        if let Kind::Tick { hue, .. } = &mut self.kind {
            *hue = Some(place);
        } else {
            self.misused("hue", "`tick(..)`");
        }
        self
    }

    /// Why a [`super::tick`] is on without the user, `Auto`: it cannot be switched then.
    #[must_use]
    #[track_caller]
    pub fn by_itself(mut self, reason: impl Into<String>) -> Self {
        if let Kind::Tick { by_itself, .. } = &mut self.kind {
            *by_itself = reason.into();
        } else {
            self.misused("by_itself", "`tick(..)`");
        }
        self
    }

    /// Its key, `Ctrl+Z`: it does what a click does, in `app.player_details`.
    #[must_use]
    pub fn shortcut(mut self, key: impl Into<String>) -> Self {
        self.look.key = key.into();
        self
    }

    /// What its key does, as the player's list of keys says it: `Add to collection`.
    #[must_use]
    pub fn listed_as(mut self, does: impl Into<String>) -> Self {
        self.look.key_does = does.into();
        self
    }

    /// Stands alone in its place for as long as this says so: the root of a view in which the
    /// user opened a list to find something in.
    #[must_use]
    pub fn alone(mut self, is_alone: bool) -> Self {
        self.look.is_alone = is_alone;
        self
    }

    /// Clips in one line that scrolls sideways.
    #[must_use]
    #[track_caller]
    pub fn in_one_line(mut self) -> Self {
        if let Kind::Clips { in_one_line, .. } = &mut self.kind {
            *in_one_line = true;
        } else {
            self.misused("in_one_line", "`clip_grid(..)`");
        }
        self
    }

    /// A place in a [`drawing`](super::drawing) that can do what a view can: it has a look with
    /// states, is clicked and dragged, and has a name. It lies over what is drawn before it.
    ///
    /// ```ignore
    /// drawing(map).area("a", |area| {
    ///     area.polygon(SITE_A).fill(Tone::Accent).named("Site A").on_click(Self::site)
    /// })
    /// ```
    #[must_use]
    #[track_caller]
    pub fn area(mut self, key: impl ToString, make: impl FnOnce(Area) -> Area) -> Self {
        let own = make(Area::new(key)).into_shape(&mut self.handlers);
        self.draw("area", |drawing| drawing.shapes.push(own));
        self
    }

    /// More shapes, over what a [`drawing`](super::drawing) has so far.
    #[must_use]
    #[track_caller]
    pub fn draws(mut self, drawing: Drawing) -> Self {
        self.draw("draws", |held| held.shapes.extend(drawing.shapes));
        self
    }

    /// The points of a [`drawing`](super::drawing) are spread over the whole room it is given,
    /// across and down each by itself, while lines, letters and icons keep their size: a chart as
    /// wide as its card.
    #[must_use]
    #[track_caller]
    pub fn spread_out(mut self) -> Self {
        self.draw("spread_out", |drawing| drawing.is_spread = true);
        self
    }

    #[track_caller]
    fn draw(&mut self, word: &str, change: impl FnOnce(&mut Drawing)) {
        if let Kind::Drawing(own) = &mut self.kind {
            change(own);
        } else {
            self.misused(word, "`drawing(..)`");
        }
    }

    /// The parts of a [`split`](super::split) stand below each other.
    #[must_use]
    #[track_caller]
    pub fn split_down(mut self) -> Self {
        if let Kind::Split { is_down, .. } = &mut self.kind {
            *is_down = true;
        } else {
            self.misused("split_down", "`split(..)`");
        }
        self
    }

    /// The least either part of a [`split`](super::split) has, in points.
    #[must_use]
    #[track_caller]
    pub fn at_least(mut self, first: f32, second: f32) -> Self {
        if let Kind::Split { least, .. } = &mut self.kind {
            *least = [first, second];
        } else {
            self.misused("at_least", "`split(..)`");
        }
        self
    }
}
