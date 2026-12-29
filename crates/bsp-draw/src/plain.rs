//! A view brought down to what a picture knows: the app's composed parts become rows, columns
//! and words, and what a picture leaves out is gone.

use backspin_contract::view::{Align, Icon, Kind, Look, Node, Picture, Space, TextStyle};

/// How deep a view is read. Nobody nests a cover this deep.
const DEEPEST: usize = 48;
/// How wide a clip of a wall stands in a picture.
const CLIP: f32 = 160.0;
/// The icon of an empty place.
const EMPTY_ICON: f32 = 32.0;

fn text(text: &str, style: TextStyle) -> Node {
    Kind::Text { text: text.to_owned(), style }.into()
}

fn muted(mut node: Node) -> Node {
    node.look.is_muted = true;
    node
}

fn icon(icon: &Icon, side: Option<f32>) -> Node {
    let look = Look { width: side, height: side, ..Look::default() };
    Node { look, ..Kind::Icon(icon.clone()).into() }
}

/// `node` as the layout takes it, or nothing when a picture leaves it out.
pub(crate) fn plain(node: &Node) -> Option<Node> {
    read(node, 0)
}

/// Goes down the tree. [`own`] builds many nodes at once and so stays out of the recursion: its frame
/// at every level would fill a thread's stack.
fn read(node: &Node, depth: usize) -> Option<Node> {
    if depth > DEEPEST {
        return None;
    }
    let below = node.children.iter().filter_map(|child| read(child, depth + 1)).collect();
    own(node, below)
}

/// `node` with what a picture shows of its children.
#[inline(never)]
#[expect(clippy::too_many_lines, reason = "one arm per part of the app")]
fn own(node: &Node, below: Vec<Node>) -> Option<Node> {
    let mut look = node.look.clone();
    let (kind, children) = match &node.kind {
        Kind::Row
        | Kind::Column
        | Kind::Wrap
        | Kind::Grid { .. }
        | Kind::Stack
        | Kind::Card
        | Kind::Spacer
        | Kind::Divider
        | Kind::Text { .. }
        | Kind::Icon(_)
        | Kind::Picture(_)
        | Kind::Chip { .. }
        | Kind::Progress(Some(_))
        | Kind::Drawing(_) => (node.kind.clone(), below),
        Kind::Scroll => (Kind::Column, below),
        Kind::List { row_height, .. } => {
            let rows = below.into_iter().map(|mut row| {
                row.look.height = Some(*row_height);
                row
            });
            look.gap = look.gap.or(Some(Space::None));
            (Kind::Column, rows.collect())
        }
        Kind::Split { share } => {
            let shares = [*share, 1.0 - *share];
            let parts = below.into_iter().zip(shares).map(|(mut part, share)| {
                part.look.grow = share.clamp(0.05, 0.95);
                part
            });
            look.align = Align::Stretch;
            (Kind::Row, parts.collect())
        }
        Kind::Section { title } => {
            let title = std::iter::once(text(title, TextStyle::Heading));
            (Kind::Column, title.chain(below).collect())
        }
        Kind::Setting { label } => {
            let parts = [text(label, TextStyle::Label), Kind::Spacer.into()];
            (Kind::Row, parts.into_iter().chain(below).collect())
        }
        Kind::Item { label, icon: own, trailing, .. } => {
            let mut parts: Vec<Node> = own.iter().map(|own| icon(own, None)).collect();
            parts.push(text(label, TextStyle::Label));
            if !trailing.is_empty() {
                parts.push(Kind::Spacer.into());
                parts.push(muted(text(trailing, TextStyle::Small)));
            }
            let line = Node { children: parts, ..Kind::Row.into() };
            (Kind::Column, std::iter::once(line).chain(below).collect())
        }
        Kind::Stat { value, label } => {
            let mut value = text(value, TextStyle::Display);
            value.look.tone = look.tone;
            look.gap = look.gap.or(Some(Space::None));
            (Kind::Column, vec![value, muted(text(label, TextStyle::Small))])
        }
        Kind::Empty { icon: own, title, text: said } => {
            look.align = Align::Center;
            let parts = [
                muted(icon(own, Some(EMPTY_ICON))),
                text(title, TextStyle::Heading),
                muted(text(said, TextStyle::Body)),
            ];
            (Kind::Column, parts.into_iter().chain(below).collect())
        }
        Kind::Clips { clips, in_one_line } => {
            let clips = clips.iter().map(|clip| {
                let look = Look { width: Some(CLIP), ..Look::default() };
                Node { look, ..Kind::Picture(Picture::Clip(*clip)).into() }
            });
            (if *in_one_line { Kind::Row } else { Kind::Wrap }, clips.collect())
        }
        Kind::Player(clip) => (Kind::Picture(Picture::Clip(*clip)), Vec::new()),
        _ => return None,
    };
    Some(Node { kind, look, children, ..Node::default() })
}
