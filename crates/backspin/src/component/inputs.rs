//! What a component is given: a value of somebody else that it changes ([`Binding`]), and what can be
//! left out ([`Optional`]).

use std::borrow::Cow;
use std::rc::Rc;

use crate::state::{Among, Bind, Changeable};

/// A value of somebody else that a component shows and changes: a [`State`](crate::State), a setting
/// that is saved, a number in the app. `Volume::new(&self.volume)`, and in it
/// `slider(&self.volume, 0.0..=1.0)`.
pub struct Binding<V>(Rc<dyn Bound<V>>);

/// Something a [`Binding`] leads to, with its type put away.
trait Bound<V> {
    fn value(&self) -> V;
    fn look(&self, look: &mut dyn FnMut(&V));
    fn put(&self, value: V);
    fn change(&self, change: &mut dyn FnMut(&mut V));
    fn live(&self) -> Option<String>;
}

impl<V, C: Changeable<V>> Bound<V> for C {
    fn value(&self) -> V {
        self.bound()
    }

    fn look(&self, look: &mut dyn FnMut(&V)) {
        Bind::look(self, look);
    }

    fn put(&self, value: V) {
        Bind::put(self, value);
    }

    fn change(&self, change: &mut dyn FnMut(&mut V)) {
        Changeable::change(self, change);
    }

    fn live(&self) -> Option<String> {
        Bind::live(self)
    }
}

impl<V: 'static> Binding<V> {
    /// One to `value`. `new(..)` of a component makes it from `&self.volume` by itself.
    pub fn to(value: &impl Changeable<V>) -> Self {
        Self(Rc::new(value.clone()))
    }

    /// Its place among these values, as [`State::among`](crate::State::among).
    pub fn among(&self, values: impl IntoIterator<Item = V>) -> Among<Self, V> {
        Among::new(self, values)
    }

    /// The value as it is now.
    pub fn get(&self) -> V {
        self.0.value()
    }

    /// Looks at the value without a copy.
    pub fn read<R>(&self, look: impl FnOnce(&V) -> R) -> R {
        let (mut look, mut seen) = (Some(look), None);
        self.0.look(&mut |value| seen = look.take().map(|look| look(value)));
        seen.expect("every value is looked at once")
    }

    /// Changes it where it belongs, for everybody who shows it.
    pub fn set(&self, value: V) {
        if !self.is_the_apps() {
            self.0.put(value);
        }
    }

    /// Changes the value as it is now, whatever other handlers did to it meanwhile.
    pub fn update(&self, change: impl FnOnce(&mut V)) {
        if !self.is_the_apps() {
            let mut change = Some(change);
            self.0.change(&mut |value| {
                if let Some(change) = change.take() {
                    change(value);
                }
            });
        }
    }

    /// Whether it lives in the app, where only the user changes it; then its author hears of it.
    fn is_the_apps(&self) -> bool {
        let live = self.0.live();
        if let Some(name) = &live {
            crate::warn(format!(
                "The value `{name}` lives in the app, where a handler cannot change it: use a \
                 `State`, or have the click do it, `.on_click(volume.set(0.5))`"
            ));
        }
        live.is_some()
    }
}

impl<V: 'static> Bind<V> for Binding<V> {
    fn bound(&self) -> V {
        self.get()
    }

    fn put(&self, value: V) {
        self.0.put(value);
    }

    fn look(&self, look: &mut dyn FnMut(&V)) {
        self.0.look(look);
    }

    fn live(&self) -> Option<String> {
        self.0.live()
    }
}

impl<V: 'static> Changeable<V> for Binding<V> {
    fn change(&self, change: &mut dyn FnMut(&mut V)) {
        self.0.change(change);
    }
}

/// The same value, not a copy of it.
impl<V> Clone for Binding<V> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

/// What the method of an input takes that can be left out: the value, or an `Option` of it.
///
/// ```ignore
/// #[component]
/// struct Track { name: String, stopped: Option<String> }
///
/// Track::new("Friends").stopped("The file is gone")
/// Track::new("Friends").stopped(track.trouble)           // an `Option<String>`
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not fit in an `Option<{T}>`",
    label = "a `{T}` goes here, or an `Option<{T}>`"
)]
pub trait Optional<T> {
    #[doc(hidden)]
    fn optional(self) -> Option<T>;
}

impl<T> Optional<T> for T {
    fn optional(self) -> Option<T> {
        Some(self)
    }
}

impl<T> Optional<T> for Option<T> {
    fn optional(self) -> Self {
        self
    }
}

macro_rules! words {
    ($($own:ty)*) => {$(
        impl Optional<String> for $own {
            fn optional(self) -> Option<String> {
                Some(self.into())
            }
        }

        impl Optional<String> for Option<$own> {
            fn optional(self) -> Option<String> {
                self.map(Into::into)
            }
        }
    )*};
}

words!(&str &String Cow<'_, str>);

impl<V: 'static, C: Changeable<V>> Optional<Binding<V>> for &C {
    fn optional(self) -> Option<Binding<V>> {
        Some(Binding::to(self))
    }
}

impl<V: 'static, C: Changeable<V>> Optional<Binding<V>> for Option<&C> {
    fn optional(self) -> Option<Binding<V>> {
        self.map(Binding::to)
    }
}
