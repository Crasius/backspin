//! The pointer of a test: what it comes over and leaves, and where on it it is.

use backspin_contract::view::{Effect, Gesture, Keys, Node, Value, answering};

use super::seen::What;
use super::{OnIt, Shown};
use crate::Addon;

/// What `name` calls, with all it lies in, from the outside; empty when nothing is called so.
fn way<'a>(own: What<'a>, name: &str, found: &mut Vec<What<'a>>) -> bool {
    found.push(own);
    let is_here = own.is_called(name) || own.any(&mut |inside| way(inside, name, found));
    if !is_here {
        found.pop();
    }
    is_here
}

/// What all on the way to `to`, and not on the one to `from`, do for the pointer that comes there
/// or leaves.
fn told(tree: &Node, from: &str, to: &str) -> Vec<(Option<u32>, Vec<Effect>)> {
    let [mut before, mut all] = [Vec::new(), Vec::new()];
    way(What::Node(tree), from, &mut before);
    way(What::Node(tree), to, &mut all);
    let looks = all.into_iter().map(What::look).filter(|own| own.disabled_because.is_none());
    let new = looks.filter(|own| !before.iter().any(|old| std::ptr::eq(old.look(), *own)));
    let hands = new.filter_map(|own| {
        let at = answering(&own.hands, |own| *own == Gesture::Hover, Keys::default())?;
        own.hands.get(at)
    });
    hands.map(|own| (own.action, own.does.clone())).collect()
}

#[expect(clippy::multiple_inherent_impl, reason = "what a test does with a view stands by topic")]
impl<T: Addon> Shown<'_, T> {
    /// The pointer rests on what is called so: a view, or an area of a drawing. What waits for it
    /// hears of it, and what it was on before.
    #[track_caller]
    pub fn hovers(&mut self, name: &str) -> &mut Self {
        self.goes_to(OnIt { name: name.to_owned(), at: None })
    }

    /// [`Shown::hovers`] at a place on it, in shares of it: `[0.8, 0.5]` is far to the right, in the
    /// middle of its height. A `pointer(..)` over it is there too, and so is the hand that then
    /// does something to it.
    #[track_caller]
    pub fn hovers_at(&mut self, name: &str, at: [f32; 2]) -> &mut Self {
        self.goes_to(OnIt { name: name.to_owned(), at: Some(at) })
    }

    #[track_caller]
    fn goes_to(&mut self, to: OnIt) -> &mut Self {
        let from = self.eyes().hovered.replace(to.clone()).unwrap_or_default();
        let (tree, revision) = (self.tree(), self.revision());
        let left = told(tree, &to.name, &from.name).into_iter().map(|own| (own, false));
        let new = told(tree, &from.name, &to.name).into_iter().map(|own| (own, true));
        // From the inside where it leaves, and from the outside where it comes.
        let all: Vec<_> = left.rev().chain(new).collect();
        let mut on = Vec::new();
        way(What::Node(tree), &to.name, &mut on);
        let group = on.last().map(|own| own.look().group.clone()).filter(|own| !own.is_empty());
        if let Some((group, at)) = group.zip(to.at) {
            self.eyes().points(&group, at);
        }
        for ((action, does), is_over) in all {
            let heard = self.eyes().does_by(&does, false);
            self.hears(heard);
            if let Some(action) = action {
                self.act_on(revision, action, Value::Bool(is_over));
            }
        }
        self
    }
}
