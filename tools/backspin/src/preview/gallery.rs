//! The gallery (`addons/examples/gallery`) at work in this program: what it shows answers the hand
//! with its own code.
//!
//! The views of an add-on's tests have nobody behind them, for the test they come from is over.

use ::gallery::{Alone, CHAPTERS};
use backspin::test::Bare;
use backspin_contract::decode;
use backspin_contract::message::{FromAddon, ToAddon, ViewId};
use backspin_contract::op::{Answer, Question};
use backspin_contract::place::{Content, Contribution, Place, Subject};
use backspin_contract::view::{Node, Value};

use crate::shot::{Pose, View};

/// One building block, open.
pub(super) struct Open {
    gallery: Bare,
    revision: u64,
}

const VIEW: ViewId = ViewId(1);

/// What the add-on is called.
pub(super) const ID: &str = "gallery";

/// What a building block is told about the app: that there is nothing.
fn answers(question: &Question) -> Answer {
    match question {
        Question::Clips(_) => Answer::Clips(Vec::new()),
        Question::Settings { .. } => Answer::Settings(None),
        Question::Saved(_) => Answer::Saved(None),
        Question::Words => Answer::Words(None),
        _ => Answer::Newer,
    }
}

/// Each building block as it is at first, by its name, which begins with its chapter.
pub(super) fn views() -> Vec<View> {
    let names = CHAPTERS.iter().flat_map(|own| own.all.iter().map(|one| one.id(own)));
    let mut all = Open::starts();
    let of = |name: String| View {
        own: Contribution::new(&*name, Place::Page, &*name),
        node: all.shows(&name),
        pose: Pose::default(),
        name,
    };
    let mut views: Vec<View> = names.map(of).collect();
    views.sort_by(|one, other| one.name.cmp(&other.name));
    views
}

impl Open {
    /// Opens the building block `name`, with what it shows.
    pub fn of(name: &str) -> (Self, Node) {
        let mut own = Self::starts();
        let shown = own.shows(name);
        (own, shown)
    }

    fn starts() -> Self {
        Self { gallery: Bare::start::<Alone>(ID, |own| answers(&own)), revision: 0 }
    }

    /// Opens `name` in place of what was open.
    fn shows(&mut self, name: &str) -> Node {
        self.tells(ToAddon::Hide(VIEW));
        let (contribution, subject) = (name.to_owned(), Subject::None);
        self.tells(ToAddon::Show { view: VIEW, contribution, subject }).unwrap_or_default()
    }

    /// Does what the hand did; what it shows then, where that is something new.
    pub fn hears(&mut self, action: u32, value: Value) -> Option<Node> {
        let revision = self.revision;
        self.tells(ToAddon::Act { view: VIEW, revision, action, value })
    }

    fn tells(&mut self, message: ToAddon) -> Option<Node> {
        let mut shown = None;
        for said in self.gallery.handle(message) {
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
    fn a_building_block_shows_what_its_own_code_makes_of_a_hand() {
        let (mut open, before) = Open::of("kit-rating");
        let mut actions = Vec::new();
        before.each(&mut |node| actions.extend(node.on.iter().map(|own| own.action)));
        let shows_another = |action: &u32| {
            let now = open.hears(*action, Value::Number(1.0));
            now.is_some_and(|now| now != before)
        };
        assert!(actions.iter().any(shows_another), "a rating can be changed");
    }
}
