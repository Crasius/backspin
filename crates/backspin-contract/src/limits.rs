//! How much an add-on may show at once, so that no view stops whoever draws it: the app, and the
//! host, which draws pictures.
//!
//! Each looks once at what comes ([`content`], [`view`]): what is over a limit, or has a number that
//! is none, is not laid out.

pub mod budget;

use crate::clip::Span;
use crate::drawing::{Drawing, Outline, Part, Shape, Step};
use crate::place::Content;
use crate::view::{
    Amount, Behaviour, BoardPart, Column, Cond, Dist, Fill, Follows, Gesture, Hand, Kind, Length,
    Live, LiveValue, Look, MenuEntry, Node, Paint, Played, Room, Run, When,
};

/// The most nodes of a view, with its menus' entries, its choices and the shapes it draws. A long
/// text counts as one for every 64 bytes.
pub const NODES: usize = 10_000;
const WORDS: usize = 64;
/// What a player, a region and an original count for beside themselves.
const PART: usize = 50;
/// The answers of a view in which what the user does still finds what it meant (our own number). A
/// view that reads its storage or a state is drawn several times in a row when a clip is through,
/// before the app has shown one of them.
pub const ANSWERS: usize = 8;
/// How deep nodes may lie in each other.
pub const LEVELS: usize = 64;
/// The most points of a filled outline. Cutting one into triangles takes the square of its points,
/// so all outlines of a drawing together may take as much as four of the largest.
pub const OUTLINE: usize = 512;
const OUTLINES: usize = 4;
/// The most points of all lines and outlines of a view together. The longest trail the mouse
/// overlay can be set to has 5,600, one with a setting that makes no sense 10,000 (our own bound).
pub const POINTS: usize = 50_000;
/// How many points a curve of a path may be made of.
const CURVE: usize = 16;
/// No side, gap or number of a view is larger, in points.
const FAR: f32 = 1e6;

/// Why something is not shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Large,
    /// A number that is none, a range whose end stands before its start, a key or a condition there
    /// cannot be: in what, by its kind and its words, `Card "Ahri"`. Empty for a drawing that stands
    /// for itself.
    Broken(String),
}

impl Refused {
    const BROKEN: Self = Self::Broken(String::new());

    /// The innermost node that is broken is the one to name.
    fn within(self, own: &Node) -> Self {
        match self {
            Self::Broken(name) if name.is_empty() => Self::Broken(called(own)),
            own => own,
        }
    }
}

/// What a node is, and the first words in it.
fn called(own: &Node) -> String {
    let kind = format!("{:?}", own.kind);
    let kind = kind.split(|own: char| !own.is_alphanumeric()).next().unwrap_or_default();
    let words = own.words().into_iter().chain([own.look.said()]).find(|own| !own.is_empty());
    words.map_or_else(|| kind.to_owned(), |words| format!("{kind} \"{words}\""))
}

impl std::fmt::Display for Refused {
    /// For the author of the view; a user reads the app's own words.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Large => write!(
                f,
                "it is too large. A view has at most {NODES} nodes, {LEVELS} levels and {POINTS} \
                 points in its lines, an area at most {OUTLINE} points"
            ),
            Self::Broken(name) => {
                let name = if name.is_empty() { "it" } else { name };
                write!(
                    f,
                    "in {name}, a number is none (0.0 / 0.0), a size is negative, a range ends \
                     before it starts, a key has no such name, conditions lie more than {} in \
                     each other, there are more than {} players, one tells of more than {} times, or \
                     a part of one shows another clip",
                    Cond::DEEPEST,
                    Played::PLAYERS,
                    Played::REACHES
                )
            }
        }
    }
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
        // What a point takes has bounds of its own (`crate::point`), and nobody lays it out.
        Content::Nothing
        | Content::Cards(_)
        | Content::Storage(_)
        | Content::Value(_)
        | Content::Clips { .. } => Ok(()),
    }
}

/// A drawing that stands for itself.
fn alone(own: &Drawing) -> Result<(), Refused> {
    let mut size = Size::default();
    drawing(own, 1, &mut size)?;
    fits(size)
}

