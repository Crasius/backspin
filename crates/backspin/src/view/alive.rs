//! What a view and an area of a drawing have in common: a look that follows what happens to them,
//! motion, hands, and what opens over them.

use backspin_contract::clip::ClipId;
use backspin_contract::view::{
    Above, Align, Drop as Dropped, Ease, Effect, Gesture, Hand, Held, Look, Motion, On, Refuses,
    Side, Takes, When,
};

use super::hands::Trigger;
use super::live::Flag;
use super::sent::waits;
use super::style::{Painted, Paints, Style};
use super::when::{Changes, Condition};
use super::{IntoView, counted};
use crate::action::{Action, Carried, Handler, Hears, Moved, both, erase_drop, parts};

/// Where the look and the handlers of something stand while it is being made. A number of an action
/// is the place of its handler here, until the tree is put together.
#[doc(hidden)]
pub struct Parts<'a> {
    pub(super) look: &'a mut Look,
    pub(super) handlers: &'a mut Vec<Handler>,
}

pub(super) fn keep(handlers: &mut Vec<Handler>, handler: Handler) -> u32 {
    handlers.push(handler);
    u32::try_from(handlers.len() - 1).unwrap_or(u32::MAX)
}

/// What it takes, for as long as somebody says something about that.
fn takes<A: Alive>(own: &mut A) -> &mut Takes {
    let Parts { look, .. } = own.parts();
    look.takes.get_or_insert_default()
}

/// The items it does not take; `beside` for before and after it alone, or for on it alone.
fn refuses<A: Alive>(
    own: &mut A,
    items: impl IntoIterator<Item = impl ToString>,
    beside: Option<bool>,
    because: impl Into<String>,
) {
    let items: Vec<String> = items.into_iter().map(|item| item.to_string()).collect();
    if !items.is_empty() {
        takes(own).refuses.push(Refuses { items, because: because.into(), beside });
    }
}

fn takes_carried<A: Alive, T: 'static, M: 'static>(own: &mut A, action: impl Hears<T, Carried, M>) {
    let read = |own: Dropped| {
        let (others, spot) = (own.others, own.spot);
        own.item.map(|item| Carried { item, others, spot })
    };
    own.answers(On::Drop, erase_drop(read, action));
}

/// A view, or an [`Area`](super::Area) of a drawing.
pub trait Alive: Painted {
    #[doc(hidden)]
    fn parts(&mut self) -> Parts<'_>;
    #[doc(hidden)]
    fn answers(&mut self, on: On, handler: Handler);

    /// Changes the look for as long as something holds. What waits for the pointer or the keyboard
    /// changes [`Paints`], everything else a whole [`Style`]:
    ///
    /// ```ignore
    /// .when(Hover, |look| look.fill(Color::HOVER))
    /// .when(narrow(520.0) | !Selected, |look| look.gone())
    /// .when(own.is_won, |look| look.edge(Sides::left(3.0), Tone::Good))
    /// ```
    ///
    /// Of several that hold the later one wins, line by line.
    #[must_use]
    fn when<C: Condition>(mut self, on: C, change: impl FnOnce(C::Changes) -> C::Changes) -> Self {
        if let Some(on) = on.into_cond() {
            let (paint, room) = change(C::Changes::default()).into_parts();
            self.parts().look.when.push(When { on, paint, room });
        }
        self
    }

    /// A look with a name, `fn tile(look: Style) -> Style`: `.styled(tile)`.
    #[must_use]
    fn styled(self, look: impl FnOnce(Style) -> Style) -> Self {
        self.when(true, look)
    }

    /// Runs to another look instead of jumping there, in so many milliseconds: `.eases(120)`,
    /// `.eases(Ease::spring(240))`.
    #[must_use]
    fn eases(mut self, ease: impl Into<Ease>) -> Self {
        self.parts().look.ease = Some(ease.into());
        self
    }

    /// Comes from this look when it was not there before:
    /// `.appears(160, |look| look.opacity(0.0).shift(0.0, 6.0))`.
    #[must_use]
    fn appears(self, ease: impl Into<Ease>, from: impl FnOnce(Paints) -> Paints) -> Self {
        self.appears_after(0, ease, from)
    }

    /// [`Alive::appears`], so many milliseconds later: `.appears_after(30 * at, ..)` for one row
    /// after the other.
    #[must_use]
    fn appears_after(
        mut self,
        ms: u16,
        ease: impl Into<Ease>,
        from: impl FnOnce(Paints) -> Paints,
    ) -> Self {
        let from = from(Paints::default()).0;
        let motion = Motion { from, ease: ease.into(), after_ms: ms };
        self.parts().look.appears = Some(Box::new(motion));
        self
    }

