//! What a hand finds in a view. As in the app what is disabled answers nothing, and nothing in it does.

use backspin_contract::drawing::Shape;
use backspin_contract::view::{Kind, Look, Node};

use super::names::not_there;
use super::{What, is_called};

/// `tree` as a hand meets it.
pub(in crate::test) fn usable(tree: &Node) -> Node {
    let mut own = tree.clone();
    node(&mut own, None);
    own
}

/// That what is called `name` in the usable `tree` is not what a test asked for: `nothing called .. can be
/// clicked`, and what `all` can, or why it is disabled.
pub(in crate::test) fn cannot(
    tree: &Node,
    name: &str,
    what: &str,
    all: impl IntoIterator<Item = String>,
) -> String {
    match because(What::Node(tree), name) {
        Some(because) => because,
        None => not_there(&format!("nothing called `{name}` {what}"), all),
    }
}

/// Why what is called so cannot be used.
fn because(own: What<'_>, name: &str) -> Option<String> {
    let is_it = own.is_called(name)
        || matches!(own, What::Node(own) if is_called(own, name) || own.words().first() == Some(&name));
    let off = own.look().disabled_because.as_ref();
    let why = match own {
        What::Node(Node { kind: Kind::Tick { by_itself, .. }, .. }) if !by_itself.is_empty() => {
            Some(format!("`{name}` is ticked by itself: {by_itself}"))
        }
        _ => off.map(|because| format!("`{name}` is disabled: {because}")),
    };
    let mut found = why.filter(|_| is_it);
    if found.is_none() {
        own.any(&mut |inside| {
            found = because(inside, name);
            found.is_some()
        });
    }
    found
}

/// Takes from `own` what it would answer where it is disabled, or `around` it something is.
fn node(own: &mut Node, around: Option<&str>) {
    let off = look(&mut own.look, around);
    let is_by_itself = matches!(&own.kind, Kind::Tick { by_itself, .. } if !by_itself.is_empty());
    if off.is_some() || is_by_itself {
        own.on.clear();
    }
    match &mut own.kind {
        Kind::Menu { entries, .. } if off.is_some() => entries.clear(),
        Kind::Text { runs, .. } if off.is_some() => {
            for run in runs {
                run.action = None;
                run.does.clear();
            }
        }
        Kind::Drawing(drawn) => shapes(&mut drawn.shapes, off.as_deref()),
        _ => {}
    }
    let above = own.look.above.as_deref_mut().map(|own| &mut own.node);
    for inside in own.children.iter_mut().chain(&mut own.tools).chain(above) {
        node(inside, off.as_deref());
    }
}

fn shapes(all: &mut [Shape], around: Option<&str>) {
    for own in all {
        match own {
            Shape::Cut { shapes: inside, .. } => shapes(inside, around),
            Shape::Part(own) => {
                let off = look(&mut own.look, around);
                if off.is_some() {
                    own.on.clear();
                }
                shapes(&mut own.shapes, off.as_deref());
            }
            _ => {}
        }
    }
}

/// Why it is disabled, if it is; then it says so itself.
fn look(own: &mut Look, around: Option<&str>) -> Option<String> {
    let off = own.disabled_because.clone().or_else(|| around.map(str::to_owned))?;
    own.hands.clear();
    own.menu.clear();
    own.keeps.clear();
    (own.does, own.drags, own.takes) = (None, None, None);
    own.disabled_because = Some(off.clone());
    Some(off)
}
