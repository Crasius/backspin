//! Shapes of the add-on's own, which keep their proportions unless they are spread over their room.
//!
//! What only stands there is drawn as it is. A part that can do what a node can ([`Part`]) is found
//! where its outline is, looks as its states have it, and turns, grows and fades with all that is in
//! it.

use backspin_contract::drawing::{Drawing as Shapes, Part, Shape};
use backspin_contract::view::{Keys, Kind, Look, Node, State};

use super::{Here, Nature, Widget};
use crate::geometry::{Rect, Size};
use crate::hands::drops::Beside;
use crate::id::Id;
use crate::look::LEAST_WORDS;
use crate::paint::outline::{self, Traced};
use crate::paint::surface::{Along, Form, Frame, Group, Surface};
use crate::plain::Parts;
use crate::stage::{Arrows, Is, Paint, Reach, Role, Stage};
use crate::view::View;

pub(crate) struct Drawing<'a>(pub &'a Shapes);

impl Widget for Drawing<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature { is_block: self.0.is_spread, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        fitted(view, node, self.0.size, f32::INFINITY).x
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_WORDS)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        // One that is spread is as high as it says, whatever its width.
        let width = if self.0.is_spread { width.min(self.0.size[0]) } else { width };
        fitted(view, node, self.0.size, width).y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let hint = &here.node.look.hint;
        if !hint.is_empty() {
            view.stage.says(on, here.rect, Role::Picture, hint);
        }
        let Kind::Drawing(own) = &here.node.kind else { return };
        if let Some(frame) = Frame::of(own, here.rect) {
            shapes(view, on, &own.shapes, frame);
        }
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Drawing(self.0.clone()), Vec::new()))
    }
}

/// The size of something that is `size` large by itself and keeps its shape, in a room `width` wide.
pub(crate) fn fitted<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    node: &'d Node,
    [own, high]: [f32; 2],
    width: f32,
) -> Size {
    let own = if own > 0.0 { Size::new(own, high) } else { Size::square(1.0) };
    match view.sides(node) {
        [Some(width), None] => own.times(width / own.x),
        [None, Some(height)] => own.times(height / own.y.max(1.0)),
        _ if view.grows(node) > 0.0 && width.is_finite() => own.times(width / own.x),
        _ if own.x > width => own.times(width / own.x),
        _ => own,
    }
}

/// Whether a part stands among them, however deep.
fn has_part(shapes: &[Shape]) -> bool {
    shapes.iter().any(|own| match own {
        Shape::Part(_) => true,
        Shape::Cut { shapes, .. } => has_part(shapes),
        _ => false,
    })
}

/// Draws shapes in their order: those that only stand there in one go, each part by itself.
fn shapes<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    all: &'d [Shape],
    frame: Frame,
) {
    let is_by_itself = |own: &Shape| match own {
        Shape::Part(_) => true,
        Shape::Cut { shapes, .. } => has_part(shapes),
        _ => false,
    };
    let mut rest = all;
    while !rest.is_empty() {
        let still = rest.iter().position(is_by_itself).unwrap_or(rest.len());
        let (plain, own) = rest.split_at(still);
        if !plain.is_empty() {
            let ink = view.ink();
            view.stage.paint(on, Paint::Shapes { shapes: plain, frame, ink });
        }
        let Some((first, after)) = own.split_first() else { return };
        match first {
            Shape::Part(own) => part(view, on, own, frame),
            Shape::Cut { at, size, shapes: inside } => {
                let seen = frame.room(*at, *size);
                S::cut(view, on, seen, |view, on| shapes(view, on, inside, frame));
            }
            _ => {}
        }
        rest = after;
    }
}