    /// Gives it a name for what stands in it, `.when(within("card", Hover), ..)`, and for a
    /// [`pointer`](super::pointer) over it.
    #[must_use]
    fn group(mut self, name: impl ToString) -> Self {
        self.parts().look.group = name.to_string();
        self
    }

    /// What a hand does, and what happens then: a method, something in the app, or both.
    ///
    /// ```ignore
    /// .on(Click.ctrl(), Self::add)
    /// .on(Drag, Self::scrub)
    /// .on(Key::SPACE, more.flip())
    /// .on(Click, (more.flip(), Self::opened))
    /// ```
    #[must_use]
    fn on<G: Trigger, T: 'static, M: 'static>(
        mut self,
        trigger: G,
        reaction: impl Hears<T, G::Brings, M>,
    ) -> Self {
        let (handler, does) = parts(reaction);
        react(&mut self, trigger.into_gesture(), handler, does);
        self
    }

    /// Lets it be dragged. A drop tells who takes it ([`Alive::takes_items`]) this `item`, the
    /// name you know it by. While it is carried it is under the pointer and fades where it was;
    /// `.when(Dragged, ..)` gives it another look there.
    #[must_use]
    fn drags(mut self, item: impl ToString) -> Self {
        self.parts().look.drags = Some(item.to_string());
        self
    }

    /// All that is picked goes together when one of them is dragged: `.drags(own.id)` with
    /// `.drags_with(&self.picked.get())`. One that is not picked goes alone.
    #[must_use]
    fn drags_with(mut self, picked: impl IntoIterator<Item = impl ToString>) -> Self {
        let picked = picked.into_iter().map(|own| own.to_string()).collect();
        self.parts().look.drags_too = picked;
        self
    }

    /// What is under the pointer while it is dragged, for one that is too large to look past:
    /// `.drags_as(chip(&own.name))`. No hand reaches it there.
    #[must_use]
    fn drags_as(mut self, what: impl IntoView) -> Self {
        let parts = self.parts();
        parts.look.drags_as = Some(Box::new(waits(what.into_view(), parts.handlers)));
        self
    }

    /// Takes what other views of this add-on carry ([`Alive::drags`]). `says` stands under the
    /// pointer: `Move into Aces`.
    #[must_use]
    fn takes_items<T: 'static, M: 'static>(
        mut self,
        says: impl Into<String>,
        action: impl Hears<T, Carried, M>,
    ) -> Self {
        takes(&mut self).items = says.into();
        takes_carried(&mut self, action);
        self
    }

    /// Items can go before and after it too, for what the user puts in order: `Move here`. That is
    /// above and below in a column, left and right in a row, a wrap and a grid. The neighbours make
    /// room where it goes. Alt and the arrows do the same.
    #[must_use]
    fn takes_beside(mut self, says: impl Into<String>) -> Self {
        takes(&mut self).beside = says.into();
        self
    }

    /// Items go before and after it alone, not on it: `.takes_order("Move here", Self::put)`.
    #[must_use]
    fn takes_order<T: 'static, M: 'static>(
        mut self,
        says: impl Into<String>,
        action: impl Hears<T, Carried, M>,
    ) -> Self {
        takes(&mut self).beside = says.into();
        takes_carried(&mut self, action);
        self
    }

    /// The items that cannot be dropped here, and why: `.refuses(["harbor"], "Sunday is full")`. A drop
    /// comes all the same, and the handler says no with the same words. Of several that go together one is
    /// enough. With `""` they are for what is around it: the cards of a board leave its columns to each
    /// other.
    #[must_use]
    fn refuses(
        mut self,
        items: impl IntoIterator<Item = impl ToString>,
        because: impl Into<String>,
    ) -> Self {
        refuses(&mut self, items, None, because);
        self
    }

    /// Those that cannot be dropped on it and can go before and after it ([`Alive::refuses`]).
    #[must_use]
    fn refuses_on(
        mut self,
        items: impl IntoIterator<Item = impl ToString>,
        because: impl Into<String>,
    ) -> Self {
        refuses(&mut self, items, Some(false), because);
        self
    }

