//! How much an add-on may show at once, so that no view stops whoever draws it: the app, and the
//! host, which draws pictures.
//!
//! Each looks once at what comes ([`content`], [`view`]): what is over a limit, or has a number that
//! is none, is not laid out.

use crate::drawing::{Drawing, Shape};
use crate::place::Content;
use crate::view::{Kind, MenuEntry, Node};

/// The most nodes of a view, with its menus' entries, its choices and the shapes it draws. A long
/// text counts as one for every 64 bytes.
pub const NODES: usize = 10_000;
const WORDS: usize = 64;
/// What a player and a region count for beside themselves.
const PART: usize = 50;
/// How deep nodes may lie in each other.
pub const LEVELS: usize = 64;
/// The most points of a filled outline. Cutting one into triangles takes the square of its points,
/// so all outlines of a drawing together may take as much as four of the largest.
pub const OUTLINE: usize = 512;
const OUTLINES: usize = 4;
/// The most points of all lines and outlines of a view together. The longest trail the mouse
/// overlay can be set to has 5,600, one with a setting that makes no sense 10,000 (our own bound).
pub const POINTS: usize = 50_000;
/// No side, gap or number of a view is larger, in points.
const FAR: f32 = 1e6;

/// Why something is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Large,
    /// A number that is none, or a range whose end stands before its start.
    Broken,
}

/// What a tree takes: its nodes, how deep it is, and what its drawings have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub nodes: usize,
    pub levels: usize,
    /// The points of its lines and outlines.
    pub points: usize,
}

/// Whether everything in `content` can be drawn. Each view and each drawing of it has the limits for
/// itself.
pub fn content(content: &Content) -> Result<(), Refused> {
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

/// Whether a view can be drawn.
pub fn view(own: &Node) -> Result<(), Refused> {
    let mut size = Size::default();
    node(own, 1, &mut size)?;
    fits(size)
}

/// The size of a tree that [`content`] let through.
pub fn size(own: &Node) -> Size {
    let mut size = Size::default();
    // What is broken was refused before it could be measured here.
    let _measured = node(own, 1, &mut size);
    size
}

const fn fits(size: Size) -> Result<(), Refused> {
    let is_large = size.nodes > NODES || size.levels > LEVELS || size.points > POINTS;
    if is_large { Err(Refused::Large) } else { Ok(()) }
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
        Kind::Tokens { tokens, .. } => {
            size.nodes += tokens.len();
            true
        }
        Kind::Sentence { phrases, .. } => {
            size.nodes += phrases.len();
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
        Kind::Nothing
        | Kind::Row
        | Kind::Column
        | Kind::Wrap
        | Kind::Grid { .. }
        | Kind::Table
        | Kind::Stack
        | Kind::Scroll
        | Kind::Card
        | Kind::Section { .. }
        | Kind::Setting { .. }
        | Kind::Spacer
        | Kind::Divider
        | Kind::ShownCount
        | Kind::Icon(_)
        | Kind::Picture(_)
        | Kind::Chip { .. }
        | Kind::Stat { .. }
        | Kind::Skeleton
        | Kind::Empty { .. }
        | Kind::Button { .. }
        | Kind::Link { .. }
        | Kind::Toggle { .. }
        | Kind::Check { .. }
        | Kind::Opener { .. }
        | Kind::Finder { .. }
        | Kind::Item { .. }
        | Kind::Shelf { .. }
        | Kind::Tick { .. }
        | Kind::Board { .. } => true,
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
                size.points += points.len();
            }
            Shape::Line { points, .. } | Shape::Trail { points, .. } => {
                size.points += points.len();
            }
            Shape::Ink { points } => size.points += points.len(),
            Shape::Text { text, .. } | Shape::Word { text, .. } => {
                size.nodes += text.len() / WORDS;
            }
            Shape::Cut { shapes: inside, .. } => {
                shapes(inside, level + 1, (&mut *size, &mut *work))?;
            }
            Shape::Rect { .. }
            | Shape::Circle { .. }
            | Shape::Glow { .. }
            | Shape::Blur { .. }
            | Shape::Icon { .. }
            | Shape::Picture { .. } => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Anchor, Color, Dot, Face};
    use crate::view::{TextStyle, Tone};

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

    /// Each shape that is as large as what an add-on puts into it, with `count` points or bytes.
    fn long(count: usize) -> [(&'static str, Shape); 5] {
        let (points, color, width) = (vec![[0.0; 2]; count], Color::Text, 1.0);
        let text = "a".repeat(count);
        let ink = vec![Dot::default(); count].into();
        [
            ("a line", Shape::Line { points: points.clone(), width, color }),
            ("a trail", Shape::Trail { points, width, color, from: 0.0, to: 1.0 }),
            ("ink", Shape::Ink { points: ink }),
            (
                "a text",
                Shape::Text {
                    at: [0.0; 2],
                    text: text.clone(),
                    size: 9.0,
                    color,
                    align: Anchor::Center,
                },
            ),
            (
                "a word",
                Shape::Word {
                    center: [0.0; 2],
                    text,
                    size: 9.0,
                    most: 9.0,
                    color,
                    face: Face::App,
                    is_bold: false,
                    is_number: false,
                },
            ),
        ]
    }

    #[test]
    fn what_one_shape_holds_counts_wherever_a_drawing_stands() {
        let drawn = |shapes: Vec<Shape>| Drawing { size: [9.0; 2], shapes };
        for ((name, small), (_, large)) in long(POINTS / 2).into_iter().zip(long(NODES * WORDS)) {
            let two = drawn(vec![small.clone(), small.clone()]);
            assert_eq!(content(&Content::Frames(vec![two.clone(), two])), Ok(()), "{name}");
            let inside = Shape::Cut { at: [0.0; 2], size: [9.0; 2], shapes: vec![large] };
            let layer = Content::Frames(vec![drawn(vec![inside.clone()])]);
            assert_eq!(content(&layer), Err(Refused::Large), "{name}");
            let own = Node::from(Kind::Drawing(drawn(vec![inside])));
            assert_eq!(content(&Content::View(own)), Err(Refused::Large), "{name}");
        }
        let [(_, line), ..] = long(POINTS / 2);
        let three = Content::Frames(vec![drawn(vec![line.clone(), line.clone(), line])]);
        assert_eq!(content(&three), Err(Refused::Large), "many that are not long");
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
