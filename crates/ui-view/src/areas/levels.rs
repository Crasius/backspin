//! Who is in an area in this frame, and what each of them shows there.

use std::rc::Rc;

use backspin_contract::area;
use backspin_contract::link::About;
use backspin_contract::place::Content;
use backspin_contract::view::Node;

use super::nest::Nest;
use super::{At, Spot, Surface};
use crate::limits::{self, Refused};
use crate::places::{Added, Here, Places, Seen};

/// The view of an add-on in an area.
pub(super) struct Level {
    pub added: Rc<Added>,
    seen: Seen,
    /// What lies around it.
    pub nest: Nest,
}

impl Level {
    pub fn node(&self) -> Option<&Node> {
        view(&self.seen.content)
    }

    pub const fn about(&self) -> &About {
        &self.seen.about
    }

    pub const fn is_resting(&self) -> bool {
        self.seen.is_resting
    }
}

/// Something other add-ons have in an area that a replacement put nowhere.
pub(super) struct LeftOut {
    pub added: Rc<Added>,
    /// The area it stands in, and what that is about.
    pub area: String,
    pub about: About,
    /// It is a view of its own; anything else is seen in its area only.
    pub is_view: bool,
}

/// Everybody in an area, as they stand in this frame.
#[derive(Default)]
pub(super) struct Levels {
    /// The outermost first.
    pub around: Vec<Level>,
    pub instead: Option<Level>,
    /// Each with its view, or why it is not shown.
    pub beside: Vec<(Rc<Added>, Result<Level, Refused>)>,
    pub left_out: Vec<LeftOut>,
    /// How deep the views are together that stand around what was there before all add-ons.
    pub depth: usize,
}

impl Levels {
    pub fn of(places: &Places, surface: &dyn Surface, at: &At<'_>, here: &Here) -> Self {
        let Spot { area, about, game } = at.spot;
        let fits = |added: &&Rc<Added>| is_for(added, game);
        let mut own = Self { depth: at.nest.levels(), ..Self::default() };
        let Some(mut nest) = at.nest.enter(area) else {
            let refused = here.beside.iter().filter(fits);
            own.beside = refused.map(|added| (Rc::clone(added), Err(Refused::Large))).collect();
            return own;
        };
        let stands = |added: &Rc<Added>, nest: &mut Nest, has_place: fn(&Node) -> bool| {
            let seen = places.stands_now(added, about, at.now.time)?;
            let size = limits::size(view(&seen.content).filter(|node| has_place(node))?);
            if !nest.takes(size) {
                return None;
            }
            let around = std::mem::replace(nest, nest.deeper(size.levels));
            Some(Level { added: Rc::clone(added), seen, nest: around })
        };
        for added in here.around.iter().rev().filter(fits) {
            own.around.extend(stands(added, &mut nest, Node::holds_original));
        }
        // One for this game goes before one for all.
        let mut instead: Vec<_> = here.instead.iter().filter(fits).collect();
        instead.sort_by_key(|added| added.contribution.game.is_none());
        let around = nest.clone();
        own.instead = instead.into_iter().find_map(|added| stands(added, &mut nest, |_| true));
        own.depth = nest.levels();
        let beside = here.beside.iter().filter(fits).filter_map(|added| {
            let seen = places.stands_now(added, about, at.now.time)?;
            let size = limits::size(view(&seen.content)?);
            let nest = around.clone();
            let level = Level { added: Rc::clone(added), seen, nest };
            let shown = if around.takes(size) { Ok(level) } else { Err(Refused::Large) };
            Some((Rc::clone(added), shown))
        });
        own.beside = beside.collect();
        own.left_out = own.left_out(places, surface, at);
        own
    }

    /// What the replacement put nowhere and somebody else stands in.
    fn left_out(&self, places: &Places, surface: &dyn Surface, at: &At<'_>) -> Vec<LeftOut> {
        let Some((level, root)) = self.instead.as_ref().and_then(|own| Some((own, own.node()?)))
        else {
            return Vec::new();
        };
        if root.holds_original() {
            return Vec::new();
        }
        let puts = root.regions();
        let is_put =
            |name: &str| puts.iter().any(|(own, _)| *own == name || area::is_inside(name, own));
        let is_other =
            |added: &&Rc<Added>| added.addon != level.added.addon && is_for(added, at.spot.game);
        let mut left = Vec::new();
        for (name, here) in places.inside(at.spot.area) {
            if is_put(&name) {
                continue;
            }
            let about = surface.about(&name).unwrap_or_else(|| at.spot.about.clone());
            let all = here.around.iter().chain(&here.instead).map(|own| (own, false));
            for (added, is_view) in all.chain(here.beside.iter().map(|own| (own, true))) {
                let seen = Some(added).filter(is_other);
                let seen = seen.and_then(|own| places.stands_now(own, &about, at.now.time));
                if seen.is_some_and(|own| view(&own.content).is_some()) {
                    let (added, area, about) = (Rc::clone(added), name.clone(), about.clone());
                    left.push(LeftOut { added, area, about, is_view });
                }
            }
        }
        let inside = area::named(at.spot.area).into_iter().flat_map(area::AppArea::inside);
        for own in inside.filter(|own| !is_put(own.name)) {
            for added in own.holds.iter().flat_map(|place| places.at(place, at.spot.game)) {
                if added.addon == level.added.addon {
                    continue;
                }
                let is_view = match places.show(&added, at.spot.about.clone()).as_deref() {
                    Some(Content::View(node)) if !node.kind.is_nothing() => true,
                    Some(Content::Marks(marks)) if !marks.is_empty() => false,
                    _ => continue,
                };
                let (area, about) = (own.name.to_owned(), at.spot.about.clone());
                left.push(LeftOut { added, area, about, is_view });
            }
        }
        left
    }
}

/// Whether something for one game is there for this one.
pub(super) fn is_for(added: &Added, game: Option<&str>) -> bool {
    added.contribution.game.as_deref().is_none_or(|own| Some(own) == game)
}

/// What is to be drawn of it, where that is anything.
pub(super) fn view(content: &Content) -> Option<&Node> {
    match content {
        Content::View(node) if !node.kind.is_nothing() => Some(node),
        _ => None,
    }
}
