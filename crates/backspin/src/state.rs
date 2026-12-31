//! What an add-on remembers: [`State`] while it runs, [`Saved`] for good, [`SavedMap`] for many of
//! one kind, and [`Memo`](crate::Memo) for what it worked out of them.
//!
//! The first two are read with `get` and changed with `set` or `update`, and every view that read one is
//! drawn again when it changes. An add-on is one thread, so there is no lock.
//!
//! **While a handler waits at an `await`, others run.** What it read before is old after it: never
//! `get`, `await` and `set` what you had. `update` changes the value as it is now, and `try_update`
//! does so where the change can be refused.

use std::borrow::Borrow;
use std::cell::{Cell, OnceCell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

use backspin_contract::message::Level;
use backspin_contract::op::{Answer, Question};
use backspin_contract::{Blob, Malformed, decode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::run::{self, Source};

/// The number a value has for the views that read it, once one does.
#[derive(Default)]
pub(crate) struct Readers(Cell<Option<u64>>);

impl Readers {
    /// Whoever is being drawn reads the value.
    pub(crate) fn add(&self) {
        if run::drawing().is_some() {
            let number = self.0.get().unwrap_or_else(run::next);
            self.0.set(Some(number));
            run::reads(Source::Value(number));
        }
    }

    pub(crate) fn tell(&self) {
        if let Some(number) = self.0.get() {
            run::changed(&Source::Value(number));
        }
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

    /// Its place among these values, for `segments` and `tabs`, whose value is the place of a choice:
    ///
    /// ```ignore
    /// segments(["8 MB", "25 MB"], &self.limit.among([8, 25]))     // limit: State<u32>
    /// ```
    ///
    /// None looks chosen while it is none of them.
    pub fn among(&self, values: impl IntoIterator<Item = T>) -> Among<Self, T>
    where
        Self: Bind<T>,
    {
        Among::new(self, values)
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

    /// Changes the value as it is now, whatever other handlers did to it meanwhile.
    pub fn update(&self, change: impl FnOnce(&mut T)) {
        if run::only_reads("changed a `State`") {
            return;
        }
        change(&mut self.0.value.borrow_mut());
        self.0.readers.tell();
    }

    /// [`State::update`] with a change that can be refused: after an error the value is as it was.
    pub fn try_update<R, E>(&self, change: impl FnOnce(&mut T) -> Result<R, E>) -> Result<R, E>
    where
        T: Clone,
    {
        let mut changed = self.0.value.borrow().clone();
        let result = change(&mut changed)?;
        self.set(changed);
        Ok(result)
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

    /// Its place among these values, as [`State::among`].
    pub fn among(&self, values: impl IntoIterator<Item = T>) -> Among<Self, T>
    where
        Self: Bind<T>,
    {
        Among::new(self, values)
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

    /// Changes the value as it is now, whatever other handlers did to it meanwhile, and saves it.
    pub fn update(&self, change: impl FnOnce(&mut T)) {
        if run::only_reads("changed a `Saved`") {
            return;
        }
        change(&mut self.value().borrow_mut());
        if let Some(value) = run::written(&self.0.name, &*self.value().borrow()) {
            run::save(self.0.name.clone(), value);
        }
        self.0.readers.tell();
    }

    /// [`Saved::update`] with a change that can be refused: after an error the value is as it was,
    /// here and on the disk.
    ///
    /// ```ignore
    /// self.shelf.try_update(|shelf| shelf.rename(id, &name))?;
    /// ```
    pub fn try_update<R, E>(&self, change: impl FnOnce(&mut T) -> Result<R, E>) -> Result<R, E>
    where
        T: Clone,
    {
        let mut changed = self.value().borrow().clone();
        let result = change(&mut changed)?;
        self.set(changed);
        Ok(result)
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
    run::save(format!("{name}.unreadable"), value);
}

/// `alloc::vec::Vec<league::Match>` as `Vec-Match`: a type's name without its paths, fit for a
/// file name.
fn plain_name(name: &str) -> String {
    let words = name.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'));
    let own = words.map(|word| word.rsplit("::").next().unwrap_or(word));
    own.filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-")
}

/// Many values of one type that are still there tomorrow, each by a key of its own: the details of
/// every match, the notes of every map. One is read when it is asked for and none is held, so a
/// thousand of them cost nothing until then. A view that read one is drawn again when it changes.
///
/// ```ignore
/// #[derive(Default)]
/// struct Matches { details: SavedMap<Detail> }
///
/// self.details.set(&id, &detail);
/// let detail = self.details.get(&id);         // None when nothing was kept under it
/// ```
///
/// Like a [`Saved`] its name on the disk is its type's.
pub struct SavedMap<T>(Rc<Many<T>>);

struct Many<T> {
    name: String,
    holds: PhantomData<T>,
}

impl<T: Serialize + DeserializeOwned + 'static> SavedMap<T> {
    pub fn named(name: impl Into<String>) -> Self {
        Self(Rc::new(Many { name: name.into(), holds: PhantomData }))
    }

    fn name_of(&self, key: &str) -> String {
        format!("{}/{key}", self.0.name)
    }

    pub fn get(&self, key: impl AsRef<str>) -> Option<T> {
        let name = self.name_of(key.as_ref());
        run::reads(Source::Saved(name.clone()));
        let Answer::Saved(Some(blob)) = run::ask(Question::Saved(name.clone())) else {
            return None;
        };
        match decode(&blob.0) {
            Ok(value) => Some(value),
            Err(error) => {
                put_aside(&name, blob, &error);
                None
            }
        }
    }

    /// Keeps `value`, or a borrowed one, under `key`.
    pub fn set(&self, key: impl AsRef<str>, value: impl Borrow<T>) {
        let (key, value) = (key.as_ref(), value.borrow());
        if let Some(value) = run::written(&self.name_of(key), value) {
            self.write(key, value);
        }
    }

    /// Changes what stands under `key`; it begins with the default when nothing does.
    pub fn update(&self, key: impl AsRef<str>, change: impl FnOnce(&mut T))
    where
        T: Default,
    {
        let mut value = self.get(&key).unwrap_or_default();
        change(&mut value);
        self.set(key, value);
    }

    pub fn remove(&self, key: impl AsRef<str>) {
        self.write(key.as_ref(), Blob::default());
    }

    fn write(&self, key: &str, value: Blob) {
        if run::only_reads("changed a `SavedMap`") {
            return;
        }
        let name = self.name_of(key);
        run::save(name.clone(), value);
        run::changed(&Source::Saved(name));
    }
}

impl<T> Clone for SavedMap<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: Serialize + DeserializeOwned + 'static> Default for SavedMap<T> {
    fn default() -> Self {
        Self::named(plain_name(std::any::type_name::<T>()))
    }
}

/// Something that can stand behind a widget: the widget shows it and changes it.
pub trait Bind<V>: Clone + 'static {
    fn bound(&self) -> V;
    fn put(&self, value: V);
    /// [`Bind::bound`] without a copy, where there is a way.
    #[doc(hidden)]
    fn look(&self, look: &mut dyn FnMut(&V)) {
        look(&self.bound());
    }
    /// Its name in the app, for one that lives there ([`crate::view::value`]).
    #[doc(hidden)]
    fn live(&self) -> Option<String> {
        None
    }
}

/// See [`State::among`].
pub struct Among<B, V> {
    own: B,
    values: Rc<[V]>,
}

impl<B: Bind<V>, V> Among<B, V> {
    pub(crate) fn new(own: &B, values: impl IntoIterator<Item = V>) -> Self {
        Self { own: own.clone(), values: values.into_iter().collect() }
    }
}

impl<B: Clone, V> Clone for Among<B, V> {
    fn clone(&self) -> Self {
        Self { own: self.own.clone(), values: Rc::clone(&self.values) }
    }
}

impl<B: Bind<V>, V: Clone + PartialEq + 'static> Bind<usize> for Among<B, V> {
    fn bound(&self) -> usize {
        let now = self.own.bound();
        self.values.iter().position(|own| *own == now).unwrap_or(usize::MAX)
    }
    fn put(&self, at: usize) {
        if let Some(value) = self.values.get(at) {
            self.own.put(value.clone());
        }
    }
}

impl<V: Clone + 'static> Bind<V> for State<V> {
    fn bound(&self) -> V {
        self.get()
    }
    fn put(&self, value: V) {
        self.set(value);
    }
    fn look(&self, look: &mut dyn FnMut(&V)) {
        self.read(look);
    }
}

impl<V: Clone + Serialize + DeserializeOwned + Default + 'static> Bind<V> for Saved<V> {
    fn bound(&self) -> V {
        self.get()
    }
    fn put(&self, value: V) {
        self.set(value);
    }
    fn look(&self, look: &mut dyn FnMut(&V)) {
        self.read(look);
    }
}

/// What a [`Binding`](crate::prelude::Binding) can change: everything that can stand behind a widget
/// but a plain value, which is a copy of its own.
#[diagnostic::on_unimplemented(
    message = "a `Binding<{V}>` cannot change `{Self}`",
    label = "a `State<{V}>`, a `Saved<{V}>` or another `Binding<{V}>` goes here",
    note = "what `.get()` brings is a copy: write `&self.volume` and not `&self.volume.get()`"
)]
pub trait Changeable<V>: Bind<V> {
    /// Changes the value as it is now.
    #[doc(hidden)]
    fn change(&self, change: &mut dyn FnMut(&mut V)) {
        let mut value = self.bound();
        change(&mut value);
        self.put(value);
    }
}

impl<V: Clone + 'static> Changeable<V> for State<V> {
    fn change(&self, change: &mut dyn FnMut(&mut V)) {
        self.update(change);
    }
}

impl<V: Clone + Serialize + DeserializeOwned + Default + 'static> Changeable<V> for Saved<V> {
    fn change(&self, change: &mut dyn FnMut(&mut V)) {
        self.update(change);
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

plain!(bool f64 usize String [f64; 2]);

#[cfg(test)]
mod tests {
    use super::plain_name;

    #[test]
    fn a_saved_value_is_named_after_its_type() {
        assert_eq!(plain_name("league::history::History"), "History");
        assert_eq!(plain_name("alloc::vec::Vec<league::Match>"), "Vec-Match");
    }
}
