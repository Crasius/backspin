//! How much an add-on may show at once, so that no view stops the app or takes it down.
//!
//! What crosses the pipe is looked at once, when it comes ([`content`]): a view that is over a
//! limit, or whose numbers are none, is never laid out. In its place stands one plain line with the
//! add-on's name ([`refused`]). Views inside views are looked at where they meet, by the painter:
//! at most [`REGIONS`] in each other, none in itself, all of them together [`LEVELS`] deep.

use backspin_contract::drawing::{Drawing, Shape};
use backspin_contract::place::Content;
use backspin_contract::view::{Kind, MenuEntry, Node, TextStyle};
use bsp_i18n::t;

/// The most nodes of a view, with its menus' entries, its choices and the shapes it draws. A long
/// text counts as one for every [`WORDS`] bytes.
pub(crate) const NODES: usize = 10_000;
const WORDS: usize = 64;
/// What a player and a region count for beside themselves.
const PART: usize = 50;
/// How deep nodes may lie in each other.
pub(crate) const LEVELS: usize = 64;
/// How many regions may lie in each other.
pub(crate) const REGIONS: usize = 4;
/// The nodes of all views in regions of one page, in one pass over it.
pub(crate) const NESTED: usize = 5 * NODES;
/// The most points of a filled outline. Cutting one into triangles takes the square of its points,
/// so all outlines of a drawing together may take as much as [`OUTLINES`] of the largest.
pub(crate) const OUTLINE: usize = 512;
const OUTLINES: usize = 4;
/// No side, gap or number of a view is larger, in points.
const FAR: f32 = 1e6;

/// Why something is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    Large,
    /// A number that is none, or a range whose end stands before its start.
    Broken,
}

/// What a tree takes: its nodes and how deep it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub nodes: usize,
    pub levels: usize,
}

/// Whether everything in `content` can be drawn. Each view and each drawing of it has the limits for
/// itself.
pub(crate) fn content(content: &Content) -> Result<(), Refused> {
    match content {
        Content::View(node) => view(node),
        Content::Groups(groups) => groups.iter().try_for_each(|group| {
            let heading = &group.heading;
            heading.single_game_view.as_deref().map_or(Ok(()), view)?;
            heading.drawing.as_ref().map_or(Ok(()), alone)?;
            menu(&group.menu)
        }),
        Content::Marks(marks) => {
            marks.iter().filter_map(|mark| mark.detail.as_ref()).try_for_each(view)
        }
        Content::Frames(drawings) => drawings.iter().try_for_each(alone),
        Content::Menu(all) => menu(all),
        Content::Nothing | Content::Cards(_) | Content::Storage(_) => Ok(()),
    }
}

/// A drawing that stands for itself.
fn alone(own: &Drawing) -> Result<(), Refused> {
    let mut size = Size::default();
    drawing(own, 1, &mut size)?;
    fits(size)
}

fn menu(all: &[MenuEntry]) -> Result<(), Refused> {
    let mut size = Size::default();
    entries(all, 1, &mut size);
    fits(size)
}

fn view(own: &Node) -> Result<(), Refused> {
    let mut size = Size::default();
    node(own, 1, &mut size)?;
    fits(size)
}

/// The size of a tree that [`content`] let through.
pub(crate) fn size(own: &Node) -> Size {
    let mut size = Size::default();
    // What is broken was refused before it could be measured here.
    let _measured = node(own, 1, &mut size);
    size
}

const fn fits(size: Size) -> Result<(), Refused> {
    if size.nodes > NODES || size.levels > LEVELS { Err(Refused::Large) } else { Ok(()) }
}

fn node(own: &Node, level: usize, size: &mut Size) -> Result<(), Refused> {
    size.nodes += 1;
    size.levels = size.levels.max(level);
    // One that is too deep is not followed to its end.
    fits(*size)?;
    let look = &own.look;
    let sides = [look.width, look.height, look.max_width, Some(look.grow)];
    if !sides.into_iter().flatten().all(is_side) {
        return Err(Refused::Broken);
    }
    entries(&look.menu, level, size);
    kind(&own.kind, level, size)?;
    own.children.iter().chain(&own.tools).try_for_each(|child| node(child, level + 1, size))
}

const fn is_side(side: f32) -> bool {
    side >= 0.0 && side <= FAR
}

const fn is_range((value, min, max, step): (f64, f64, f64, f64)) -> bool {
    value.is_finite() && min.is_finite() && max.is_finite() && step.is_finite() && min <= max
}

fn kind(own: &Kind, level: usize, size: &mut Size) -> Result<(), Refused> {
    let is_sound = match own {
        Kind::Text { text, .. } | Kind::Qr(text) | Kind::Field { text, .. } => {
            size.nodes += text.len() / WORDS;
            true
        }
        Kind::Split { share } => is_side(*share),
        Kind::List { row_height, .. } => is_side(*row_height),
        Kind::Progress(part) => part.is_none_or(f32::is_finite),
        Kind::Number { value, min, max, step, .. } | Kind::Slider { value, min, max, step, .. } => {
            is_range((*value, *min, *max, *step))
        }
        Kind::Select { choices, .. }
        | Kind::Segments { choices, .. }
        | Kind::Tabs { choices, .. } => {
            size.nodes += choices.len();
            true
        }
        Kind::Picker { rows, .. } => {
            size.nodes += rows.len();
            true
        }
        Kind::Menu { entries: all, .. } => {
            entries(all, level, size);
            true
        }
        Kind::Clips { clips, .. } => {
            size.nodes += clips.len();
            true
        }
        Kind::Player(_) | Kind::Region { .. } => {
            size.nodes += PART;
            true
        }
        Kind::Drawing(own) => return drawing(own, level, size),
        _ => true,
    };
    if is_sound { Ok(()) } else { Err(Refused::Broken) }
}

