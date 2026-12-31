//! Places add-ons open to each other, and the ones the app opens to all ([`crate::area`]). One puts
//! a [`region`] into its view and says what it is about; any other stands beside, around or instead
//! of what is there, and neither knows who else is.
//!
//! ```ignore
//! // `league-of-legends`, in the view of a match:
//! region("match").about(&own.id).or(self.scoreboard(own))
//!
//! // `build-tips`, which has never heard of the page it stands on:
//! app.beside("league-of-legends/match", Self::tips);
//! // `bracket`, which shows the match its own way:
//! app.replace("league-of-legends/match", "Bracket", Self::bracket);
//!
//! fn tips(&self, id: MatchId) -> View { .. }
//! ```
//!
//! The one who opens it writes the short name, everybody else the full one with the add-on's id
//! before it. A second line of a view that has nothing to say about a match is written without:
//! `fn tips(&self) -> View`.
//!
//! What stands around or instead of an area can put any area that lies in it into its own view:
//! `region(area::PLAYER_PICTURE)` in the player. The app draws it there, with what the other
//! add-ons have in it.
//!
//! How those beside what is there stand to each other says [`View::arrange`]: as tabs, in columns,
//! or as a method of yours puts them. In what stands instead of an area [`added`] is where they go.

use std::marker::PhantomData;

use backspin_contract::Blob;
use backspin_contract::area::{self, is_inside};
use backspin_contract::decode;
use backspin_contract::message::Level;
use backspin_contract::place::Subject;
use backspin_contract::view::Kind;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::area::{AnyArea, AreaName, Given};
use crate::run;
pub use crate::view::{Arranges, HoldsOthers, Others, Part, Parts, added};
use crate::view::{Children, View};
pub use backspin_contract::view::Arrange;

/// What a [`region`] is until it stands in a view.
pub struct Region;

/// A place others can add to; `setup` opens it with `app.opens("match")`. Or an area that lies in
/// the one this view stands around or instead of: `region(area::PLAYER_PICTURE)`.
#[track_caller]
pub fn region(name: impl AreaName) -> View<Region> {
    let short = name.name();
    let ours = full_name(short);
    if ours.as_ref().is_some_and(|own| !run::opens(own)) {
        let says = format!(
            "is not opened to others, who cannot stand in it: write `app.opens(\"{short}\")` into \
             `setup`"
        );
        run::say_once(Level::Error, short, &says);
    }
    let name = ours.or_else(|| lies_here(short));
    View::of(name.map_or(Kind::Nothing, |name| Kind::Region { name, subject: Blob::default() }))
}

/// What stood there before this add-on wrapped or replaced it: the app's own area, or what the
/// add-on before this one made of it. It stands in a view once.
///
/// ```ignore
/// app.wrap(area::PLAYER_CONTROLS, "Key guide", Self::keys);
///
/// fn keys(&self) -> View {
///     column((original(), small("Space plays")))
/// }
/// ```
#[track_caller]
pub fn original() -> View {
    if run::stands_in().is_some() {
        return View::of(Kind::Original);
    }
    let says = "is what an area showed before `app.wrap(..)` or `app.replace(..)`; this view stands \
                around none";
    run::say_once(Level::Error, "original()", says);
    View::default()
}

impl View<Region> {
    /// What this one is about, for those who fill it: an id, or any data of the add-on's own.
    #[must_use]
    pub fn about(mut self, value: &impl Serialize) -> Self {
        if let Kind::Region { name, subject } = self.kind_mut()
            && is_ours(name, "about")
            && let Some(written) = run::written(name, value)
        {
            *subject = written;
        }
        self
    }

    /// What stands there while no add-on replaces it. One that does can put it into its own view
    /// with [`original`].
    #[must_use]
    pub fn or(mut self, view: impl Children) -> Self {
        if let Kind::Region { name, .. } = self.kind_mut()
            && is_ours(name, "or")
        {
            self.add(view);
        }
        self
    }
}

/// Whether the region is one this add-on opens itself; what it is about and what stands there is
/// its owner's to say.
pub(crate) fn is_ours(name: &str, word: &str) -> bool {
    let is_ours = is_inside(name, &run::id());
    if !is_ours {
        let says = format!("belongs to whoever opens it, and `.{word}(..)` is theirs to say");
        run::say_once(Level::Error, name, &says);
    }
    is_ours
}

/// The name everybody else writes: `match` of `league-of-legends` as `league-of-legends/match`.
/// `None` for another add-on's.
pub(crate) fn full_name(name: &str) -> Option<String> {
    let id = run::id();
    match name.split_once('/') {
        None => Some(format!("{id}/{name}")),
        Some((owner, _)) => (owner == id).then(|| name.to_owned()),
    }
}