fn menu(all: &[MenuEntry]) -> Result<(), Refused> {
    entries(all, 1, &mut Size::default())
}

/// Whether a view can be drawn.
pub fn view(own: &Node) -> Result<(), Refused> {
    let mut size = Size::default();
    node(own, 1, &mut size)?;
    fits(size)?;
    shows_what_it_steers(own)
}

/// Whether each part of a player shows the clip that the view says its player has: the user steers what
/// they see.
fn shows_what_it_steers(root: &Node) -> Result<(), Refused> {
    let mut other = None;
    root.each(&mut |node| {
        let Kind::Player { clip, key, .. } = &node.kind else { return };
        let own = root.look.lives.iter().find(|own| own.key == *key).map(|own| &own.value);
        if matches!(own, Some(LiveValue::Player(own)) if own.clip != *clip) {
            other.get_or_insert(node);
        }
    });
    other.map_or(Ok(()), |node| Err(Refused::BROKEN.within(node)))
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
    let itself = look(&own.look, level, size).and_then(|()| kind(&own.kind, level, size));
    itself.map_err(|why| why.within(own))?;
    own.children.iter().chain(&own.tools).try_for_each(|child| node(child, level + 1, size))
}

/// What hangs on a node or on a part of a drawing.
fn look(own: &Look, level: usize, size: &mut Size) -> Result<(), Refused> {
    let sides = [own.width, own.height, own.max_width, Some(own.grow)];
    let is_sound = sides.into_iter().flatten().all(is_side)
        && own.paint.as_deref().is_none_or(|own| paint(own, size))
        && own.room.as_deref().is_none_or(|own| room(own, size))
        && own.when.iter().all(|own| when(own, size))
        && own.appears.as_deref().is_none_or(|own| paint(&own.from, size))
        && own.hands.iter().all(|own| hand(own, size))
        && own.lives.iter().all(|own| live(own, size))
        && own.lives.iter().filter(|own| is_player(own)).count() <= Played::PLAYERS
        && own.does.as_deref().is_none_or(is_behaviour);
    if !is_sound {
        return Err(Refused::BROKEN);
    }
    entries(&own.menu, level, size)?;
    let above = own.above.as_deref().map(|own| &own.node);
    above.into_iter().chain(own.drags_as.as_deref()).try_for_each(|own| node(own, level + 1, size))
}

fn paint(own: &Paint, size: &mut Size) -> bool {
    let fills = own.fill.iter().flatten();
    let is_filled = fills.into_iter().all(|fill| {
        size.nodes += 1;
        match fill {
            Fill::Color(_) | Fill::Picture { .. } => true,
            Fill::Follows { at, stops } => {
                size.points += stops.len();
                amount(at, size) && stops.iter().all(|own| own.at.is_finite())
            }
            Fill::Along { stops, .. }
            | Fill::Around { stops, .. }
            | Fill::Turning { stops, .. } => {
                size.points += stops.len();
                stops.iter().all(|own| own.at.is_finite())
            }
        }
    });
    let pairs = [&own.shift, &own.at].into_iter().flatten().flatten();
    let pairs = pairs.chain(own.part.iter().flatten());
    let amounts = [&own.opacity, &own.turn, &own.scale].into_iter().flatten().chain(pairs);
    let is_placed = own.by.iter().flatten().all(|own| is_near(*own));
    is_filled && is_placed && amounts.into_iter().all(|own| amount(own, size))
}

fn room(own: &Room, size: &mut Size) -> bool {
    let pads = own.pad.into_iter().flat_map(|own| [own.top, own.right, own.bottom, own.left]);
    let spaces = own.gap.into_iter().flatten().chain(pads).filter_map(|own| match own {
        Dist::Points(own) => Some(own),
        Dist::Named(_) => None,
    });
    let bounds = [own.least_width, own.least_height, own.most_width, own.most_height];
    let others = [own.ratio, own.grow, own.least_cell];
    let sides = bounds.into_iter().chain(others).flatten().chain(spaces);
    let are_columns = own.columns.iter().flatten().all(|own| match *own {
        Column::Points(own) | Column::Share(own) => is_side(own),
        Column::Between(least, most) => is_side(least) && is_side(most),
        Column::Fit => true,
    });
    size.nodes += own.columns.as_ref().map_or(0, Vec::len);
    let lengths = [&own.width, &own.height].into_iter().flatten();
    are_columns
        && sides.into_iter().all(is_side)
        && lengths.into_iter().all(|Length { to, .. }| to.at >= 0.0 && amount(to, size))
}

