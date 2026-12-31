//! A node in its rect: what the hand on it changes, its surface, itself, and what lies over it.

use backspin_contract::view::{Keys, Node, On, State, Tone, Value};

use super::{View, parts_beside, takes_click};
use crate::alive::turned;
use crate::geometry::{Inset, Rect};
use crate::id::Id;
use crate::kind::{Here, Owner, Stands, Widget as _, nature, table, widget};
use crate::look;
use crate::paint::surface::{Group, Surface};
use crate::paint::{Ground, Seen};
use crate::stage::{Color, Paint, Reach, Round, Stage};

#[expect(clippy::multiple_inherent_impl, reason = "sizes and drawing are two topics")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// Draws `node` in `rect`, which [`Self::wide`] and [`Self::high`] gave it.
    pub fn draw(&mut self, on: &mut S::Floor, node: &'d Node, id: Id, rect: Rect) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        if node.action(On::Arrive).is_some()
            && let Some(is_new) = self.stage.came(on, id)
        {
            self.act(node, On::Arrive, Value::Bool(is_new));
        }
        table::line_up(self, on, node, id);
        let own = self.own(node);
        let listed = self.list(on, (node, id), rect);
        let before = self.give(&own, Some(rect.width()));
        self.given.stands = before.holds;
        self.given.holds = before.holds.of_parts(id, parts_beside(node, &own), rect.min);
        match self.glides(on, id, rect, before.holds) {
            Some(shift) => {
                let group = Group { shift, ..Group::of(rect.min) };
                S::group(self, on, &group, |view, on| view.drawn(on, (node, id), rect, own.pad));
            }
            None => self.drawn(on, (node, id), rect, own.pad),
        }
        self.list_as_drawn(listed, self.alive.find(node), node);
        self.given = before;
    }

    fn drawn(&mut self, on: &mut S::Floor, (node, id): (&'d Node, Id), rect: Rect, pad: Inset) {
        if let Some(at) = self.alive.find(node) {
            return self.lively(on, (node, id, at), rect, pad);
        }
        S::inside(self, on, node, id, rect, |view, on| {
            let here = view.stand(on, (node, id), (rect, pad), None).0;
            widget!(node, widget => widget.draw(view, on, here));
        });
    }

    /// Draws a node that has an entry of its own: what it does with the hand on it comes first, for
    /// that decides how it looks.
    fn lively(
        &mut self,
        on: &mut S::Floor,
        (node, id, at): (&'d Node, Id, usize),
        rect: Rect,
        pad: Inset,
    ) {
        let rect = self.hugged(on, (node, id), rect);
        let found = self.reached(on, at, (rect, None), |_| true);
        let surface = (!is_answering(node)).then(|| id.with("surface"));
        self.feel(on, at, surface, found.is_over());
        if let Some(now) = self.turned_to(on, at) {
            self.alive.note(at, |own| own.turned = Some(now));
        }
        if node.look.clip.is_some() {
            let is_lit = node.look.is_selected || self.is_picked(node);
            self.alive.tell(at, State::Selected, is_lit);
        }
        let (seen, rests) = self.paint_of(at);
        let mut group = seen.group(rect);
        if seen.is_hidden && !node.look.can_be_revealed() {
            return;
        }
        let is_unseen = seen.is_hidden && !self.is(at, State::FocusWithin);
        if is_unseen {
            // The keyboard reaches one that it would show, so that one is there without being seen.
            group.opacity = 0.0;
        } else {
            self.lies_on_top(at, &found);
            if let Some(cursor) = seen.cursor.filter(|_| found.is_over()) {
                self.stage.cursor(on, cursor);
            }
        }
        self.given.ink = seen.ink.or(self.given.ink);
        let look = (has_look(&seen)).then_some(seen);
        let draw = |view: &mut Self, on: &mut S::Floor| {
            S::inside(view, on, node, id, rect, |view, on| {
                let (here, rim) = view.stand(on, (node, id), (rect, pad), look);
                widget!(node, widget => widget.draw(view, on, here));
                if let Some(rim) = rim {
                    view.stage.paint(on, Paint::Surface(&rim));
                }
                if is_answering(node) {
                    view.show_forced(on, (node, at), rect, false);
                }
            });
        };
        if group.is_none() {
            draw(self, on);
        } else {
            let still = rests.map_or(group, |own| Group { opacity: 1.0, ..own.group(rect) });
            self.groups.push(still);
            if is_unseen {
                self.unseen(|view| S::group(view, on, &group, draw));
            } else {
                S::group(self, on, &group, draw);
            }
            self.groups.pop();
        }
        self.comes(on, at, rect);
        self.above(on, at, rect);
    }

    /// The part of its room that a node is seen in, and so where the hand finds it and what opens
    /// from it stands: a button in a wide column does not fill that.
    fn hugged(&mut self, on: &S::Floor, (node, id): (&'d Node, Id), rect: Rect) -> Rect {
        let own = self.own(node);
        if !nature(node).hugs || own.width.is_some() || own.grow > 0.0 {
            return rect;
        }
        rect.with_right(rect.max.x.min(rect.min.x + self.wide(on, node, id)))
    }

    /// Scrolls to a node that has just begun to ask for it.
    fn comes(&mut self, on: &mut S::Floor, at: usize, rect: Rect) {
        let asks = self.alive.entry(at).is_some_and(|own| own.what.look().comes_into_view);
        let mut has_come = false;
        self.alive.note(at, |own| has_come = std::mem::replace(&mut own.has_come, asks));
        if asks && !has_come {
            self.stage.scroll_to(on, self.seen_at(rect));
        }
    }

    /// Where the parts of a node stand, once what lies under it is drawn; and the line around it,
    /// where that is drawn when they are.
    fn stand(
        &mut self,
        on: &mut S::Floor,
        (node, id): (&'d Node, Id),
        (rect, pad): (Rect, Inset),
        seen: Option<Seen>,
    ) -> (Here<'d>, Option<Surface>) {
        let stands = nature(node).stands;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a byte of them"
        )]
        let corners = seen.as_ref().and_then(|own| own.corners).map(|own| {
            let rect = rect.inset(pad);
            crate::paint::outline::fitting(own, rect).map(|own| own.min(255.0) as u8)
        });
        match stands {
            Stands::Control | Stands::Line => {
                let rim = self.rim(node, rect, seen);
                (Here { node, id, rect, owner: None, corners }, rim)
            }
            Stands::Plate | Stands::Bare | Stands::Card | Stands::Surface => {
                let (owner, rim) = self.surface(on, (node, id), rect, stands, seen);
                (Here { node, id, rect: rect.inset(pad), owner, corners }, rim)
            }
        }
    }

    /// The line around one of the app's own controls, which has a ground of its own: what the
    /// add-on says, and else the one around a value that will not do.
    fn rim(&self, node: &Node, rect: Rect, seen: Option<Seen>) -> Option<Surface> {
        let is_wrong = self.alive.find(node).is_some_and(|at| self.is(at, State::Invalid));
        if seen.as_ref().is_none_or(|own| own.edge.is_none()) && !is_wrong {
            return None;
        }
        let bad = is_wrong.then(|| ([1.0; 4], self.stage.tint(Color::Tone(Tone::Bad))));
        let corners = [Round::Control.radius(); 4];
        let ground = Ground { edge: bad, corners, ..Ground::default() };
        let surface = seen.unwrap_or_default().surface(rect, &ground);
        surface.line.is_some().then(|| Surface { fills: Vec::new(), shade: 0.0, ..surface })
    }

    /// What lies under a node that is no control: the ground of a card, and the plate of what can be
    /// clicked; who it is when the user can click it, and the line that goes over what is in it.
    fn surface(
        &mut self,
        on: &mut S::Floor,
        (node, id): (&'d Node, Id),
        rect: Rect,
        stands: Stands,
        seen: Option<Seen>,
    ) -> (Option<Owner>, Option<Surface>) {
        let is_selected = self.is_lit(node);
        let own_id = id.with("surface");
        let at = self.alive.find(node);
        let reach = Reach::of(node, own_id, self.seen_at(rect), is_selected);
        let is_under = !self.under.is_unseen;
        let reach = reach.map(|reach| Reach { is_under, ..reach }).map(|reach| match at {
            Some(at) => self.reach(on, at, reach),
            None => reach,
        });
        // What can be taken in the hand answers it as what can be clicked does.
        let is_used = |own: &Reach<'_>| own.is_clickable || own.look.drags.is_some();
        let is_used = reach.as_ref().is_some_and(is_used);
        self.ordered(node, own_id);
        let owner = reach.map(|reach| {
            let touch = self.stage.touch(on, &reach);
            self.offered(on, node, id, reach.rect);
            match at {
                // Whom the pointer and the keys are for is found when all of the view is drawn.
                Some(at) => {
                    if touch.is_asked {
                        self.click_on(on, at, Keys::default());
                    }
                }
                _ if touch.is_double_clicked && node.action(On::Open).is_some() => {
                    self.act(node, On::Open, Value::None);
                }
                _ => {
                    if touch.is_clicked && takes_click(node) && self.clicked(on, node) {
                        self.stage.opens_under(own_id, rect);
                    }
                }
            }
            Owner { id: own_id, is_hovered: touch.is_hovered }
        });
        let owner = owner.filter(|_| is_used);
        let is_surface = matches!(stands, Stands::Surface);
        let is_bare = matches!(stands, Stands::Bare) || is_surface;
        let (round, fill, edge) = usual(stands, is_selected);
        let of = owner.filter(|_| !is_bare).map(|owner| owner.id);
        // A node that says itself how it looks under the hand is left at that.
        let says = node.look.when.iter().any(|own| own.on.is_of_the_hand());
        // What is turned has the ring of the keyboard and no ground of its own.
        let forced = at.filter(|_| of.is_some() || turned(&node.look).is_some());
        let is_left = says || of.is_none();
        let Some(seen) = seen else {
            if is_surface {
                self.stage.paint(on, Paint::Card { rect });
            } else if of.is_some() || fill != Color::Clear || edge.is_some() {
                self.stage.paint(on, Paint::Plate { rect, round, fill, of, edge });
            }
            if let Some(at) = forced {
                self.show_forced(on, (node, at), rect, is_left);
            }
            return (owner, None);
        };
        let ground = Ground {
            fill: (fill != Color::Clear).then(|| self.stage.tint(fill)),
            edge: edge.map(|(width, own)| ([width; 4], self.stage.tint(own))),
            corners: [round.radius(); 4],
            shade: if is_surface { FLOATS } else { 0.0 },
        };
        let corners = seen.corners(ground.corners);
        let cuts = seen.cuts;
        let mut surface = seen.surface(rect, &ground);
        // What is cut to a form fills it up to its edge: the line goes over that.
        let line = surface.line.take_if(|_| cuts);
        self.stage.paint(on, Paint::Surface(&surface));
        let rim =
            line.map(|line| Surface { fills: Vec::new(), line: Some(line), shade: 0.0, ..surface });
        let is_felt = of.is_some() && !says;
        if let Some(id) = owner.filter(|_| !is_bare).map(|owner| owner.id) {
            self.stage.paint(on, Paint::Felt { rect, corners, of: id, is_felt });
        }
        if let Some(at) = forced {
            self.show_forced(on, (node, at), rect, is_left);
        }
        (owner, rim)
    }
}

/// How far a card over the app stands above what is under it ([`Surface::shade`]).
const FLOATS: f32 = 2.0;

/// What a node that is no control has under it by itself: its corners, its colour, and the line inside
/// its edge.
const fn usual(stands: Stands, is_selected: bool) -> (Round, Color, Option<(f32, Color)>) {
    let edge = if is_selected { (look::RING, Color::Inverse) } else { (1.0, Color::Line) };
    match stands {
        Stands::Card => (Round::Medium, Color::Panel, Some(edge)),
        Stands::Surface => (Round::Own([look::SURFACE_CORNER; 4]), Color::Panel, Some(edge)),
        Stands::Plate if is_selected => (Round::Control, Color::Raise, None),
        _ => (Round::Control, Color::Clear, None),
    }
}

/// Whether the app does what the hand does to it, and knows whether it has the keyboard.
fn is_answering(node: &Node) -> bool {
    matches!(nature(node).stands, Stands::Control | Stands::Line)
}

/// Whether a paint says anything about the surface under a node.
const fn has_look(seen: &Seen) -> bool {
    seen.has_surface() || seen.corners.is_some()
}
