//! One look over another one, for a part that is made in one place and used in another.

use super::{Look, Room};

/// `later` where it says something.
pub(super) fn put<T>(own: &mut Option<T>, later: Option<T>) {
    if later.is_some() {
        *own = later;
    }
}

/// `later` unless it is what stands there when nobody says anything.
fn put_said<T: Default + PartialEq>(own: &mut T, later: T) {
    if later != T::default() {
        *own = later;
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "it names every part of a look, which is long")]
impl Look {
    /// Lays `later` over it, which another one said of the same thing: what that says counts, the
    /// rest stays. The states of either are those of both, and so is what a hand does.
    #[expect(clippy::too_many_lines, reason = "one line per word of a look")]
    pub fn lay(&mut self, later: Self) {
        let Self {
            gap,
            pad,
            align,
            grow,
            width,
            height,
            max_width,
            tone,
            is_strong,
            is_muted,
            is_number,
            is_round,
            is_one_line,
            is_selected,
            is_renaming,
            disabled_because,
            signs,
            room_for,
            keeps,
            hint,
            name,
            key,
            key_does,
            drags,
            drags_too,
            drags_as,
            takes,
            shows,
            clip,
            menu,
            is_alone,
            paint,
            room,
            when,
            ease,
            appears,
            group,
            hands,
            does,
            above,
            lives,
            invalid_because,
            is_read_only,
            is_busy,
            comes_into_view,
        } = later;
        if let Some(before) = &mut self.room {
            // A room counts before the older words, so it lets go of what they say now.
            let Room { gap: gaps, pad: pads, width: wide, height: high, .. } = &mut **before;
            *gaps = gaps.take().filter(|_| gap.is_none());
            *pads = pads.take().filter(|_| pad.is_none());
            *wide = wide.take().filter(|_| width.is_none());
            *high = high.take().filter(|_| height.is_none());
            before.most_width = before.most_width.filter(|_| max_width.is_none());
            before.grow = before.grow.filter(|_| grow == 0.0);
        }
        put(&mut self.gap, gap);
        put(&mut self.pad, pad);
        put_said(&mut self.align, align);
        put_said(&mut self.grow, grow);
        put(&mut self.width, width);
        put(&mut self.height, height);
        put(&mut self.max_width, max_width);
        put_said(&mut self.tone, tone);
        self.is_strong |= is_strong;
        self.is_muted |= is_muted;
        self.is_number |= is_number;
        self.is_round |= is_round;
        self.is_one_line |= is_one_line;
        self.is_selected |= is_selected;
        self.is_renaming |= is_renaming;
        put(&mut self.disabled_because, disabled_because);
        put(&mut self.signs, signs);
        put_said(&mut self.room_for, room_for);
        put_said(&mut self.keeps, keeps);
        put_said(&mut self.hint, hint);
        put_said(&mut self.name, name);
        put_said(&mut self.key, key);
        put_said(&mut self.key_does, key_does);
        put(&mut self.drags, drags);
        put_said(&mut self.drags_too, drags_too);
        put(&mut self.drags_as, drags_as);
        put(&mut self.takes, takes);
        put(&mut self.shows, shows);
        put(&mut self.clip, clip);
        self.menu.extend(menu);
        self.is_alone |= is_alone;
        if let Some(paint) = paint {
            self.paint.get_or_insert_default().lay(*paint);
        }
        if let Some(room) = room {
            self.room.get_or_insert_default().lay(*room);
        }
        self.when.extend(when);
        put(&mut self.ease, ease);
        put(&mut self.appears, appears);
        put_said(&mut self.group, group);
        self.hands.extend(hands);
        put(&mut self.does, does);
        put(&mut self.above, above);
        self.lives.extend(lives);
        put(&mut self.invalid_because, invalid_because);
        self.is_read_only |= is_read_only;
        self.is_busy |= is_busy;
        self.comes_into_view |= comes_into_view;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Dist, Length, Space, Tone};
    use super::*;

    #[test]
    fn what_is_said_later_counts_and_the_rest_stays() {
        let wide = Length { is_share: true, ..Length::default() };
        let room = Room { width: Some(wide), gap: Some([Dist::Points(3.0); 2]), ..Room::default() };
        let mut look = Look {
            tone: Tone::Good,
            hint: "Won".to_owned(),
            pad: Some(Space::Small),
            room: Some(Box::new(room.clone())),
            ..Look::default()
        };
        look.lay(Look { width: Some(300.0), hint: "Lost".to_owned(), ..Look::default() });
        let mut now = Look { width: Some(300.0), hint: "Lost".to_owned(), ..look.clone() };
        now.room = Some(Box::new(Room { width: None, ..room }));
        assert_eq!(look, now, "the older word for a width is the later one here");
        assert_eq!((look.tone, look.pad), (Tone::Good, Some(Space::Small)));
    }
}
