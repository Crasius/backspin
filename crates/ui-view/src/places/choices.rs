//! What stands in an open menu, asked for and carried out by the names of what the user read
//! ([`crate::menu`]).

use std::rc::Rc;

use backspin_contract::link::{About, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::place::Content;
use backspin_contract::view::Value;
use bsp_i18n::t;

use super::open::subject;
use super::{Added, Places};
use crate::menu::{Choice, Whose};

/// One answer of an add-on in a view: what the user reads there and what a pick in it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    view: ViewId,
    revision: u64,
}

#[expect(clippy::multiple_inherent_impl, reason = "what menus need is a topic of its own")]
impl Places {
    /// What `whose` answered last, with that answer's name. It is asked for as long as somebody
    /// calls this; none until the add-on has answered in this run, and for what is not there.
    pub fn answer_of(&self, whose: &Whose) -> Option<(Rc<Content>, Answer)> {
        let added = self.named(whose)?;
        let content = self.show(&added, whose.about.clone())?;
        Some((content, self.answer_in(&added, &whose.about)?))
    }

    /// The answer a view stands on now; none while the add-on has not answered in this run.
    pub fn answer_in(&self, added: &Added, about: &About) -> Option<Answer> {
        let key = (added.addon.clone(), added.contribution.id.clone(), subject(about));
        let open = self.open.borrow();
        let own = open.get(&key).filter(|own| own.revision > 0 && !own.is_old)?;
        Some(Answer { view: own.view, revision: own.revision })
    }

    /// Carries out what the user picked: exactly that, or nothing where it is gone, and then they
    /// are told.
    pub fn choose(&self, choice: &Choice) {
        self.picked.set(None);
        let Choice { whose, entry } = choice;
        let is_there = match entry {
            None => self.named(whose).map(|added| self.run(&added, whose.about.clone())).is_some(),
            Some((answer, action)) => self.act_on(*answer, *action),
        };
        if !is_there {
            tracing::info!(addon = whose.addon, "what was picked in a menu is gone");
            let line = t!("menu.gone").to_owned();
            self.failed.borrow_mut().push((whose.addon.clone(), line));
        }
    }

    /// Has the add-on do `action` as it stood in `answer`; whether it still knows that one.
    fn act_on(&self, answer: Answer, action: u32) -> bool {
        let Answer { view, revision } = answer;
        let keys = self.keys.borrow();
        let mut open = self.open.borrow_mut();
        let own = keys.get(&view).and_then(|key| open.get_mut(key));
        let Some(own) = own.filter(|own| own.knows(revision)) else { return false };
        own.has_acted = true;
        let value = Value::None;
        self.link.send(ToHost::Act { view, revision, action, value, by_itself: false });
        true
    }

    /// What an add-on that is on has under these names.
    fn named(&self, whose: &Whose) -> Option<Rc<Added>> {
        let added = self.added.borrow();
        let is_it = |own: &&Rc<Added>| {
            own.addon == whose.addon && own.contribution.id == whose.contribution
        };
        added.iter().find(is_it).cloned()
    }
}