fn amount(own: &Amount, size: &mut Size) -> bool {
    is_near(own.at) && own.follows.as_deref().is_none_or(|own| follows(own, size))
}

fn follows(own: &Follows, size: &mut Size) -> bool {
    size.points += own.along.len();
    let is_rising = own.along.is_sorted_by(|[before, _], [next, _]| before <= next);
    is_rising && own.along.iter().flatten().all(|own| own.is_finite())
}

fn when(own: &When, size: &mut Size) -> bool {
    own.on.depth() <= Cond::DEEPEST
        && cond(&own.on, size)
        && paint(&own.paint, size)
        && room(&own.room, size)
}

fn cond(own: &Cond, size: &mut Size) -> bool {
    size.nodes += 1;
    match own {
        Cond::Is(_) | Cond::Plays(_) => true,
        Cond::Live { from, to, .. } => !from.is_nan() && !to.is_nan(),
        Cond::Wide { from, below } | Cond::High { from, below } => {
            !from.is_nan() && !below.is_nan()
        }
        Cond::Within(_, own) | Cond::Anywhere(_, own) | Cond::Not(own) => cond(own, size),
        Cond::All(all) | Cond::Any(all) => all.iter().all(|own| cond(own, size)),
    }
}

fn hand(own: &Hand, size: &mut Size) -> bool {
    size.nodes += 1 + own.does.len();
    let Gesture::Key(key) = &own.what else { return true };
    crate::keys::normal(key).is_some()
}

fn live(own: &Live, size: &mut Size) -> bool {
    size.nodes += 1;
    match &own.value {
        LiveValue::Flag(_) => true,
        LiveValue::Number(own) => own.is_finite(),
        LiveValue::Place(own) => own.iter().all(|own| own.is_finite()),
        LiveValue::Clock { ms, at, .. } => *ms > 0 && at.is_finite(),
        LiveValue::Pointer { stops, .. } => {
            size.points += stops.len();
            stops.iter().all(|own| own.is_finite()) && stops.is_sorted()
        }
        LiveValue::Player(own) => {
            size.points += own.reaches.len();
            let is_part = own.repeats.is_none_or(|[from, to]| Span(0) <= from && from < to);
            is_part && own.at >= Span(0) && own.reaches.len() <= Played::REACHES
        }
    }
}

const fn is_player(own: &Live) -> bool {
    matches!(own.value, LiveValue::Player(_))
}

fn is_behaviour(own: &Behaviour) -> bool {
    match own {
        Behaviour::Press
        | Behaviour::Toggle { .. }
        | Behaviour::Pick { .. }
        | Behaviour::Walk { .. } => true,
        Behaviour::Range(own) => is_range((own.at, own.least, own.most, own.step)),
        Behaviour::Point(own) => (0..2)
            .all(|axis| is_range((own.at[axis], own.least[axis], own.most[axis], own.step[axis]))),
    }
}

const fn is_near(own: f32) -> bool {
    own >= -FAR && own <= FAR
}

const fn is_side(side: f32) -> bool {
    side >= 0.0 && side <= FAR
}

const fn is_range((value, min, max, step): (f64, f64, f64, f64)) -> bool {
    value.is_finite() && min.is_finite() && max.is_finite() && step.is_finite() && min <= max
}

