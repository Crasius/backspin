//! What follows a control: what happens when the user changes it. Those with a face of your own
//! stand in [`faces`].

mod faces;

use backspin_contract::view::{Kind, On, Value};

use super::View;
use crate::action::{Action, FromValue, Handler, erase};
use crate::state::Bind;
pub use faces::{Pointing, Ranging, pickable, point, pressable, range, toggleable, walk};

/// The value of a control that has one, which its change brings.
#[diagnostic::on_unimplemented(
    message = "this view has no value of its own that changes",
    label = "`.on_change(..)` would never hear anything",
    note = "a list the user picks from tells `.on_pick(..)` which row it was, and `.on_set(..)` its new number"
)]
pub trait Changes: FromValue {}

impl Changes for bool {}
impl Changes for String {}
impl Changes for f64 {}
impl Changes for usize {}
impl Changes for [f64; 2] {}
impl Changes for Placed {}

impl<V: FromValue> View<V> {
    /// What a change does: the handler gets the new value.
    #[must_use]
    pub fn on_change<T: 'static, M: 'static>(self, action: impl Action<T, V, M>) -> Self
    where
        V: Changes,
    {
        self.handled(On::Change, erase(action))
    }

    /// What the `×` does that stands on a chip then; for [`tokens`](super::tokens) the handler gets
    /// the word.
    #[must_use]
    pub fn on_remove<T: 'static, M: 'static>(self, action: impl Action<T, V, M>) -> Self {
        self.handled(On::Remove, erase(action))
    }

    /// Follows a value and changes it, both ways.
    pub(super) fn follows(self, value: &impl Bind<V>) -> Self {
        self.handled(On::Change, following(value.clone()))
    }
}

/// Puts what the user chose into `value`.
pub(super) fn following<V: FromValue + 'static>(value: impl Bind<V>) -> Handler {
    Handler::new(move |sent| {
        if let Some(sent) = V::from_value(sent) {
            value.put(sent);
        }
        None
    })
}

impl View<String> {
    /// What stands in it while it is empty.
    #[must_use]
    pub fn placeholder(mut self, words: impl Into<String>) -> Self {
        if let Kind::Field { placeholder, .. }
        | Kind::Tokens { placeholder, .. }
        | Kind::Finder { placeholder, .. } = &mut self.kind
        {
            *placeholder = words.into();
        }
        self
    }

    /// What the user typed was taken back, or what it stands in closed.
    #[must_use]
    pub fn on_leave<T: 'static, M: 'static>(self, action: impl Action<T, (), M>) -> Self {
        self.handled(On::Leave, erase(action))
    }

    /// What Enter does: the handler gets the text.
    #[must_use]
    pub fn on_submit<T: 'static, M: 'static>(self, action: impl Action<T, String, M>) -> Self {
        self.handled(On::Submit, erase(action))
    }

    /// Offered while the user types.
    #[must_use]
    pub fn suggests(mut self, words: impl IntoIterator<Item = impl Into<String>>) -> Self {
        if let Kind::Field { suggestions, .. } = &mut self.kind {
            suggestions.extend(words.into_iter().map(Into::into));
        }
        self
    }

    /// A text area of this many lines.
    #[must_use]
    pub fn lines(mut self, count: u16) -> Self {
        if let Kind::Field { lines, .. } = &mut self.kind {
            *lines = count;
        }
        self
    }

    /// Takes the keyboard when it appears; the field of [`tokens`](super::tokens) also when its view
    /// begins to say so.
    #[must_use]
    pub fn focused(mut self) -> Self {
        if let Kind::Field { takes_focus, .. } | Kind::Tokens { takes_focus, .. } = &mut self.kind {
            *takes_focus = true;
        }
        self
    }
}

/// A row of a picker that was switched: its key, and whether it is on now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub key: String,
    pub is_on: bool,
}

impl FromValue for Picked {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Picked { key, is_on } => Some(Self { key, is_on }),
            _ => None,
        }
    }
}

impl View<Picked> {
    /// What switching a row does.
    #[must_use]
    pub fn on_pick<T: 'static, M: 'static>(self, action: impl Action<T, Picked, M>) -> Self {
        self.handled(On::Pick, erase(action))
    }