fn part<'d, S: Stage<'d>>(view: &mut View<'d, S>, on: &mut S::Floor, part: &'d Part, frame: Frame) {
    let Some(at) = view.alive.find_part(part) else { return };
    let Some(id) = view.alive.entry(at).map(|own| own.id.with("surface")) else { return };
    let trace = |corners| part.outline.as_ref().map(|own| outline::trace(own, &frame, corners));
    let traced = trace([0.0; 4]);
    let around = traced.as_ref().map_or(frame.rect, |own| own.around);
    let found_in = traced.as_ref().map_or(frame.rect, Traced::found_in);
    let holds = |pos| traced.as_ref().is_some_and(|own| own.holds(pos));
    let found = view.reached(on, at, (found_in, Some(frame)), holds);
    let listed = view.list_part(on, (at, &part.key), found_in);
    view.feel(on, at, Some(id), found.is_over());
    let (seen, rests) = view.paint_of(at);
    let shows = !seen.is_hidden || view.is(at, State::FocusWithin);
    if shows {
        // Without a key it is only there to be seen.
        if !part.key.is_empty() {
            view.lies_on_top(at, &found);
        }
        if let Some(cursor) = seen.cursor.filter(|_| found.is_over()) {
            view.stage.cursor(on, cursor);
        }
    } else if !part.look.can_be_revealed() {
        return;
    }
    let center = part.around.map_or(around.center(), |own| frame.at(own));
    // It is moved in the units of the drawing, like all that is said in one.
    let group = |own: &crate::paint::Seen| {
        let shift = own.shift.map(|own| own * frame.scale);
        Group { around: center, shift, ..own.group(around) }
    };
    let opacity = if shows { seen.opacity } else { 0.0 };
    let now = Group { opacity, ..group(&seen) };
    let still = Group { opacity: 1.0, ..rests.as_ref().map_or(now, group) };
    let before = view.given;
    view.given.ink = seen.ink.or(view.given.ink);
    let traced = match seen.corners {
        Some(own) => trace(own.map(|own| own * frame.scale)),
        None => traced,
    };
    let draw = |view: &mut View<'d, S>, on: &mut S::Floor| {
        if let Some(traced) = traced {
            let line = line(view, at, part, (&seen, &traced), frame.scale);
            let shade = seen.shade.unwrap_or_default();
            let fills = seen.fills.unwrap_or_default();
            // A line without an inside has no ground.
            let has_ground = !matches!(traced.form, Form::Open);
            if (!fills.is_empty() && has_ground) || line.is_some() {
                let surface =
                    Surface { form: traced.form, around: traced.around, fills, line, shade };
                view.stage.paint(on, Paint::Surface(&surface));
            }
        }
        shapes(view, on, &part.shapes, frame);
    };
    if now.is_none() {
        draw(view, on);
    } else {
        view.groups.push(still);
        if shows {
            S::group(view, on, &now, draw);
        } else {
            view.unseen(|view| S::group(view, on, &now, draw));
        }
        view.groups.pop();
    }
    if part.outline.is_some() {
        touch(view, on, (at, id), part, (found_in, shows && found.is_over()));
    }
    view.list_part_as_drawn(listed, at);
    view.given = before;
    view.above(on, at, around);
}

/// The line along an outline as it is drawn now: how thick, which piece of it, and in dashes.
fn line<'d, S: Stage<'d>>(
    view: &View<'d, S>,
    at: usize,
    part: &Part,
    (seen, traced): (&crate::paint::Seen, &Traced),
    scale: f32,
) -> Option<Along> {
    let ([width, ..], color) =
        seen.edge.filter(|([width, ..], own)| *width > 0.0 && !own.is_clear())?;
    let trim = part.line.trim.as_ref().map_or([0.0, 1.0], |trim| {
        view.alive.ask(at, view.given.width, |eyes| trim.each_ref().map(|own| own.now(eyes)))
    });
    let dashes = part.line.dashes.map(|own| own.map(|own| own * scale));
    let lines = traced.lines.iter().flat_map(|own| outline::cut(own, trim, dashes)).collect();
    Some(Along::Lines { lines, width: width * scale, is_round: part.line.is_round, color })
}

/// Lets the keyboard, a tooltip and a screen reader find a part.
fn touch<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    (at, id): (usize, Id),
    part: &'d Part,
    (found_in, is_over): (Rect, bool),
) {
    let look = &part.look;
    let answers = !part.on.is_empty()
        || !look.hands.is_empty()
        || look.does.is_some()
        || !look.menu.is_empty()
        || look.drags.is_some()
        || look.takes.is_some()
        || !look.said().is_empty()
        || look.disabled_because.is_some();
    if !answers {
        return;
    }
    let reach = Reach {
        look,
        on: &part.on,
        hint: &look.hint,
        id,
        rect: view.seen_at(found_in),
        is_clickable: false,
        is_selected: look.is_selected,
        is_under: is_over,
        is_stop: false,
        takes_wheel: false,
        arrows: Arrows::default(),
        is: Is::Button,
        name: look.said().into(),
    };
    let reach = view.reach(on, at, reach);
    let touch = view.stage.touch(on, &reach);
    view.offer(on, (look, &part.on), id, (reach.rect, Beside::default()));
    view.told_of_drops(at, look, id);
    if touch.is_asked {
        view.click_on(on, at, Keys::default());
    }
}
