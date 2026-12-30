//! What stands in the areas of the app and in the regions of other add-ons: beside what is there,
//! around it or instead of it. And what is given to the points of others.

use std::collections::BTreeSet;

use backspin_contract::area::is_inside;
use backspin_contract::decode;
use backspin_contract::message::Level;
use backspin_contract::place::{Content, Place, Stands, Subject};
use backspin_contract::view::{Kind, Node};

use super::names::Name;
use super::{Added, IsThere, More, Setup, named, shown};
use crate::action::Handler;
use crate::area::{AreaName, TakesBeside, TakesInstead};
use crate::point::{self, Point};
use crate::region::{self, Fills};
use crate::run;
use crate::view::IntoView;

#[expect(clippy::multiple_inherent_impl, reason = "the areas stand in a file of their own")]
impl<T: 'static> Setup<T> {
    /// Adds to an area of the app ([`crate::area`]) or to a region another add-on opened, beside
    /// what is there: `app.beside("league-of-legends/match", Self::tips)`. The method can take what
    /// the region is about ([`crate::region`]). [`More::title`] says what the user calls it.
    pub fn beside<N: TakesBeside, M>(
        &mut self,
        name: N,
        view: impl Fills<T, N::About, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, N::About>> {
        self.stand(Stands::Beside, name.name(), "", view)
    }

    /// Puts something around an area of the app or a region of another add-on. The view holds
    /// [`original()`](crate::region::original) where what is there now goes; one without it is not
    /// shown, for it would take the area away. What several add-ons put around it lies in each
    /// other.
    ///
    /// ```ignore
    /// app.wrap(area::PLAYER_CONTROLS, "Key guide", Self::keys);
    ///
    /// fn keys(&self) -> View {
    ///     column((original(), small("Space plays")))
    /// }
    /// ```
    pub fn wrap<N: AreaName, M>(
        &mut self,
        name: N,
        title: &str,
        view: impl Fills<T, N::About, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, N::About>> {
        self.stand(Stands::Around, name.name(), title, view)
    }

    /// Shows an area of the app or a region of another add-on its own way. The user picks one for
    /// each, by its title. The view can put the parts of the area where it wants them:
    /// `region(area::PLAYER_PICTURE)`. While it shows nothing, the area is as it was.
    ///
    /// ```ignore
    /// app.replace(area::PLAYER, "Coach", Self::player);
    ///
    /// fn player(&self, clip: &Clip) -> View {
    ///     row((self.notes(clip).width(300.0), region(area::PLAYER_PICTURE).grow()))
    /// }
    /// ```
    pub fn replace<N: TakesInstead, M>(
        &mut self,
        name: N,
        title: &str,
        view: impl Fills<T, N::About, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, N::About>> {
        self.stand(Stands::Instead, name.name(), title, view)
    }

    fn stand<S: ?Sized, M>(
        &mut self,
        stands: Stands,
        area: &str,
        title: &str,
        view: impl Fills<T, S, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, S>> {
        let region = area.to_owned();
        let place = Place::Region(area.to_owned());
        let named: Name = named(&view);
        let mut added = Added::standing(named, (place, stands), title);
        added.drawn = Some(std::rc::Rc::new(move |this, about, handlers: &mut Vec<Handler>| {
            let content = shown(view.of(this, &region, about).map(IntoView::into_view), handlers);
            if let Content::View(node) = &content {
                looked_at(node, &region, stands);
            }
            content
        }));
        More::about(&mut self.added, added)
    }

    /// Gives values to a point of another add-on, which draws them its own way
    /// ([`crate::point`]). The method is asked again when a value it read changes, as a view is.
    ///
    /// ```ignore
    /// app.gives::<MatchMarks>(Self::marks);
    /// fn marks(&self, id: MatchId) -> Vec<Mark> { .. }
    /// ```
    pub fn gives<P: Point>(
        &mut self,
        make: impl Fn(&T, P::About) -> P::Value + 'static,
    ) -> More<'_> {
        self.show(named(&make), Place::Point(point::of::<P>()), "", move |this, about, _| {
            let Subject::Own(about) = about else { return Content::Nothing };
            match decode(&about.0) {
                Ok(about) => run::written(P::NAME, &make(this, about))
                    .map_or(Content::Nothing, Content::Value),
                Err(error) => {
                    let says = format!("is about something else than this add-on expects: {error}");
                    run::say_once(Level::Error, P::NAME, &says);
                    Content::Nothing
                }
            }
        })
    }

    /// Opens a region to others by its short name; [`crate::region::region`] puts it into a view.
    pub fn opens(&mut self, region: &str) {
        match region::full_name(region) {
            Some(name) => self.says.regions.push(name),
            None => region::not_ours(region),
        }
    }
}

/// Tells the author what of a view around or instead of `area` the app will not show.
fn looked_at(node: &Node, area: &str, stands: Stands) {
    let holds_original = node.holds_original();
    if stands == Stands::Around && !holds_original {
        let says = "is wrapped by a view without `original()`, which is not shown: put `original()` \
                    where the area goes, or take it over with `app.replace(..)`";
        run::say_once(Level::Error, area, says);
    }
    let mut seen = BTreeSet::new();
    for (name, _) in node.regions().into_iter().filter(|(name, _)| is_inside(name, area)) {
        if holds_original {
            let says = "stands in `original()` already and is not shown twice";
            run::say_once(Level::Error, name, says);
        } else if !seen.insert(name) {
            run::say_once(Level::Error, name, TWICE);
        }
    }
    for (kind, name) in [(Kind::Original, "original()"), (Kind::Added, "added()")] {
        if count(node, &kind) > 1 {
            run::say_once(Level::Error, name, TWICE);
        }
    }
}

const TWICE: &str = "stands in this view twice, and only the first one is shown";

/// How often `kind` stands in a view.
fn count(node: &Node, kind: &Kind) -> usize {
    let own = usize::from(node.kind == *kind);
    own + node.children.iter().map(|child| count(child, kind)).sum::<usize>()
}