    /// What typing a name no row has does, and what the offer is called: `|name| t!("create", name)`.
    #[must_use]
    pub fn on_create<T: 'static, M: 'static>(
        mut self,
        offer: impl Fn(&str) -> String,
        action: impl Action<T, String, M>,
    ) -> Self {
        if let Kind::Picker { create, .. } = &mut self.kind {
            create.get_or_insert_default().label = offer("{name}");
        }
        self.handled(On::Create, erase(action))
    }

    /// What the pointer reads over the offer of [`View::on_create`].
    #[must_use]
    pub fn create_hint(mut self, words: impl Into<String>) -> Self {
        if let Kind::Picker { create, .. } = &mut self.kind {
            create.get_or_insert_default().hint = words.into();
        }
        self
    }

    /// What `−` and `+` of a row do, and a choice in one.
    #[must_use]
    pub fn on_set<T: 'static, M: 'static>(self, action: impl Action<T, Set, M>) -> Self {
        self.handled(On::Set, erase(action))
    }

    /// No more rows than these stand there at once; the user reaches the others by typing.
    #[must_use]
    pub fn at_most(mut self, rows: u32) -> Self {
        if let Kind::Picker { most, .. } = &mut self.kind {
            *most = rows;
        }
        self
    }

    /// One pick is all: it closes the sheet the picker stands in.
    #[must_use]
    pub fn picks_one(mut self) -> Self {
        if let Kind::Picker { is_one, .. } = &mut self.kind {
            *is_one = true;
        }
        self
    }
}

/// The number of a picker's row that the user changed, or the place of the choice in one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub key: String,
    pub value: u32,
}

impl FromValue for Set {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Set { key, value } => Some(Self { key, value }),
            _ => None,
        }
    }
}

/// Where the user left a part of a board: its key, its corner and its size in the board's units.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub key: String,
    pub at: [f32; 2],
    pub size: [f32; 2],
}

impl FromValue for Placed {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Placed { key, at, size } => Some(Self { key, at, size }),
            _ => None,
        }
    }
}

impl View<Placed> {
    /// Parts land on multiples of it.
    #[must_use]
    pub fn step(mut self, size: f32) -> Self {
        if let Kind::Board { step, .. } = &mut self.kind {
            *step = size;
        }
        self
    }

    /// The part that has its handles, by its key.
    #[must_use]
    pub fn picked(mut self, key: impl Into<String>) -> Self {
        if let Kind::Board { picked, .. } = &mut self.kind {
            *picked = key.into();
        }
        self
    }

    /// A part may be dropped on another one.
    #[must_use]
    pub fn overlapping(mut self) -> Self {
        if let Kind::Board { may_overlap, .. } = &mut self.kind {
            *may_overlap = true;
        }
        self
    }

    /// What the end of a drag does. Keep the place and show the part there.
    #[must_use]
    pub fn on_place<T: 'static, M: 'static>(self, action: impl Action<T, Placed, M>) -> Self {
        self.handled(On::Change, erase(action))
    }

    /// What a click on a part does: show it as the picked one.
    #[must_use]
    pub fn on_pick<T: 'static, M: 'static>(self, action: impl Action<T, Picked, M>) -> Self {
        self.handled(On::Pick, erase(action))
    }
}

impl View<bool> {
    /// The letters of a [`secret_field`](super::secret_field) show: for the half of a key that is
    /// no secret, as an access key's id.
    #[must_use]
    pub fn shown(mut self) -> Self {
        if let Kind::Secret { is_shown, .. } = &mut self.kind {
            *is_shown = true;
        }
        self
    }
}

impl View<f64> {
    /// What the minus and the plus do, for a screen reader: `.signs("Slower", "Faster")`.
    #[must_use]
    pub fn signs(mut self, less: impl Into<String>, more: impl Into<String>) -> Self {
        self.look.signs = Some([less.into(), more.into()]);
        self
    }

    /// How far an arrow or a key goes.
    #[must_use]
    pub fn step(mut self, size: f64) -> Self {
        if let Kind::Number { step, .. } | Kind::Slider { step, .. } = &mut self.kind {
            *step = size;
        }
        self
    }

    /// What stands behind the number: `s`, `%`.
    #[must_use]
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        if let Kind::Number { unit: held, .. } | Kind::Slider { unit: held, .. } = &mut self.kind {
            *held = unit.into();
        }
        self
    }
}
