//! What an add-on remembers: [`State`] while it runs, [`Saved`] for good.
//!
//! Both are read with `get` and changed with `set`, and every view that read one is drawn again
//! when it changes. An add-on is one thread, so there is no lock and nothing to wait for.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use backspin_contract::message::{Level, ViewId};
use backspin_contract::op::{Answer, Op, Question};
use backspin_contract::{Blob, Malformed, decode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::run;

/// Who read a value while being drawn.
#[derive(Default)]
struct Readers(RefCell<BTreeSet<ViewId>>);

impl Readers {
    fn add(&self) {
        if let Some(view) = run::drawing() {
            self.0.borrow_mut().insert(view);
        }
    }

    fn tell(&self) {
        // Each reads it again while it is drawn, so a view that no longer does falls out here.
        run::redraw(std::mem::take(&mut *self.0.borrow_mut()));
    }
}

/// A value of the add-on. A view that reads it is drawn again when it changes.
///
/// ```ignore
/// #[derive(Default)]
/// struct Matches { open: State<Option<MatchId>>, search: State<String> }
///
/// self.open.set(Some(id));
/// self.count.update(|count| *count += 1);
/// field(&self.search)                       // the field and the value follow each other
/// ```
pub struct State<T>(Rc<Held<T>>);

struct Held<T> {
    value: RefCell<T>,
    readers: Readers,
}

impl<T: 'static> State<T> {
    pub fn new(value: T) -> Self {
        Self(Rc::new(Held { value: RefCell::new(value), readers: Readers::default() }))
    }

    /// A copy of the value.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read(T::clone)
    }

    /// Looks at the value without a copy.
    pub fn read<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        self.0.readers.add();
        look(&self.0.value.borrow())
    }

    pub fn set(&self, value: T) {
        self.update(|own| *own = value);
    }

    /// Changes the value in place.
    pub fn update(&self, change: impl FnOnce(&mut T)) {
        if run::only_reads("changed a `State`") {
            return;
        }
        change(&mut self.0.value.borrow_mut());
        self.0.readers.tell();
    }

    /// Takes the value out and leaves the default.
    pub fn take(&self) -> T
    where
        T: Default,
    {
        let mut taken = T::default();
        self.update(|own| std::mem::swap(own, &mut taken));
        taken
    }
}

/// The same value, not a copy of it.
impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: Default + 'static> Default for State<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/// A value of the add-on that is still there tomorrow. It is loaded when it is first read and
/// written whenever it changes. A value that can no longer be read, because its type changed too
/// much, is kept beside it as `<name>.unreadable`.
///
/// Its name on the disk is the name of its type, so each type is saved once per add-on; a
/// second one of the same type takes a name of its own with [`Saved::named`].
pub struct Saved<T>(Rc<Kept<T>>);

struct Kept<T> {
    name: String,
    value: OnceCell<RefCell<T>>,
    readers: Readers,
}

impl<T: Serialize + DeserializeOwned + Default + 'static> Saved<T> {
    pub fn named(name: impl Into<String>) -> Self {
        let (name, value) = (name.into(), OnceCell::new());
        Self(Rc::new(Kept { name, value, readers: Readers::default() }))
    }

    fn value(&self) -> &RefCell<T> {
        self.0.value.get_or_init(|| {
            let saved = match run::ask(Question::Saved(self.0.name.clone())) {
                Answer::Saved(Some(blob)) => decode(&blob.0).unwrap_or_else(|error| {
                    put_aside(&self.0.name, blob, &error);
                    T::default()
                }),
                _ => T::default(),
            };
            RefCell::new(saved)
        })
    }

    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read(T::clone)
    }

    pub fn read<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        self.0.readers.add();
        look(&self.value().borrow())
    }

    pub fn set(&self, value: T) {
        self.update(|own| *own = value);
    }

    pub fn update(&self, change: impl FnOnce(&mut T)) {
        if run::only_reads("changed a `Saved`") {
            return;
        }
        change(&mut self.value().borrow_mut());
        if let Some(value) = run::written(&self.0.name, &*self.value().borrow()) {
            run::order(Op::Save { name: self.0.name.clone(), value });
        }
        self.0.readers.tell();
    }
}

impl<T> Clone for Saved<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: Serialize + DeserializeOwned + Default + 'static> Default for Saved<T> {
    fn default() -> Self {
        let name = std::any::type_name::<T>();
        Self::named(plain_name(name))
    }
}

/// Keeps what could not be read under a name of its own, before the first change writes over it.
/// This may happen while a view is being drawn, which is when most values are read first.
fn put_aside(name: &str, value: Blob, error: &Malformed) {
    run::log(Level::Error, format!("`{name}` could not be read back and is kept aside: {error}"));
    run::order_even_now(Op::Save { name: format!("{name}.unreadable"), value });
}

/// `alloc::vec::Vec<league::Match>` as `Vec-Match`: a type's name without its paths, fit for a
/// file name.
fn plain_name(name: &str) -> String {
    let words = name.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'));
    let own = words.map(|word| word.rsplit("::").next().unwrap_or(word));
    own.filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-")
}

/// Something that can stand behind a widget: the widget shows it and changes it.
pub trait Bind<V>: Clone + 'static {
    fn bound(&self) -> V;
    fn put(&self, value: V);
}

impl<V: Clone + 'static> Bind<V> for State<V> {
    fn bound(&self) -> V {
        self.get()
    }
    fn put(&self, value: V) {
        self.set(value);
    }
}

impl<V: Clone + Serialize + DeserializeOwned + Default + 'static> Bind<V> for Saved<V> {
    fn bound(&self) -> V {
        self.get()
    }
    fn put(&self, value: V) {
        self.set(value);
    }
}

/// A plain value stays as it is: `on_change` puts the new one where it belongs.
macro_rules! plain {
    ($($own:ty)*) => {$(
        impl Bind<$own> for $own {
            fn bound(&self) -> $own {
                self.clone()
            }
            fn put(&self, _: $own) {}
        }
    )*};
}

plain!(bool f64 usize String);

#[cfg(test)]
mod tests {
    use super::plain_name;

    #[test]
    fn a_saved_value_is_named_after_its_type() {
        assert_eq!(plain_name("league::history::History"), "History");
        assert_eq!(plain_name("alloc::vec::Vec<league::Match>"), "Vec-Match");
    }
}