    /// Those that cannot go before or after it and can be dropped on it ([`Alive::refuses`]).
    #[must_use]
    fn refuses_beside(
        mut self,
        items: impl IntoIterator<Item = impl ToString>,
        because: impl Into<String>,
    ) -> Self {
        refuses(&mut self, items, Some(true), because);
        self
    }

    /// Takes clips that are dropped on it; `says` stands under the pointer, for so many clips:
    /// `|count| t!("add_to", count, name)`.
    #[must_use]
    fn takes_clips<T: 'static, M: 'static>(
        mut self,
        says: impl Fn(usize) -> String,
        action: impl Hears<T, Vec<ClipId>, M>,
    ) -> Self {
        takes(&mut self).clips = counted(says);
        let read =
            |own: Dropped| (own.from.is_none() && !own.clips.is_empty()).then_some(own.clips);
        self.answers(On::Drop, erase_drop(read, action));
        self
    }

    /// Takes clips the user moves here with Shift, out of what the wall shows
    /// ([`View::shows`](super::View::shows)): `Move 3 clips to Aces`.
    #[must_use]
    fn takes_moved_clips<T: 'static, M: 'static>(
        mut self,
        says: impl Fn(usize) -> String,
        action: impl Hears<T, Moved, M>,
    ) -> Self {
        takes(&mut self).moves = counted(says);
        let read = |own: Dropped| own.from.map(|from| Moved { clips: own.clips, from });
        self.answers(On::Drop, erase_drop(read, action));
        self
    }

    /// What a double click does; a click happens before it.
    #[must_use]
    fn on_double_click<T: 'static, M: 'static>(self, reaction: impl Action<T, (), M>) -> Self {
        with(self, (On::Open, super::DoubleClick), reaction)
    }

    /// More about it, while the pointer rests on it or the keyboard is on it. For a few words
    /// `.hint(..)` is enough.
    #[must_use]
    fn tip(self, what: impl IntoView) -> Self {
        opens_over(self, Above::default(), what)
    }

    /// Opens over it while the flag is on: `.opens(&more, menu)`. Escape and a click elsewhere put
    /// the flag off.
    #[must_use]
    fn opens(self, flag: &Flag, what: impl IntoView) -> Self {
        self.opens_at(Side::Below, flag, what)
    }

    /// [`Alive::opens`] at another side.
    #[must_use]
    fn opens_at(self, side: Side, flag: &Flag, what: impl IntoView) -> Self {
        let above = Above { flag: flag.key(), side, align: Align::Start, ..Above::default() };
        opens_over(self, above, what)
    }

    /// Its value will not do, and why.
    #[must_use]
    fn invalid(mut self, because: impl Into<String>) -> Self {
        self.parts().look.invalid_because = Some(because.into());
        self
    }
}

/// `.on_click(..)` and `.on_double_click(..)`, whose handler takes no value: the click every
/// control has. Only one that does something in the app needs more than that.
pub(super) fn with<A: Alive, G: Trigger, T: 'static, M: 'static>(
    mut own: A,
    (on, trigger): (On, G),
    reaction: impl Action<T, (), M>,
) -> A {
    let (handler, does) = parts(reaction);
    match handler {
        Some(handler) if does.is_empty() => own.answers(on, handler),
        handler => react(&mut own, trigger.into_gesture(), handler, does),
    }
    own
}

fn react(
    own: &mut impl Alive,
    (what, held): (Gesture, Held),
    handler: Option<Handler>,
    does: Vec<Effect>,
) {
    let parts = own.parts();
    let action = handler.map(|own| keep(parts.handlers, own));
    take_on(parts, Hand { what, held, action, does });
}

/// One more thing a hand does. One that says the same as one before runs after it.
pub(super) fn take_on(Parts { look, handlers }: Parts<'_>, hand: Hand) {
    let is_same = |own: &&mut Hand| own.what == hand.what && own.held == hand.held;
    let Some(same) = look.hands.iter_mut().find(is_same) else { return look.hands.push(hand) };
    same.does.extend(hand.does);
    let Some(second) = hand.action.and_then(|own| handlers.get(own as usize)).cloned() else {
        return;
    };
    match same.action.and_then(|own| handlers.get_mut(own as usize)) {
        Some(first) => *first = both(first.clone(), second),
        None => same.action = hand.action,
    }
}

fn opens_over<A: Alive>(mut own: A, above: Above, what: impl IntoView) -> A {
    let parts = own.parts();
    let node = waits(what.into_view(), parts.handlers);
    parts.look.above = Some(Box::new(Above { node, ..above }));
    own
}
