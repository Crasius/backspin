//! How those who stand in one place stand to each other, for the add-on that opened it.
//!
//! ```ignore
//! region("match").about(&own.id).arrange(Arrange::Tabs)
//! region("match").about(&own.id).arrange(Arrange::Grid(2)).titled()
//! region("match").about(&own.id).arrange(Self::two_columns)
//!
//! fn two_columns(&self, parts: &Parts) -> View {
//!     grid(2, parts.iter().map(|part| column((heading(part.title()), part.view()))))
//! }
//! ```
//!
//! What stands in the region itself (`.or(..)`) stays before them. The ways of [`Arrange`] the app
//! lays out itself, at once. A method of the add-on gets what the others are called, never what is
//! in them, and runs again when somebody comes or goes.
//!
//! - Whom it leaves out stands behind the app's "More": nobody hides anybody.
//! - What it puts around one alone, as its heading, is not there while that has nothing to show.
//! - Whoever is new stands below the rest until it has run again.

use std::borrow::Cow;
use std::rc::Rc;

use backspin_contract::message::Level;
use backspin_contract::op::{Answer, Question};
use backspin_contract::view::{Arrange, Arranged, Guest, Icon, Kind};

use super::{Children, IntoView, View};
use crate::contract::group;
use crate::group::Group;
use crate::region::{Region, is_ours};
use crate::run;

/// What [`added`] is until it stands in a view.
pub struct Others;

/// What other add-ons have in the area this view stands instead of. Without it that stands below
/// the view. With it it stands here, and with it what they have there by an older way, as
/// `app.player_details(..)`, which the app then leaves out of its own part.
///
/// ```ignore
/// app.replace(area::PLAYER_DETAILS, "Details as tabs", Self::tabs);
///
/// fn tabs(&self) -> View {
///     added().with(original().titled("Clip")).arrange(Arrange::Tabs)
/// }
/// ```
#[track_caller]
pub fn added() -> View<Others> {
    if run::replaces().is_some() {
        return View::of(Kind::Added);
    }
    let says = "is what others have in the area of an `app.replace(..)`; this view replaces none";
    run::say_once(Level::Error, "added()", says);
    View::of(Kind::Nothing)
}

impl View<Others> {
    /// Parts of this view that stand with them and before them. [`View::titled`] says what the user
    /// calls one.
    #[must_use]
    pub fn with(mut self, parts: impl Children) -> Self {
        self.add(parts);
        self
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "how others stand to each other stands here")]
impl View {
    /// What the user calls it as one of several parts ([`added`]): on its tab, over it, on the line
    /// it folds behind.
    #[must_use]
    #[track_caller]
    pub fn titled(self, title: impl Into<String>) -> Self {
        let mut own = Self::of(Kind::Titled { title: title.into() });
        own.children.push(self);
        own
    }
}

/// Where others stand: a [`region`](crate::region::region) this add-on opens, and [`added`].
pub trait HoldsOthers {}
impl HoldsOthers for Region {}
impl HoldsOthers for Others {}

impl<K: HoldsOthers> View<K> {
    /// How those who stand here stand to each other: a way of [`Arrange`], or a method of the
    /// add-on (module doc).
    #[must_use]
    pub fn arrange<M>(mut self, how: impl Arranges<M>) -> Self {
        if !self.may("arrange") {
            return self;
        }
        let Said { how, known, view } = how.said(&|| self.parts());
        let own = self.arranged();
        own.children.extend(view);
        if let Kind::Arranged(own) = &mut own.kind {
            *own = Arranged { how, known, is_titled: own.is_titled };
        }
        self
    }

    /// With the title of each over it. A tab and a line that folds say it anyway.
    #[must_use]
    pub fn titled(mut self) -> Self {
        if self.may("titled")
            && let Kind::Arranged(own) = &mut self.arranged().kind
        {
            own.is_titled = true;
        }
        self
    }

    fn may(&self, word: &str) -> bool {
        match &self.kind {
            Kind::Region { name, .. } => is_ours(name, word),
            Kind::Added => true,
            _ => false,
        }
    }

    /// The child that says how they stand.
    fn arranged(&mut self) -> &mut View {
        let at = self.children.iter().position(|own| matches!(own.kind, Kind::Arranged(_)));
        let at = at.unwrap_or_else(|| {
            self.children.push(View::of(Kind::Arranged(Arranged::default())));
            self.children.len() - 1
        });
        #[expect(clippy::indexing_slicing, reason = "it was found or pushed a line above")]
        &mut self.children[at]
    }

