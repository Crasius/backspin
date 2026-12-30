//! The kit's gallery at work in this program: its components answer the hand with their own code.
//!
//! The views of an add-on's tests have nobody behind them, for the test they come from is over.

use backspin::test::Bare;
use backspin::view::kit::{ALL, Gallery};
use backspin_contract::decode;
use backspin_contract::message::{FromAddon, ToAddon, ViewId};
use backspin_contract::op::{Answer, Question};
use backspin_contract::place::{Content, Contribution, Place, Subject};
use backspin_contract::view::{Node, Value};

use crate::shot::{Pose, View};

/// One component, open.
pub(super) struct Open {
    kit: Bare,
    revision: u64,
}

const VIEW: ViewId = ViewId(1);

/// What a component is told about the app: that there is nothing.
fn answers(question: &Question) -> Answer {
    match question {
        Question::Clips(_) => Answer::Clips(Vec::new()),
        Question::Settings { .. } => Answer::Settings(None),
        Question::Saved(_) => Answer::Saved(None),
        Question::Words => Answer::Words(None),
        _ => Answer::Newer,
    }
}

/// The components, in the order of the kit, each as it is at first.
pub(super) fn views() -> Vec<View> {
    let of = |(name, _): &(&str, _)| View {
        name: (*name).to_owned(),
        own: Contribution::new(*name, Place::Page, *name),
        node: Open::of(name).1,
        pose: Pose::default(),
    };
    ALL.iter().map(of).collect()
}

impl Open {
    /// Opens the component `name`, with what it shows.
    pub fn of(name: &str) -> (Self, Node) {
        let mut own = Self { kit: Bare::start::<Gallery>("kit", |own| answers(&own)), revision: 0 };
        let subject = Subject::None;
        let shown = own.tells(ToAddon::Show { view: VIEW, contribution: name.to_owned(), subject });
        (own, shown.unwrap_or_default())
    }

    /// Does what the hand did; what it shows then, where that is something new.
    pub fn hears(&mut self, action: u32, value: Value) -> Option<Node> {
        let revision = self.revision;
        self.tells(ToAddon::Act { view: VIEW, revision, action, value })
    }

    fn tells(&mut self, message: ToAddon) -> Option<Node> {
        let mut shown = None;
        for said in self.kit.handle(message) {
            let FromAddon::Shown { revision, content, .. } = said else { continue };
            self.revision = revision;
            // Nothing in it: it looks as before.
            if let Ok(Content::View(node)) = decode(&content.0) {
                shown = Some(node);
            }
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_shows_what_its_own_code_makes_of_a_hand() {
        assert_eq!(views().len(), ALL.len());
        let (mut open, before) = Open::of("rating");
        let mut actions = Vec::new();
        before.each(&mut |node| actions.extend(node.on.iter().map(|own| own.action)));
        let shows_another = |action: &u32| {
            let now = open.hears(*action, Value::Number(1.0));
            now.is_some_and(|now| now != before)
        };
        assert!(actions.iter().any(shows_another), "a rating can be changed");
    }
}
