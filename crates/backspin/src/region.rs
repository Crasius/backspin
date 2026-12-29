//! Places add-ons open to each other. One puts a [`region`] into its view and says what it is
//! about; any other fills it, and neither knows who else is there.
//!
//! ```ignore
//! // `league-of-legends`, in the view of a match:
//! region("match").about(&own.id)
//!
//! // `build-tips`, which has never heard of the page it stands on:
//! app.region("league-of-legends/match", Self::tips);
//!
//! fn tips(&self, id: MatchId) -> View { .. }
//! ```
//!
//! The one who opens it writes the short name, everybody else the full one with the add-on's id
//! before it. A second line of a view that has nothing to say about a match is written without:
//! `fn tips(&self) -> View`.

use std::marker::PhantomData;

use backspin_contract::Blob;
use backspin_contract::decode;
use backspin_contract::message::Level;
use backspin_contract::place::Subject;
use backspin_contract::view::Kind;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::run;
use crate::view::View;

/// What a [`region`] is until it stands in a view.
pub struct Region;

/// A place others can add to; `setup` opens it with `app.opens("match")`.
pub fn region(name: &str) -> View<Region> {
    let full = full_name(name);
    View::of(full.map_or(Kind::Nothing, |name| Kind::Region { name, subject: Blob::default() }))
}

impl View<Region> {
    /// What this one is about, for those who fill it: an id, or any data of the add-on's own.
    #[must_use]
    pub fn about(mut self, value: &impl Serialize) -> Self {
        if let Kind::Region { name, subject } = self.kind_mut()
            && let Some(written) = run::written(name, value)
        {
            *subject = written;
        }
        self
    }
}

/// The name everybody else writes: `match` of `league-of-legends` as `league-of-legends/match`.
/// Another add-on's place is not ours to open.
pub(crate) fn full_name(name: &str) -> Option<String> {
    let id = run::id();
    match name.split_once('/') {
        None => Some(format!("{id}/{name}")),
        Some((owner, _)) if owner == id => Some(name.to_owned()),
        Some((owner, _)) => {
            let says = format!("is a place of `{owner}`; `{id}` opens its own: `region(\"..\")`");
            run::say_once(Level::Error, name, &says);
            None
        }
    }
}

/// A method that fills a region: `fn(&self) -> View`, or with what the region is about.
#[diagnostic::on_unimplemented(
    message = "this does not fill a region",
    label = "not a view for a region",
    note = "write a method `fn name(&self) -> View` or `fn name(&self, about: Id) -> View`, where `Id` is what the other add-on says with `.about(..)`"
)]
pub trait Fills<T, M>: 'static {
    #[doc(hidden)]
    fn view(&self, this: &T, region: &str, about: &Subject) -> Option<View>;
}

/// The ways it can be written; the compiler picks one, nobody names them.
#[doc(hidden)]
pub struct Plain;
#[doc(hidden)]
pub struct About<A>(PhantomData<A>);

impl<T, F: Fn(&T) -> View + 'static> Fills<T, Plain> for F {
    fn view(&self, this: &T, _: &str, _: &Subject) -> Option<View> {
        Some(self(this))
    }
}

impl<T, A: DeserializeOwned, F: Fn(&T, A) -> View + 'static> Fills<T, About<A>> for F {
    fn view(&self, this: &T, region: &str, about: &Subject) -> Option<View> {
        let blob = match about {
            Subject::Own(blob) => blob.0.as_slice(),
            _ => &[],
        };
        match decode::<A>(blob) {
            Ok(about) => Some(self(this, about)),
            Err(error) => {
                let owner = region.split('/').next().unwrap_or(region);
                let says = format!(
                    "of `{owner}` says something else than `{}` expects of it: {error}",
                    run::id()
                );
                run::say_once(Level::Warning, region, &says);
                None
            }
        }
    }
}
