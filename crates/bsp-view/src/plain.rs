//! A view brought down to what a picture knows: the app's composed parts become rows, columns and
//! words, and what a picture leaves out is gone. Each kind says itself what stands for it
//! ([`Widget::plain`]).

use backspin_contract::view::{Icon, Kind, Look, Node, TextStyle};

use crate::kind::{Widget, widget};

/// How deep a view is read. Nobody nests a cover this deep.
const DEEPEST: usize = 48;

/// `node` as a picture shows it, or nothing when it leaves it out. No hand reaches what comes back:
/// it has no action, no menu and nothing of the app's own controls.
pub fn plain(node: &Node) -> Option<Node> {
    read(node, 0)
}

fn read(node: &Node, depth: usize) -> Option<Node> {
    if depth > DEEPEST {
        return None;
    }
    let mut look = still(&node.look);
    let parts = Parts { node, depth };
    let (kind, children) = widget!(node, own => own.plain(&mut look, parts))?;
    Some(Node { kind, look, children, ..Node::default() })
}

/// The children of a node, brought down as well.
#[derive(Clone, Copy)]
pub(crate) struct Parts<'a> {
    node: &'a Node,
    depth: usize,
}

impl Parts<'_> {
    pub fn read(self) -> Vec<Node> {
        self.node.children.iter().filter_map(|child| read(child, self.depth + 1)).collect()
    }
}

/// `look` without what a hand would do, and without a length that is none: whoever draws a picture
/// may be given a view nobody has looked at.
fn still(look: &Look) -> Box<Look> {
    let length = |own: Option<f32>| own.filter(|own| own.is_finite()).map(|own| own.max(0.0));
    Box::new(Look {
        width: length(look.width),
        height: length(look.height),
        max_width: length(look.max_width),
        grow: length(Some(look.grow)).unwrap_or(0.0),
        gap: look.gap,
        pad: look.pad,
        align: look.align,
        tone: look.tone,
        is_strong: look.is_strong,
        is_muted: look.is_muted,
        is_number: look.is_number,
        is_round: look.is_round,
        is_one_line: look.is_one_line,
        is_selected: look.is_selected,
        // What stands for a picture that is missing is made of it.
        hint: look.hint.clone(),
        paint: look.paint.clone(),
        room: look.room.clone(),
        when: look.when.clone(),
        ..Look::default()
    })
}

pub(crate) fn text(text: &str, style: TextStyle) -> Node {
    Kind::text(text, style).into()
}

pub(crate) fn muted(mut node: Node) -> Node {
    node.look.is_muted = true;
    node
}

pub(crate) fn icon(icon: &Icon) -> Node {
    Kind::Icon(icon.clone()).into()
}
