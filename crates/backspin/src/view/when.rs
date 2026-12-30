//! What a look waits for: `.when(Hover, ..)`, `.when(narrow(520.0) & Selected, ..)`.
//!
//! The app knows whether it is so, and nobody asks the add-on. What only the add-on knows is a plain
//! `bool`: `.when(own.is_won, ..)`.
//!
//! A condition the pointer or the keyboard is in hands you [`Paints`], every other one a whole
//! [`Style`]. `&`, `|` and `!` keep that apart by themselves.

use std::marker::PhantomData;
use std::ops::{BitAnd, BitOr, Not};

use backspin_contract::view::{Cond, Paint, Room, State};

use super::style::{Paints, Style};

/// Something a look can wait for.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is nothing a look can wait for",
    label = "not a condition",
    note = "a condition is a state (`Hover`, `Selected`), a room (`narrow(520.0)`), a value in the app (`open.is_on()`) or a `bool`; join them with `&`, `|` and `!`"
)]
pub trait Condition {
    /// What it can change.
    type Changes: Changes;
    /// `None` when it is known never to hold.
    #[doc(hidden)]
    fn into_cond(self) -> Option<Cond>;
}

/// What a condition can change: [`Paints`] or a whole [`Style`].
pub trait Changes: Default {
    #[doc(hidden)]
    fn into_parts(self) -> (Paint, Room);
}

impl Changes for Paints {
    fn into_parts(self) -> (Paint, Room) {
        (self.0, Room::default())
    }
}

impl Changes for Style {
    fn into_parts(self) -> (Paint, Room) {
        (self.paint, self.room)
    }
}

/// A condition; `C` is what it can change.
#[derive(Debug)]
pub struct While<C>(Cond, PhantomData<fn() -> C>);

impl<C> Clone for While<C> {
    fn clone(&self) -> Self {
        Self::of(self.0.clone())
    }
}

impl<C> While<C> {
    pub(crate) const fn of(own: Cond) -> Self {
        Self(own, PhantomData)
    }

    const fn is(own: State) -> Self {
        Self::of(Cond::Is(own))
    }
}

impl<C: Changes> Condition for While<C> {
    type Changes = C;
    fn into_cond(self) -> Option<Cond> {
        Some(self.0)
    }
}

/// What the add-on knows itself.
impl Condition for bool {
    type Changes = Style;
    fn into_cond(self) -> Option<Cond> {
        self.then(Cond::default)
    }
}

/// Never, as a condition.
fn never() -> Cond {
    Cond::Any(Vec::new())
}

impl<C, R: Condition> BitAnd<R> for While<C>
where
    C: With<R::Changes>,
{
    type Output = While<C::Both>;
    fn bitand(self, other: R) -> Self::Output {
        While::of(self.0.and(other.into_cond().unwrap_or_else(never)))
    }
}

impl<C, R: Condition> BitOr<R> for While<C>
where
    C: With<R::Changes>,
{
    type Output = While<C::Both>;
    fn bitor(self, other: R) -> Self::Output {
        While::of(self.0.or(other.into_cond().unwrap_or_else(never)))
    }
}

impl<C> Not for While<C> {
    type Output = Self;
    fn not(self) -> Self {
        Self::of(match self.0 {
            Cond::Not(own) => *own,
            own => Cond::Not(Box::new(own)),
        })
    }
}

/// What two conditions together can change: no more than either of them.
#[doc(hidden)]
pub trait With<Other> {
    type Both: Changes;
}

impl<O> With<O> for Paints {
    type Both = Self;
}

impl With<Paints> for Style {
    type Both = Paints;
}

impl With<Self> for Style {
    type Both = Self;
}

