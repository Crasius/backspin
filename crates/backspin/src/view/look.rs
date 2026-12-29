//! How a widget stands and looks: what follows any of them.

use backspin_contract::view::{Align, Icon, Kind, Space, Tone, Weight};

use super::{IntoView, View};
use crate::settings::Secret;

impl<V> View<V> {
    /// Between its children.
    #[must_use]
    pub fn gap(mut self, gap: Space) -> Self {
        self.look.gap = Some(gap);
        self
    }

    /// Around its children.
    #[must_use]
    pub fn pad(mut self, pad: Space) -> Self {
        self.look.pad = Some(pad);
        self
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

    /// In points.
    #[must_use]
    pub fn width(mut self, width: f32) -> Self {
        self.look.width = Some(width);
        self
    }

    /// In points.
    #[must_use]
    pub fn height(mut self, height: f32) -> Self {
        self.look.height = Some(height);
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
    pub fn detail(mut self, own: impl Into<String>) -> Self {
        if let Kind::Meter { detail, .. } = &mut self.kind {
            *detail = own.into();
        }
        self
    }

    /// Cannot be used, and says why. Empty where something beside it says so.
    #[must_use]
    pub fn disabled(mut self, because: impl Into<String>) -> Self {
        self.look.disabled_because = Some(because.into());
        self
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
    pub fn icon(mut self, own: Icon) -> Self {
        if let Kind::Button { icon, .. }
        | Kind::Chip { icon, .. }
        | Kind::Menu { icon, .. }
        | Kind::Item { icon, .. }
        | Kind::Tick { icon, .. }
        | Kind::Sentence { icon, .. }
        | Kind::Field { icon, .. } = &mut self.kind
        {
            *icon = Some(own);
        }
        self
    }

    /// The one button that matters here.
    #[must_use]
    pub fn primary(self) -> Self {
        self.weight(Weight::Primary)
    }

    /// A button without a surface until the pointer is over it.
    #[must_use]
    pub fn quiet(self) -> Self {
        self.weight(Weight::Quiet)
    }

    /// A button that takes something away for good.
    #[must_use]
    pub fn danger(self) -> Self {
        self.weight(Weight::Danger)
    }

    fn weight(mut self, own: Weight) -> Self {
        if let Kind::Button { weight, .. } = &mut self.kind {
            *weight = own;
        }
        self
    }

    /// A button that is at work.
    #[must_use]
    pub fn busy(mut self, own: bool) -> Self {
        if let Kind::Button { is_busy, .. } = &mut self.kind {
            *is_busy = own;
        }
        self
    }

    /// The place of a [`super::tick`] among its kind: the app gives neighbours different colours.
    #[must_use]
    pub fn hue(mut self, own: u32) -> Self {
        if let Kind::Tick { hue, .. } = &mut self.kind {
            *hue = Some(own);
        }
        self
    }

    /// Why a [`super::tick`] is on without the user, `Auto`: it cannot be switched then.
    #[must_use]
    pub fn by_itself(mut self, own: impl Into<String>) -> Self {
        if let Kind::Tick { by_itself, .. } = &mut self.kind {
            *by_itself = own.into();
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
    pub fn in_one_line(mut self) -> Self {
        if let Kind::Clips { in_one_line, .. } = &mut self.kind {
            *in_one_line = true;
        }
        self
    }
}
