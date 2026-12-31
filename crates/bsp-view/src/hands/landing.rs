//! Who gets what the hand carries, in one view.
//!
//! Each node that takes something is asked while it is drawn ([`View::offered`]). When all of the
//! view is drawn, the innermost one under the pointer has it ([`View::lands`]).
//!
//! **Where the neighbours make room** ([`super::ahead`]) an answer moves what is under the pointer,
//! and must not change by that ([`Offers::found`]). The free place belongs to who it was opened
//! beside, and so does where that one stood then, unless somebody else is found there. A pointer
//! that rests never goes back to what it has just left.

use std::sync::Arc;

use backspin_contract::link::Cause;
use backspin_contract::view::{Kind, Look, Node, On, Reaction, Spot, State, Takes, Value};

use super::drops::{Beside, Landing, Mark, Target, Use};
use crate::geometry::{Pos, Rect};
use crate::id::Id;
use crate::stage::Stage;
use crate::view::View;

/// Where a drop goes, as a frame found it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Goes {
    pub to: Id,
    pub spot: Spot,
    is_refused: bool,
    /// Its neighbours make room there.
    pub is_open: bool,
    /// Where `to` was found, with its part of the gaps.
    place: Rect,
    /// Where it went before that, and where the pointer was when it changed.
    before: Option<(Id, Spot)>,
    at: Pos,
}

impl Goes {
    const fn who(&self) -> (Id, Spot) {
        (self.to, self.spot)
    }
}

/// A node that takes what is carried.
#[derive(Clone, Copy, Debug)]
struct Over<'d> {
    id: Id,
    takes: &'d Takes,
    rect: Rect,
    beside: Beside,
    action: Option<u32>,
}

impl<'d> Over<'d> {
    const fn target(&self, held: Option<Spot>) -> Target<'d> {
        let Self { takes, rect, beside, .. } = *self;
        Target { takes, rect, beside, held }
    }
}

/// What the nodes drawn so far are to the pointer.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Offers<'d> {
    /// The innermost one under it.
    over: Option<Over<'d>>,
    /// Who had it in the last frame.
    last: Option<Over<'d>>,
    is_over_itself: bool,
}