macro_rules! states {
    ($changes:ty: $($(#[$doc:meta])* $name:ident)*) => {$(
        $(#[$doc])*
        #[expect(non_upper_case_globals, reason = "it is read as a word: `.when(Hover, ..)`")]
        pub const $name: While<$changes> = While::is(State::$name);
    )*};
}

states! { Paints:
    /// The pointer is over it, or over something in it.
    Hover
    /// The button or its key is down on it.
    Pressed
    /// It has the keyboard.
    Focus
    /// It has the keyboard, and the user moves with it.
    FocusSeen
    /// It or something in it has the keyboard.
    FocusWithin
    /// It is being dragged.
    Dragged
    /// Something is dragged that it takes.
    CanDrop
    /// What it takes is over it.
    DropOver
    /// What it does not take is over it.
    DropRefused
}

states! { Style:
    /// `.selected(true)`.
    Selected
    /// It is on.
    Checked
    /// It is on for some of what it is about.
    Mixed
    /// What it opens is open, or its lines are unfolded.
    Open
    /// Its label is being typed over.
    Renaming
    /// Nothing is typed in it.
    Empty
    /// What the user made of it is not with the add-on yet.
    Unsent
    /// `.invalid(..)`.
    Invalid
    /// `.read_only()`.
    ReadOnly
    /// `.disabled(..)`. Such a view is never hovered, pressed or dragged, so nobody has to say so.
    Disabled
    /// `.busy(true)`.
    Busy
    /// The theme is a light one.
    Light
    /// The theme is a dark one.
    Dark
    /// The user wants less motion. The app leaves it out by itself.
    LessMotion
    /// Another window is in front.
    WindowBehind
    GameRuns
    /// The add-ons are being started again: what is shown is from before.
    HostGone
}

/// The room is less than so many points wide. The room is the nearest around it that has a width
/// before anybody asks what stands in it: the place the view is in, a part of a split, a cell of a
/// grid, a row of a list, a view with a width.
pub const fn narrow(below: f32) -> While<Style> {
    While::of(Cond::Wide { from: 0.0, below })
}

/// The room is at least so many points wide.
pub const fn wide(width: f32) -> While<Style> {
    While::of(Cond::Wide { from: width, below: f32::INFINITY })
}

/// The place the whole view is in is less than so many points high.
pub const fn low(below: f32) -> While<Style> {
    While::of(Cond::High { from: 0.0, below })
}

/// The place the whole view is in is at least so many points high.
pub const fn high(height: f32) -> While<Style> {
    While::of(Cond::High { from: height, below: f32::INFINITY })
}

/// It holds for the nearest view around it that says `.group(name)`:
/// `button("Play").hidden().when(within("card", Hover), Painted::shown)`.
pub fn within<C: Condition>(group: impl Into<String>, condition: C) -> While<C::Changes> {
    let condition = condition.into_cond().unwrap_or_else(never);
    While::of(Cond::Within(group.into(), Box::new(condition)))
}

/// It holds for one of all views and areas that say `.group(name)`, wherever they stand: a line of a
/// chart and its word below it, all the matches of one team in a draw.
/// `line.group("Tide").when(anywhere("Tide", Hover), |look| look.edge(3.0, Tone::Accent))`.
pub fn anywhere<C: Condition>(group: impl Into<String>, condition: C) -> While<C::Changes> {
    let condition = condition.into_cond().unwrap_or_else(never);
    While::of(Cond::Anywhere(group.into(), Box::new(condition)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is handed to a look that waits for this; only a hand hands [`Paints`].
    fn changes<C: Condition>(_: C) -> &'static str {
        std::any::type_name::<C::Changes>().rsplit("::").next().unwrap_or_default()
    }

    #[test]
    fn a_condition_with_a_hand_in_it_changes_paint_alone() {
        assert_eq!(changes(Hover), "Paints");
        assert_eq!(changes(narrow(9.0) & Hover), "Paints");
        assert_eq!(changes(!(Hover | Selected)), "Paints");
        assert_eq!(changes(within("card", Selected | FocusWithin)), "Paints");
        assert_eq!(changes(Selected & narrow(9.0) & true), "Style");
        assert_eq!(changes(false), "Style");
    }

    #[test]
    fn what_never_holds_is_left_out_and_never_holds_in_another() {
        assert_eq!(false.into_cond(), None);
        assert_eq!((Selected | false).0, Cond::Any(vec![Cond::Is(State::Selected), never()]));
        assert_eq!((!!Selected).0, Cond::Is(State::Selected));
    }

    #[test]
    fn many_that_are_joined_lie_beside_each_other() {
        let any = Hover | Pressed | Focus | Selected | Checked | Busy | Invalid;
        assert_eq!(any.0.depth(), (Hover | Pressed).0.depth());
        let all = Hover & !Selected & !Disabled & !Busy & narrow(9.0) & true;
        assert_eq!(all.0.depth(), (Hover & !Selected).0.depth());
    }
}