fn entries(all: &[MenuEntry], level: usize, size: &mut Size) {
    size.nodes += all.len();
    size.levels = size.levels.max(level);
    for entry in all {
        entries(&entry.entries, level + 1, size);
    }
}

fn drawing(own: &Drawing, level: usize, size: &mut Size) -> Result<(), Refused> {
    let mut work = 0;
    shapes(&own.shapes, level, (size, &mut work))?;
    if work > OUTLINES * OUTLINE * OUTLINE { Err(Refused::Large) } else { fits(*size) }
}

/// Counts shapes into the size of the tree they stand in, and what their outlines take.
fn shapes(
    all: &[Shape],
    level: usize,
    (size, work): (&mut Size, &mut usize),
) -> Result<(), Refused> {
    size.levels = size.levels.max(level);
    fits(*size)?;
    for shape in all {
        size.nodes += 1;
        match shape {
            Shape::Polygon { points, .. } => {
                if points.len() > OUTLINE {
                    return Err(Refused::Large);
                }
                *work += points.len() * points.len();
            }
            Shape::Cut { shapes: inside, .. } => {
                shapes(inside, level + 1, (&mut *size, &mut *work))?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// What stands in the place of a view that is not shown.
pub(crate) fn refused(why: Refused, addon_name: &str) -> Content {
    let text = words(why, addon_name);
    Content::View(Kind::Text { text, style: TextStyle::Small }.into())
}

pub(crate) fn words(why: Refused, addon_name: &str) -> String {
    match why {
        Refused::Large => t!("refused.large", name = addon_name),
        Refused::Broken => t!("refused.broken", name = addon_name),
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::Tone;

    use super::*;

    fn deep(levels: usize) -> Node {
        let mut own = Node::from(Kind::Column);
        for _ in 1..levels {
            own = Node { kind: Kind::Column, children: vec![own], ..Node::default() };
        }
        own
    }

    fn slider(min: f64, max: f64) -> Kind {
        Kind::Slider { value: 1.0, min, max, step: 1.0, unit: String::new() }
    }

    fn outlines(count: usize, points: usize) -> Kind {
        let one = Shape::Polygon { points: vec![[0.0, 0.0]; points], fill: Tone::Good.into() };
        Kind::Drawing(Drawing { size: [10.0, 10.0], shapes: vec![one; count] })
    }

    fn cut(times: usize) -> Kind {
        let mut own = Shape::Cut { at: [0.0; 2], size: [9.0; 2], shapes: Vec::new() };
        for _ in 1..times {
            own = Shape::Cut { at: [0.0; 2], size: [9.0; 2], shapes: vec![own] };
        }
        Kind::Drawing(Drawing { size: [10.0, 10.0], shapes: vec![own] })
    }

    #[test]
    fn a_view_is_refused_just_above_each_limit() {
        let wide = |count| Node {
            kind: Kind::Column,
            children: vec![Node::default(); count - 1],
            ..Node::default()
        };
        let side = |width| {
            let mut own = Node::default();
            own.look.width = Some(width);
            own
        };
        let words = |bytes| Kind::Text { text: "a".repeat(bytes), style: TextStyle::Body };
        let (large, broken) = (Err(Refused::Large), Err(Refused::Broken));
        let cases = [
            ("as many nodes as may be", wide(NODES), Ok(())),
            ("one more", wide(NODES + 1), large),
            ("as deep as may be", deep(LEVELS), Ok(())),
            ("one deeper", deep(LEVELS + 1), large),
            ("a long text", words(500_000).into(), Ok(())),
            ("a text without end", words(5_000_000).into(), large),
            ("a map of many small outlines", outlines(300, 40).into(), Ok(())),
            ("large outlines", outlines(4, OUTLINE).into(), Ok(())),
            ("too many of them", outlines(5, OUTLINE).into(), large),
            ("one too large", outlines(1, OUTLINE + 1).into(), large),
            ("cuts in each other", cut(LEVELS - 1).into(), Ok(())),
            ("too many of them", cut(LEVELS + 1).into(), large),
            ("a slider", slider(0.0, 2.0).into(), Ok(())),
            ("one that ends before it starts", slider(2.0, 0.0).into(), broken),
            ("one to nowhere", slider(0.0, f64::NAN).into(), broken),
            ("a width that is none", side(f32::NAN), broken),
            ("a negative one", side(-1.0), broken),
        ];
        for (name, own, expected) in cases {
            assert_eq!(content(&Content::View(own)), expected, "{name}");
        }
    }
}
