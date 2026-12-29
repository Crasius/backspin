//! What a view and an area of a drawing have in common: a look that follows what happens to them,
//! motion, hands, and what opens over them.

use backspin_contract::view::{
    Above, Align, Ease, Effect, Gesture, Hand, Held, Look, Motion, On, Side, When,
};

use super::hands::Trigger;
use super::live::Flag;
use super::style::{Painted, Paints, Style};
use super::when::{Changes, Condition};
use super::{IntoView, View};
use crate::action::{Action, Handler, both, parts};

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
    /// .when(Hover, |own| own.fill(Color::HOVER))
    /// .when(narrow(520.0) | !Selected, |own| own.gone())
    /// .when(own.is_won, |own| own.edge(Sides::left(3.0), Tone::Good))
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

    /// A look with a name, `fn tile(own: Style) -> Style`: `.styled(tile)`.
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
    /// `.appears(160, |own| own.opacity(0.0).shift(0.0, 6.0))`.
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
        reaction: impl Action<T, G::Brings, M>,
    ) -> Self {
        let (handler, does) = parts(reaction);
        react(&mut self, trigger.into_gesture(), handler, does);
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
        Some(handler) if does.is_none() => own.answers(on, handler),
        handler => react(&mut own, trigger.into_gesture(), handler, does),
    }
    own
}

fn react(
    own: &mut impl Alive,
    (what, held): (Gesture, Held),
    handler: Option<Handler>,
    does: Option<Effect>,
) {
    let parts = own.parts();
    // One that says the same runs after the one before.
    if let Some(same) = parts.look.hands.iter_mut().find(|own| own.what == what && own.held == held)
    {
        same.does.extend(does);
        if let Some(handler) = handler {
            match same.action.and_then(|at| parts.handlers.get_mut(at as usize)) {
                Some(before) => *before = both(before.clone(), handler),
                None => same.action = Some(keep(parts.handlers, handler)),
            }
        }
        return;
    }
    let action = handler.map(|own| keep(parts.handlers, own));
    parts.look.hands.push(Hand { what, held, action, does: does.into_iter().collect() });
}

fn opens_over<A: Alive>(mut own: A, above: Above, what: impl IntoView) -> A {
    let what: View = what.into_view();
    let parts = own.parts();
    let node = what.into_node(parts.handlers);
    parts.look.above = Some(Box::new(Above { node, ..above }));
    own
}