impl<'d> Offers<'d> {
    /// Who gets it at `at`, and where on them where that is settled (module doc).
    fn found(&self, goes: Option<&Goes>, at: Pos) -> Option<(Over<'d>, Option<Spot>)> {
        let last = self.last.zip(goes.filter(|own| own.is_open));
        let Some((last, goes)) = last else { return Some((self.over?, None)) };
        let stays = Some((last, Some(goes.spot)));
        let was_there = goes.place.holds(at);
        let Some(over) = self.over else {
            return stays.filter(|_| self.is_over_itself || was_there);
        };
        let is_around = over.id != last.id && over.rect.holds(last.rect.center());
        let spot = over.target(None).spot(at);
        let goes_back = goes.before == Some((over.id, spot)) && goes.at == at;
        if (is_around && was_there) || goes_back { stays } else { Some((over, None)) }
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in files of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// Offers `node`, which stands in `rect`, what the hand carries, and tells its look what that
    /// is to it. For the parts of a painter's own; the core asks for all others itself.
    pub fn offered(&mut self, on: &S::Floor, node: &'d Node, id: Id, rect: Rect) {
        // The lines of a list stand edge to edge, one below the other.
        let is_line = matches!(node.kind, Kind::Item { .. });
        let beside = if is_line { Beside::default() } else { self.given.stands.beside };
        self.offer(on, (&node.look, &node.on), id, (rect, beside));
        if let Some(at) = self.alive.find(node) {
            self.told_of_drops(at, &node.look, id);
        }
    }

    /// Offers what is carried to who looks like this.
    pub(crate) fn offer(
        &mut self,
        on: &S::Floor,
        (look, does): (&'d Look, &'d [Reaction]),
        id: Id,
        (rect, beside): (Rect, Beside),
    ) {
        let Some(takes) = &look.takes else { return };
        let Some(drag) = self.drag.as_deref_mut() else { return };
        let Some(held) = &drag.held else { return };
        let action = does.iter().find(|own| own.on == On::Drop).map(|own| own.action);
        let own = Over { id, takes, rect, beside, action };
        let reach = own.target(None).reach().cut(self.stage.seen(on));
        let at = self.stage.pointer(on).filter(|at| reach.holds(*at));
        let is_over = at.is_some_and(|at| self.stage.is_free(on, at));
        let offers = &mut drag.offers;
        match held.is_for(look) {
            Use::None => {}
            Use::Itself => {
                if is_over {
                    (offers.over, offers.is_over_itself) = (None, true);
                }
            }
            Use::Takes => {
                if is_over {
                    (offers.over, offers.is_over_itself) = (Some(own), false);
                }
                if drag.goes.is_some_and(|goes| goes.to == id) {
                    offers.last = Some(own);
                }
            }
        }
    }

    /// Tells the look of the entry `at` what the hand carries to it.
    pub(crate) fn told_of_drops(&mut self, at: usize, look: &Look, id: Id) {
        if look.takes.is_none() {
            return;
        }
        let held = self.drag.as_deref().and_then(|own| own.held.as_deref());
        let can = held.is_some_and(|held| held.is_for(look) == Use::Takes);
        let goes = self.drag.as_deref().and_then(|own| own.goes);
        let is_refused = goes.filter(|own| can && own.to == id).map(|own| own.is_refused);
        self.alive.tell(at, State::CanDrop, can);
        self.alive.tell(at, State::DropOver, is_refused == Some(false));
        self.alive.tell(at, State::DropRefused, is_refused == Some(true));
    }

    /// All of the view is drawn: what comes of what is carried when the hand lets go now, for the
    /// painter to show. When it `is_let_go` in this frame, the add-on hears of it.
    ///
    /// `from` is the key of what the wall shows, where the user takes the clips out of that
    /// ([`Takes::moves`]).
    pub fn lands(
        &mut self,
        on: &S::Floor,
        from: Option<String>,
        is_let_go: bool,
    ) -> Option<Landing> {
        let drag = self.drag.as_deref()?;
        let held = Arc::clone(drag.held.as_ref()?);
        let (before, can_open) = (drag.goes, drag.can_open());
        let at = self.stage.pointer(on);
        let found = at.and_then(|at| Some((at, drag.offers.found(before.as_ref(), at)?)));
        let Some((at, (over, spot))) = found else {
            if before.is_some() {
                drag.will_go(None, None);
                self.stage.again(on, 0.0);
            }
            return None;
        };
        let target = over.target(spot);
        let mut landing = held.lands(&target, at, from);
        let is_line = matches!(landing.mark, Mark::Line { .. });
        let is_open = is_line && can_open && over.beside.is_open && !landing.is_refused;
        if is_open {
            landing.mark = Mark::Open;
        }
        let (to, spot, is_refused) = (over.id, landing.drop.spot, landing.is_refused);
        let same = before.filter(|own| own.who() == (to, spot) && own.is_open == is_open);
        if same.is_none_or(|own| own.is_refused != is_refused) {
            self.stage.again(on, 0.0);
        }
        // Where it was found and what was before it stay those of when it changed.
        let goes = same.map_or_else(
            || {
                let (place, before) = (target.reach(), before.map(|own| own.who()));
                Goes { to, spot, is_refused, is_open, place, before, at }
            },
            |own| Goes { is_refused, ..own },
        );
        let let_go = is_let_go.then(|| self.waits(on));
        if let Some(drag) = self.drag.as_deref() {
            drag.will_go(Some(goes), let_go);
        }
        if let Some(action) = over.action.filter(|_| is_let_go) {
            // One that is refused is told as well: what refused it says so aloud.
            self.stage.send(action, Value::Drop(landing.drop.clone()), Cause::User);
        }
        Some(landing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(top: f32, bottom: f32) -> Rect {
        Rect::new(Pos::new(0.0, top), Pos::new(200.0, bottom))
    }

    /// What is carried goes before a card that stood between 0 and 40 in a column down to 400, and
    /// has made room.
    #[test]
    fn an_open_place_stays_open_until_somebody_else_is_found() {
        let order = Takes { beside: "Here".into(), ..Takes::default() };
        let column = Takes { items: "Into it".into(), ..Takes::default() };
        let over = |own: &str, takes, rect| {
            let beside = Beside { is_open: true, ..Beside::default() };
            Over { id: Id::of(own), takes, rect, beside, action: None }
        };
        let card = over("card", &order, rect(48.0, 88.0));
        let around = over("column", &column, rect(0.0, 400.0));
        let other = over("other", &order, rect(96.0, 136.0));
        let goes = Goes {
            to: card.id,
            spot: Spot::Before,
            is_refused: false,
            is_open: true,
            place: rect(0.0, 40.0),
            before: Some((other.id, Spot::Before)),
            at: Pos::new(10.0, 110.0),
        };
        let found = |over: Option<Over<'_>>, is_over_itself: bool, y: f32| {
            let offers = Offers { over, last: Some(card), is_over_itself };
            let found = offers.found(Some(&goes), Pos::new(10.0, y));
            found.map(|(own, spot)| (own.id, spot))
        };
        let stays = Some((card.id, Some(Spot::Before)));
        assert_eq!(found(None, true, 200.0), stays, "over the free place");
        assert_eq!(found(Some(around), false, 39.0), stays, "the column is only around it");
        assert_eq!(found(Some(around), false, 300.0), Some((around.id, None)));
        assert_eq!(found(None, false, 39.0), stays, "where the card stood");
        assert_eq!(found(None, false, 300.0), None);
        assert_eq!(found(Some(other), false, 111.0), Some((other.id, None)), "it moved on");
        assert_eq!(found(Some(other), false, 110.0), stays, "it rests: no way back");
        assert_eq!(found(Some(card), false, 80.0), Some((card.id, None)), "its other edge");
    }
}