/// The region `name` of another one, where the view that is drawn stands around or instead of an
/// area it lies in. Anywhere else it is not ours to open.
fn lies_here(name: &str) -> Option<String> {
    let stands_in = run::stands_in();
    let is_unknown = area::is_the_apps(name) && area::named(name).is_none();
    let says = match stands_in {
        _ if is_unknown => "is no area of Backspin; `area::` lists them all".to_owned(),
        Some(outer) if is_inside(name, &outer) => return Some(name.to_owned()),
        Some(outer) => {
            format!("does not lie in `{outer}`, which this view stands around or instead of")
        }
        None => {
            not_ours(name);
            return None;
        }
    };
    run::say_once(Level::Error, name, &says);
    None
}

pub(crate) fn not_ours(name: &str) {
    let (id, owner) = (run::id(), name.split('/').next().unwrap_or(name));
    let says = format!(
        "is a place of `{owner}`; `{id}` opens its own: `region(\"..\")`, or wraps or replaces what \
         this one lies in"
    );
    run::say_once(Level::Error, name, &says);
}

/// What stands in a place: a method `fn(&self) -> View`, one with what the place is about, or what
/// makes a component, `Calendar::new`. `S` is what the place is about.
#[diagnostic::on_unimplemented(
    message = "this does not fit the place",
    label = "not a view about what the place is about",
    note = "write a method `fn name(&self) -> View`, or one that takes what the place is about: \
            `fn name(&self, clip: &Clip) -> View` in the player; a closure says what it takes, \
            `|coach: &Self| ..`",
    note = "or name what makes a component: `Calendar::new`, and in the player `Notes::new` with a \
            `Clip` as its only input",
    note = "for a region of another add-on: `fn name(&self, about: Id) -> View`, where `Id` is \
            what it says with `.about(..)`"
)]
pub trait Fills<T, S: ?Sized, M>: 'static {
    #[doc(hidden)]
    type Gives;
    #[doc(hidden)]
    fn of(&self, this: &T, region: &str, about: &Subject) -> Option<Self::Gives>;
}

/// The ways it can be written; the compiler picks one, nobody names them.
#[doc(hidden)]
pub struct Plain;
#[doc(hidden)]
pub struct About<A>(PhantomData<A>);
#[doc(hidden)]
pub struct Typed;
#[doc(hidden)]
pub struct Known<S: ?Sized>(PhantomData<S>);
#[doc(hidden)]
pub struct Made;
#[doc(hidden)]
pub struct MadeFrom;

impl<T, S: ?Sized, V, F: Fn(&T) -> V + 'static> Fills<T, S, Plain> for F {
    type Gives = V;
    fn of(&self, this: &T, _: &str, _: &Subject) -> Option<V> {
        Some(self(this))
    }
}

/// An area of the app by its constant.
impl<T, S: Given + ?Sized, V, F: Fn(&T, &S) -> V + 'static> Fills<T, S, Typed> for F {
    type Gives = V;
    fn of(&self, this: &T, region: &str, about: &Subject) -> Option<V> {
        let given = known::<S>(region, about)?;
        Some(self(this, &given))
    }
}

/// The same by its name.
impl<T, S: Given + ?Sized, V, F: Fn(&T, &S) -> V + 'static> Fills<T, AnyArea, Known<S>> for F {
    type Gives = V;
    fn of(&self, this: &T, region: &str, about: &Subject) -> Option<V> {
        let given = known::<S>(region, about)?;
        Some(self(this, &given))
    }
}

/// What makes a component, `Calendar::new`.
impl<T, S: ?Sized, V, F: Fn() -> V + 'static> Fills<T, S, Made> for F {
    type Gives = V;
    fn of(&self, _: &T, _: &str, _: &Subject) -> Option<V> {
        Some(self())
    }
}

/// The same from what the place is about, `Notes::new` in the player.
impl<T, S: Given + ?Sized, V, F: Fn(S::Owned) -> V + 'static> Fills<T, S, MadeFrom> for F {
    type Gives = V;
    fn of(&self, _: &T, region: &str, about: &Subject) -> Option<V> {
        known::<S>(region, about).map(|given| self(given.into_owned()))
    }
}

/// A region of another add-on, about its own data.
impl<T, A: DeserializeOwned, V, F: Fn(&T, A) -> V + 'static> Fills<T, AnyArea, About<A>> for F {
    type Gives = V;
    fn of(&self, this: &T, region: &str, about: &Subject) -> Option<V> {
        let blob = match about {
            Subject::Own(blob) => blob.0.as_slice(),
            _ => &[],
        };
        match decode::<A>(blob) {
            Ok(about) => Some(self(this, about)),
            Err(error) => {
                misread(region, &format!(": {error}"));
                None
            }
        }
    }
}

fn known<'a, S: Given + ?Sized>(
    region: &str,
    about: &'a Subject,
) -> Option<std::borrow::Cow<'a, S>> {
    let given = S::given(about);
    if given.is_none() {
        misread(region, "");
    }
    given
}

fn misread(region: &str, why: &str) {
    let owner = region.split('/').next().unwrap_or(region);
    let says = format!("of `{owner}` says something else than `{}` expects of it{why}", run::id());
    run::say_once(Level::Warning, region, &says);
}
