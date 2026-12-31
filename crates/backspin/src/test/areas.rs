//! An area of the app with the add-on in it, without the app, and a point without the others.

use std::collections::BTreeSet;

use backspin_contract::area::{self, is_inside};
use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::message::{Changed, ToAddon};
use backspin_contract::op::Query;
use backspin_contract::place::{Content, Contribution, Stands, WallFilter};
use backspin_contract::point::{Gift, Point};
use backspin_contract::view::Guest;
use backspin_contract::{Blob, answer, decode, encode};
use serde::Serialize;

use super::seen::names::{OrSay, not_there};
use super::{Around, Op, Place, Shown, Subject, TestApp};
use crate::area::{AnyArea, AreaName};
use crate::setup::OnWall;
use crate::{Addon, point};

/// What a test can say an area is about: a clip for the player, `()` for a page of the settings.
#[diagnostic::on_unimplemented(
    message = "the area is about something else",
    note = "say a clip of the test for the player, clips for the bar of a selection, a game for \
            the library, and `()` for a page of the settings; for a region of another add-on what \
            that says it is about, as `&MatchId(7)`"
)]
pub trait AboutArea<S: ?Sized> {
    #[doc(hidden)]
    fn subject<T: Addon>(self, app: &TestApp<T>) -> Subject;
}

impl AboutArea<()> for () {
    fn subject<T: Addon>(self, _: &TestApp<T>) -> Subject {
        Subject::None
    }
}

impl AboutArea<AnyArea> for () {
    fn subject<T: Addon>(self, _: &TestApp<T>) -> Subject {
        Subject::None
    }
}

impl AboutArea<Clip> for ClipId {
    fn subject<T: Addon>(self, app: &TestApp<T>) -> Subject {
        Subject::Clip(Box::new(app.clip_now(self)))
    }
}

impl AboutArea<AnyArea> for ClipId {
    fn subject<T: Addon>(self, app: &TestApp<T>) -> Subject {
        Subject::Clip(Box::new(app.clip_now(self)))
    }
}

/// A region of another add-on, about what that says of it with `.about(..)`: the add-on's own type or
/// one that is written the same way.
impl<A: Serialize> AboutArea<AnyArea> for &A {
    fn subject<T: Addon>(self, _: &TestApp<T>) -> Subject {
        Subject::Own(Blob(encode(self)))
    }
}

impl<I: IntoIterator<Item = ClipId>> AboutArea<[Clip]> for I {
    fn subject<T: Addon>(self, app: &TestApp<T>) -> Subject {
        Subject::Clips(self.into_iter().map(|clip| app.clip_now(clip)).collect())
    }
}

/// The id of a game.
impl AboutArea<str> for &str {
    fn subject<T: Addon>(self, _: &TestApp<T>) -> Subject {
        Subject::Game(self.to_owned())
    }
}