#[expect(clippy::too_many_lines, reason = "one arm per kind")]
fn kind(own: &Kind, level: usize, size: &mut Size) -> Result<(), Refused> {
    let is_sound = match own {
        Kind::Text { text, runs, .. } => {
            size.nodes += text.len() / WORDS;
            runs.iter().all(|own| run(own, size))
        }
        Kind::Qr(text) | Kind::Message { text } => {
            size.nodes += text.len() / WORDS;
            true
        }
        Kind::Field { text, suggestions, .. } => {
            size.nodes += text.len() / WORDS + suggestions.len();
            true
        }
        Kind::Figures(own) => {
            size.nodes += own.len();
            true
        }
        Kind::Columns { least } => is_side(*least),
        Kind::Meter { part, .. } | Kind::Level(part) => part.is_finite(),
        Kind::Rate { value, min, max } => is_range((*value, *min, *max, 0.0)),
        Kind::Split { share, least, .. } => is_side(*share) && least.iter().copied().all(is_side),
        Kind::List { row_height, heights, heads, .. } => {
            size.nodes += heights.len() + heads.len();
            is_side(*row_height) && heights.iter().all(|(_, own)| is_side(*own))
        }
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
        Kind::Menu { entries: all, .. } => return entries(all, level, size),
        Kind::Sheet(own) => {
            size.nodes += own.unsaved.len() / WORDS;
            return entries(&own.keys, level, size);
        }
        Kind::Arranged(own) => {
            size.nodes += own.known.iter().map(|own| 1 + own.len() / WORDS).sum::<usize>();
            true
        }
        Kind::Clips { clips, .. } => {
            size.nodes += clips.len();
            true
        }
        Kind::Player { .. }
        | Kind::Region { .. }
        | Kind::Original
        | Kind::Added
        | Kind::Guest(_) => {
            size.nodes += PART;
            true
        }
        Kind::Drawing(own) => return drawing(own, level, size),
        Kind::Board { size: [width, height], step, parts, .. } => {
            for own in parts {
                size.nodes += 1;
                drawing(&own.drawing, level + 1, size)?;
            }
            let numbers = |own: &BoardPart| [own.at, own.size, own.least].into_iter().flatten();
            [*width, *height, *step].into_iter().all(is_side)
                && parts.iter().flat_map(numbers).all(is_near)
        }
        Kind::Nothing
        | Kind::Newer
        | Kind::Row
        | Kind::Column
        | Kind::Wrap
        | Kind::Grid { .. }
        | Kind::Table
        | Kind::Stack
        | Kind::Scroll
        | Kind::Card
        | Kind::Surface
        | Kind::Section { .. }
        | Kind::Titled { .. }
        | Kind::Setting { .. }
        | Kind::Spacer
        | Kind::Divider
        | Kind::ShownCount
        | Kind::Icon(_)
        | Kind::Picture(_)
        | Kind::Chip { .. }
        | Kind::Stat { .. }
        | Kind::Flash { .. }
        | Kind::Skeleton
        | Kind::Empty { .. }
        | Kind::Button { .. }
        | Kind::Link { .. }
        | Kind::Toggle { .. }
        | Kind::Check { .. }
        | Kind::Secret { .. }
        | Kind::Opener { .. }
        | Kind::Finder { .. }
        | Kind::Hour(_)
        | Kind::Item { .. }
        | Kind::Shelf { .. }
        | Kind::Tick { .. } => true,
    };
    if is_sound { Ok(()) } else { Err(Refused::BROKEN) }
}

fn run(own: &Run, size: &mut Size) -> bool {
    size.nodes += 1 + own.text.len() / WORDS + own.does.len();
    own.says.as_ref().is_none_or(|own| amount(&own.number, size))
}

fn entries(all: &[MenuEntry], level: usize, size: &mut Size) -> Result<(), Refused> {
    size.levels = size.levels.max(level);
    all.iter().try_for_each(|entry| {
        let steps = entry.group.iter().flat_map(|group| &group.0);
        let steps = steps.map(|step| 1 + (step.key.len() + step.word.len()) / WORDS);
        size.nodes += 1 + words(entry) / WORDS + steps.sum::<usize>();
        // One that is too deep, or behind too many, is not followed to its end.
        fits(*size)?;
        entries(&entry.entries, level + 1, size)
    })
}