    /// Everybody here: the parts of the view itself, then the others.
    fn parts(&self) -> Parts {
        let name = match &self.kind {
            Kind::Region { name, .. } => Some(name.clone()),
            _ => run::replaces(),
        };
        let own = self.children.iter().filter(|own| !matches!(own.kind, Kind::Arranged(_)));
        let own = own.enumerate().filter(|_| matches!(self.kind, Kind::Added)).map(|(at, own)| {
            let title = if let Kind::Titled { title } = &own.kind { title.as_str() } else { "" };
            Guest { name: format!("#{at}"), title: title.to_owned(), ..Guest::default() }
        });
        let others = match name.map(|name| run::ask(Question::Guests(name))) {
            Some(Answer::Guests(others)) => others,
            _ => Vec::new(),
        };
        Parts(own.chain(others).map(Part).collect())
    }
}

/// Everybody in a place, in the user's order; the view's own parts stand first.
#[derive(Clone, Debug, Default)]
pub struct Parts(Vec<Part>);

impl Parts {
    pub fn iter(&self) -> std::slice::Iter<'_, Part> {
        self.0.iter()
    }

    pub const fn len(&self) -> usize {
        self.0.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'a> IntoIterator for &'a Parts {
    type Item = &'a Part;
    type IntoIter = std::slice::Iter<'a, Part>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Somebody in a place, as the one who arranges them knows them.
#[derive(Clone, Debug)]
pub struct Part(Guest);

impl Part {
    /// What the user calls it; without a title of its own the name of its add-on.
    pub fn title(&self) -> &str {
        if self.0.title.is_empty() { &self.0.addon } else { &self.0.title }
    }

    pub fn icon(&self) -> Option<Icon> {
        self.0.icon.clone()
    }

    /// The name of its add-on; empty for a part of the view itself.
    pub fn addon(&self) -> &str {
        &self.0.addon
    }

    /// Whether it said that it belongs to `group`, or to one below it. [`Group::own`] is a group of
    /// the add-on that asks; the one the add-on `nas` made so is `Group::named("nas/export", ..)`.
    pub fn is_in(&self, group: Group) -> bool {
        let steps = group::Group::from(group).0;
        let own = self.0.group.as_ref().map(|own| own.0.as_slice()).unwrap_or_default();
        let its = self.0.name.split_once('/').map_or("", |(addon, _)| addon);
        let me = run::id();
        let is_same =
            |(own, step): (&group::Step, &group::Step)| key_of(own, its) == key_of(step, &me);
        own.len() >= steps.len() && own.iter().zip(&steps).all(is_same)
    }

    /// Where it goes. Each stands in the arrangement once.
    #[track_caller]
    pub fn view(&self) -> View {
        View::of(Kind::Guest(self.0.name.clone()))
    }
}

/// The key of a step of a group as every other add-on says it, where `addon` said it.
fn key_of<'s>(step: &'s group::Step, addon: &str) -> Cow<'s, str> {
    if step.is_own { format!("{addon}/{}", step.key).into() } else { step.key.as_str().into() }
}

/// What [`View::arrange`] takes: a way of [`Arrange`], or a method of the add-on,
/// `fn two_columns(&self, parts: &Parts) -> View`.
#[diagnostic::on_unimplemented(
    message = "this does not say how others stand to each other",
    label = "neither `Arrange::..` nor a method that takes `&Parts`",
    note = "write `.arrange(Arrange::Tabs)`, or a method \
            `fn name(&self, parts: &Parts) -> View` and `.arrange(Self::name)`"
)]
pub trait Arranges<M> {
    #[doc(hidden)]
    fn said(&self, parts: &dyn Fn() -> Parts) -> Said;
}

/// How they stand, and the add-on's own tree with whom that was made for.
#[doc(hidden)]
pub struct Said {
    how: Arrange,
    known: Vec<String>,
    view: Option<View>,
}

/// The ways it can be said; the compiler picks one, nobody names them.
#[doc(hidden)]
pub struct Ready;
#[doc(hidden)]
pub struct Own<T>(std::marker::PhantomData<T>);

impl Arranges<Ready> for Arrange {
    fn said(&self, _: &dyn Fn() -> Parts) -> Said {
        Said { how: *self, known: Vec::new(), view: None }
    }
}

impl<T: 'static, V: IntoView, F: Fn(&T, &Parts) -> V> Arranges<Own<T>> for F {
    fn said(&self, parts: &dyn Fn() -> Parts) -> Said {
        let parts = parts();
        let this: Option<Rc<T>> = run::injected();
        let view = this.map(|this| self(&this, &parts).into_view());
        let known = parts.iter().map(|own| own.0.name.clone()).collect();
        Said { how: Arrange::Below, known, view }
    }
}