/// The wall with all clips of a game.
impl AboutArea<OnWall> for &str {
    fn subject<T: Addon>(self, app: &TestApp<T>) -> Subject {
        let game = Some(self.to_owned());
        let clips = app.library.find(&Query { game: game.clone(), ..Query::default() });
        let clips = clips.into_iter().map(|clip| clip.id).collect();
        Subject::Wall(app.library.wall(WallFilter { game, ..WallFilter::default() }, clips))
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "the app's part for its areas")]
impl<T: Addon> TestApp<T> {
    /// Looks at what the add-on shows instead of an area (`app.replace(..)`), about a clip where it
    /// is an area of the player.
    ///
    /// ```ignore
    /// let player = app.replaced(area::PLAYER, clip);
    /// assert!(player.sees("Notes"));
    /// assert_eq!(player.leaves_out(), ["backspin/player/actions"]);
    /// ```
    ///
    /// # Panics
    /// When `setup` replaces no such area.
    #[track_caller]
    pub fn replaced<N: AreaName>(
        &mut self,
        name: N,
        about: impl AboutArea<N::About>,
    ) -> Shown<'_, T> {
        let about = about.subject(self);
        self.standing(Stands::Instead, name.name(), about)
    }

    /// Looks at what the add-on puts around an area (`app.wrap(..)`).
    ///
    /// # Panics
    /// When `setup` wraps no such area.
    #[track_caller]
    pub fn wrapped<N: AreaName>(
        &mut self,
        name: N,
        about: impl AboutArea<N::About>,
    ) -> Shown<'_, T> {
        let about = about.subject(self);
        self.standing(Stands::Around, name.name(), about)
    }

    /// Looks at what the add-on puts beside what is in an area (`app.beside(..)`).
    ///
    /// # Panics
    /// When `setup` puts nothing beside such an area.
    #[track_caller]
    pub fn beside<N: AreaName>(
        &mut self,
        name: N,
        about: impl AboutArea<N::About>,
    ) -> Shown<'_, T> {
        let about = about.subject(self);
        self.standing(Stands::Beside, name.name(), about)
    }

    /// Other add-ons have something in a region this one opens, or in an area it shows its own way
    /// ([`guest`](super::guest)); those that were there before go. A view that arranges them with a
    /// method of its own draws anew.
    ///
    /// ```ignore
    /// app.has_guests("match", [guest("Build tips", "Tips"), guest("Notes", "")]);
    /// assert!(app.page("matches").sees("Tips"));
    /// ```
    ///
    /// # Panics
    /// When `setup` opens no such region.
    #[track_caller]
    pub fn has_guests(&mut self, place: impl AreaName, guests: impl IntoIterator<Item = Guest>) {
        let name = place.name();
        let is_it = |own: &String| own.rsplit('/').next() == Some(name);
        let is_open = name.contains('/') || self.setup.regions.iter().any(is_it);
        let all = self.setup.regions.iter().cloned();
        let called = format!("`setup` opens no region `{name}`: `app.opens(\"{name}\")`");
        assert!(is_open, "{}", not_there(&called, all));
        let name = if name.contains('/') { name.to_owned() } else { format!("{}/{name}", self.id) };
        self.library.guests.borrow_mut().insert(name, guests.into_iter().collect());
        self.tell(ToAddon::Changed(Changed::Guests));
    }

    /// Whether what the add-on puts beside what is in an area is there at all
    /// ([`when`](crate::setup::More::when)).
    ///
    /// # Panics
    /// When `setup` puts nothing beside such an area.
    #[track_caller]
    pub fn has_beside<N: AreaName>(&mut self, name: N, about: impl AboutArea<N::About>) -> bool {
        let about = Subject::Whether(Box::new(about.subject(self)));
        !self.standing(Stands::Beside, name.name(), about).is_empty()
    }

    /// What the add-on gives to a point of another one (`app.gives::<MatchMarks>(..)`), about what
    /// that says it is about.
    ///
    /// ```ignore
    /// assert_eq!(app.gives::<MatchMarks>(&MatchId(7)).len(), 2);
    /// ```
    ///
    /// # Panics
    /// When `setup` gives nothing to it.
    #[track_caller]
    pub fn gives<P: point::Point>(&mut self, about: &P::About) -> P::Value {
        let about = Subject::Own(Blob(encode(about)));
        let value = match self.look(&Place::Point(point::of::<P>()), about) {
            Content::Value(value) => decode(&value.0).ok(),
            _ => None,
        };
        value.or_say(|| format!("nothing was given to `{}`", P::NAME))
    }

    /// Other add-ons give to a point this one reads, each by its name; `None` is still on its way.
    /// What was given before goes.
    ///
    /// ```ignore
    /// app.has_gifts::<MatchMarks>(&MatchId(7), [("Build tips", Some(marks)), ("Notes", None)]);
    /// assert!(app.page("matches").sees("Boots bought"));
    /// ```
    pub fn has_gifts<P: point::Point>(
        &mut self,
        about: &P::About,
        gifts: impl IntoIterator<Item = (&'static str, Option<P::Value>)>,
    ) {
        let gifts = gifts.into_iter().map(|(addon, value)| Gift {
            addon: addon.to_owned(),
            value: value.map(|own| Blob(encode(&own))),
        });
        self.is_given((point::of::<P>(), encode(about)), gifts.collect());
    }

    fn is_given(&mut self, to: (Point, Vec<u8>), gifts: Vec<Gift>) {
        let data = answer::GIFTS.write(&gifts);
        let is_it = |op: &Op| matches!(op, Op::Point { point, about, .. } if (point, &about.0) == (&to.0, &to.1));
        let reads = self.open.iter().filter(|(_, op)| is_it(op));
        let reads: Vec<_> = reads.map(|(ticket, _)| *ticket).collect();
        self.gifts.insert(to, gifts);
        for ticket in reads {
            self.tell(ToAddon::Progress { ticket, data: data.clone() });
        }
    }

    /// Whether `other` gives something else than before to a point this one reads.
    pub(super) fn takes_gifts_of<U: Addon>(&mut self, other: &mut TestApp<U>) -> bool {
        let reads = self.open.iter().filter_map(|(_, op)| match op {
            Op::Point { point, about, .. } => Some((point.clone(), about.0.clone())),
            _ => None,
        });
        let mut is_new = false;
        for to in reads.collect::<BTreeSet<_>>() {
            let place = Place::Point(to.0.clone());
            if !other.setup.contributions.iter().any(|own| own.place == place) {
                continue;
            }
            let value = match other.look(&place, Subject::Own(Blob(to.1.clone()))) {
                Content::Value(value) => Some(value),
                _ => None,
            };
            let was = self.gifts.get(&to).cloned().unwrap_or_default();
            let mut now: Vec<Gift> =
                was.iter().filter(|own| own.addon != other.id).cloned().collect();
            if value.is_some() {
                now.push(Gift { addon: other.id.clone(), value });
            }
            now.sort_by(|one, two| one.addon.cmp(&two.addon));
            if now != was {
                self.is_given(to, now);
                is_new = true;
            }
        }
        is_new
    }

    /// What the add-on `id` gave goes with it.
    pub(super) fn loses_gifts_of(&mut self, id: &str) {
        for (to, was) in self.gifts.clone() {
            let now: Vec<Gift> = was.iter().filter(|own| own.addon != id).cloned().collect();
            if now.len() != was.len() {
                self.is_given(to, now);
            }
        }
    }

    #[track_caller]
    fn standing(&mut self, stands: Stands, area: &str, about: Subject) -> Shown<'_, T> {
        let place = Place::Region(area.to_owned());
        let is_it = |own: &&Contribution| own.place == place && own.stands == stands;
        let own = self.setup.contributions.iter().find(is_it).map(|own| own.id.clone());
        let own = own.unwrap_or_else(|| {
            let call = match stands {
                Stands::Around => "wrap",
                Stands::Instead => "replace",
                Stands::Beside | Stands::Newer => "beside",
            };
            panic!("`setup` says no `app.{call}(..)` about `{area}`")
        });
        let view = self.open_view(own, about);
        Shown { app: Around::Test(self), view }
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "what a view does with an area stands here")]
impl<T: Addon> Shown<'_, T> {
    /// Whether what stood there before has a place in the view
    /// ([`original()`](crate::region::original)).
    pub fn has_original(&self) -> bool {
        self.tree().holds_original()
    }

    /// The areas and regions the view puts somewhere, by their names from top to bottom.
    pub fn areas(&self) -> Vec<&str> {
        self.tree().regions().into_iter().map(|(name, _)| name).collect()
    }

    /// The parts of the area the view stands around or instead of that it puts nowhere: they are
    /// gone for the user, and what other add-ons have in them stands behind the app's "More".
    pub fn leaves_out(&self) -> Vec<&'static str> {
        let own = self.app.subjects.get(&self.view).map(|(own, _)| own);
        let own = self.app.setup.contributions.iter().find(|added| Some(&added.id) == own);
        let Some(Contribution { place: Place::Region(outer), .. }) = own else {
            return Vec::new();
        };
        if self.has_original() {
            return Vec::new();
        }
        let puts = self.areas();
        let is_put = |name: &str| puts.iter().any(|own| *own == name || is_inside(name, own));
        let inside = area::named(outer).into_iter().flat_map(area::AppArea::inside);
        inside.map(|own| own.name).filter(|name| !is_put(name)).collect()
    }
}