/// How long the words of an entry are, without those of its group and those below it.
pub fn words(own: &MenuEntry) -> usize {
    let because = own.disabled_because.as_deref().unwrap_or_default();
    [&own.label, &own.alone, &own.detail, &own.key, &own.note, because].map(str::len).iter().sum()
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
            Shape::Part(own) => {
                part(own, level, (&mut *size, &mut *work))?;
                shapes(&own.shapes, level + 1, (&mut *size, &mut *work))?;
            }
            Shape::Rect { .. }
            | Shape::Circle { .. }
            | Shape::Glow { .. }
            | Shape::Shade { .. }
            | Shape::Blur { .. }
            | Shape::Icon { .. }
            | Shape::Picture { .. } => {}
        }
    }
    Ok(())
}

fn part(own: &Part, level: usize, (size, work): (&mut Size, &mut usize)) -> Result<(), Refused> {
    look(&own.look, level, size)?;
    let trims = own.line.trim.iter().flatten();
    let is_line = trims.into_iter().all(|own| amount(own, size))
        && own.line.dashes.is_none_or(|own| own.iter().all(|own| *own > 0.0));
    let (points, is_sound) = match &own.outline {
        None | Some(Outline::Rect { .. } | Outline::Circle { .. }) => (0, true),
        Some(Outline::Ring { inner, outer, from, to, .. }) => {
            (0, is_side(*inner) && inner <= outer && from.is_finite() && to.is_finite())
        }
        Some(Outline::Polygon(all)) => (all.len(), true),
        Some(Outline::Path { steps, reach }) => {
            let points = steps.iter().map(|own| match own {
                Step::Start(_) | Step::Line(_) | Step::Close => 1,
                Step::Bend(..) | Step::Curve(..) => CURVE,
            });
            (points.sum(), is_side(*reach))
        }
    };
    if !is_line || !is_sound {
        return Err(Refused::BROKEN);
    }
    let is_area = match &own.outline {
        Some(Outline::Path { steps, .. }) => steps.last() == Some(&Step::Close),
        _ => true,
    };
    if is_area {
        if points > OUTLINE {
            return Err(Refused::Large);
        }
        *work += points * points;
    }
    size.points += points;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::ClipId;
    use crate::drawing::{Anchor, Color, Dot, Face};
    use crate::view::{PlayerPart, TextStyle, Tone};

    /// Which of them it was.
    fn why(own: Result<(), Refused>) -> Result<(), &'static str> {
        own.map_err(|own| if own == Refused::Large { "large" } else { "broken" })
    }

    #[test]
    fn what_is_broken_is_named() {
        let card = |inside: Node| Node { children: vec![inside], ..Node::from(Kind::Card) };
        let mut ahri = card(Kind::text("Ahri", TextStyle::Body).into());
        ahri.look.width = Some(-1.0);
        let own = Err(Refused::Broken("Card \"Ahri\"".to_owned()));
        assert_eq!(view(&card(ahri)), own);
        assert_eq!(view(&card(slider(2.0, 0.0).into())), Err(Refused::Broken("Slider".into())));
    }

    /// Regression: a view showed one clip and its controls played another.
    #[test]
    fn a_player_shows_the_clip_it_plays() {
        let clip = ClipId(7);
        let part = |clip, key: &str| {
            Node::from(Kind::Player { clip, key: key.into(), part: PlayerPart::Whole })
        };
        let page = |inside: Node| {
            let value = LiveValue::Player(Box::new(Played { clip, ..Played::default() }));
            let lives = vec![Live { key: "clip".into(), value, ..Live::default() }];
            let look = Box::new(Look { lives, ..Look::default() });
            view(&Node { children: vec![inside], look, ..Node::from(Kind::Column) })
        };
        assert_eq!(page(part(clip, "clip")), Ok(()));
        assert_eq!(page(part(ClipId(8), "")), Ok(()), "a picture that nobody steers");
        assert_eq!(page(part(ClipId(8), "clip")), Err(Refused::Broken("Player".into())));
    }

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

    fn drawn(count: usize, points: usize) -> Drawing {
        let one = Shape::Polygon { points: vec![[0.0, 0.0]; points], fill: Tone::Good.into() };
        Drawing { shapes: vec![one; count], ..Drawing::new(10.0, 10.0) }
    }

    fn outlines(count: usize, points: usize) -> Kind {
        Kind::Drawing(drawn(count, points))
    }

    /// A board of 9 by 9 with one part.
    fn board(own: BoardPart) -> Kind {
        let (picked, may_overlap) = (String::new(), false);
        Kind::Board { size: [9.0; 2], step: 0.0, parts: vec![own], picked, may_overlap }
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
        let drawn = |shapes: Vec<Shape>| Drawing { shapes, ..Drawing::new(9.0, 9.0) };
        for ((name, small), (_, large)) in long(POINTS / 2).into_iter().zip(long(NODES * WORDS)) {
            let two = drawn(vec![small.clone(), small]);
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
        Kind::Drawing(Drawing { shapes: vec![own], ..Drawing::new(10.0, 10.0) })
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
        let words = |bytes| Kind::text("a".repeat(bytes), TextStyle::Body);
        let rate = |max| Kind::Rate { value: 1.0, min: 0.0, max };
        let part = |points| BoardPart { drawing: drawn(1, points), ..BoardPart::default() };
        let nowhere = BoardPart { at: [f32::NAN, 0.0], ..part(4) };
        let (large, broken) = (Err("large"), Err("broken"));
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
            ("a rate to nowhere", rate(f64::NAN).into(), broken),
            ("a share that is none", Kind::Level(f32::NAN).into(), broken),
            ("a board", board(part(OUTLINE)).into(), Ok(())),
            ("one with a part that is too large", board(part(OUTLINE + 1)).into(), large),
            ("one with a part that is nowhere", board(nowhere).into(), broken),
            ("a width that is none", side(f32::NAN), broken),
            ("a negative one", side(-1.0), broken),
        ];
        for (name, own, expected) in cases {
            assert_eq!(why(content(&Content::View(own))), expected, "{name}");
        }
    }

    /// What hangs on a node counts and is looked at like the node itself, on a node and on a part of
    /// a drawing.
    #[test]
    fn a_look_is_refused_for_what_is_in_it() {
        let follows = |along: Vec<[f32; 2]>| Amount {
            at: 0.0,
            follows: Some(Box::new(Follows { along, ..Follows::default() })),
        };
        let turned = |turn: Amount| Some(Box::new(Paint { turn: Some(turn), ..Paint::default() }));
        let deep = (0..Cond::DEEPEST).fold(Cond::default(), |own, _| Cond::Not(Box::new(own)));
        let range = |at| {
            let own = crate::view::Range { at, most: 1.0, ..crate::view::Range::default() };
            Some(Box::new(Behaviour::Range(own)))
        };
        let key = |key: &str| Hand { what: Gesture::Key(key.into()), ..Hand::default() };
        let room = |own: Room| Some(Box::new(own));
        let least = |own: f32| room(Room { least_width: Some(own), ..Room::default() });
        let above = |inside: Node| {
            Some(Box::new(crate::view::Above { node: inside, ..crate::view::Above::default() }))
        };
        let many = vec![When::default(); NODES + 1];
        let rest = Look::default;
        let (large, broken) = (Err("large"), Err("broken"));
        let cases = [
            ("a turn", Look { paint: turned((-90.0).into()), ..rest() }, Ok(())),
            ("one to nowhere", Look { paint: turned(f32::NAN.into()), ..rest() }, broken),
            (
                "points that rise",
                Look { paint: turned(follows(vec![[0.0, 9.0], [1.0, 0.0]])), ..rest() },
                Ok(()),
            ),
            (
                "points that do not",
                Look { paint: turned(follows(vec![[1.0, 9.0], [0.0, 0.0]])), ..rest() },
                broken,
            ),
            (
                "too many of them",
                Look { paint: turned(follows(vec![[0.0; 2]; POINTS + 1])), ..rest() },
                large,
            ),
            ("too many conditions", Look { when: many, ..rest() }, large),
            (
                "one too deep",
                Look { when: vec![When { on: deep, ..When::default() }], ..rest() },
                broken,
            ),
            ("a range", Look { does: range(0.5), ..rest() }, Ok(())),
            ("one to nowhere", Look { does: range(f64::NAN), ..rest() }, broken),
            ("a key", Look { hands: vec![key("Ctrl+S")], ..rest() }, Ok(())),
            ("one there is not", Look { hands: vec![key("Ctrl+Left")], ..rest() }, broken),
            ("a room", Look { room: least(9.0), ..rest() }, Ok(())),
            ("one below nothing", Look { room: least(-9.0), ..rest() }, broken),
            ("what opens over it", Look { above: above(deep_node()), ..rest() }, large),
            ("what is in the hand", Look { drags_as: Some(deep_node().into()), ..rest() }, large),
        ];
        for (name, look, expected) in cases {
            let part = Shape::Part(Box::new(Part { look: look.clone(), ..Part::default() }));
            let drawn = Drawing::new(9.0, 9.0).shape(part);
            let own = Node { look: Box::new(look), ..Node::default() };
            assert_eq!(why(view(&own)), expected, "{name}");
            let within = Kind::Drawing(drawn.clone()).into();
            assert_eq!(why(view(&within)), expected, "{name} in a drawing");
            let layer = Content::Frames(vec![drawn]);
            assert_eq!(why(content(&layer)), expected, "{name} in a layer");
        }
    }

    fn deep_node() -> Node {
        deep(LEVELS)
    }

    /// Regression: neither the words of an entry nor how deep it lay was looked at before all of a
    /// menu was gone through.
    #[test]
    fn a_menu_is_refused_for_its_words_and_as_soon_as_it_is_too_deep() {
        let entry = |label: usize| MenuEntry { label: "a".repeat(label), ..MenuEntry::default() };
        let within = |levels: usize| {
            (1..levels).fold(entry(1), |own, _| MenuEntry { entries: vec![own], ..entry(1) })
        };
        let step = crate::group::Step { word: "a".repeat(WORDS * NODES), ..Default::default() };
        let group = Some(crate::group::Group(vec![step]));
        let large = Err("large");
        let menus = [
            ("many", vec![entry(1); NODES / 2], Ok(())),
            ("too many", vec![entry(1); NODES + 1], large),
            ("deep", vec![within(LEVELS / 2)], Ok(())),
            ("too deep", vec![within(LEVELS + 1)], large),
            ("long words", vec![entry(WORDS * 10); NODES / 10], large),
            ("the long word of a group", vec![MenuEntry { group, ..entry(1) }], large),
        ];
        for (name, menu, expected) in menus {
            assert_eq!(why(content(&Content::Menu(menu.clone()))), expected, "{name}");
            let look = Look { menu: menu.clone(), ..Look::default() };
            let own = Node { look: Box::new(look), ..Node::default() };
            assert_eq!(why(view(&own)), expected, "{name} on a node");
            let button = Kind::Menu { label: String::new(), icon: None, entries: menu };
            assert_eq!(why(view(&button.into())), expected, "{name} on a button");
        }
        let known = vec!["a".repeat(WORDS); NODES + 1];
        let own = Kind::Arranged(crate::view::Arranged { known, ..Default::default() });
        assert_eq!(why(view(&own.into())), large, "the names an arrangement was made for");
    }

    #[test]
    fn a_path_counts_as_what_is_drawn_of_it() {
        let path = |count: usize, last: Option<Step>| {
            let bend = Step::Bend([0.0; 2], [1.0; 2]);
            let steps = std::iter::repeat_n(bend, count).chain(last).collect();
            let outline = Some(Outline::Path { steps, reach: 4.0 });
            let part = Part { outline, ..Part::default() };
            view(&Kind::Drawing(Drawing::new(9.0, 9.0).shape(Shape::Part(Box::new(part)))).into())
        };
        assert_eq!(path(OUTLINE / CURVE - 1, Some(Step::Close)), Ok(()));
        assert_eq!(path(OUTLINE / CURVE, Some(Step::Close)), Err(Refused::Large), "an area");
        assert_eq!(path(POINTS / CURVE, None), Ok(()), "a line");
        assert_eq!(path(POINTS / CURVE + 1, None), Err(Refused::Large));
    }
}
