//! What stands in an open menu, asked for and carried out by the names of what the user read
//! ([`crate::menu`]).

use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::link::{About, Cause, Condition, ToHost};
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
    pub fn answer_of(&self, whose: &Whose) -> Option<(Arc<Content>, Answer)> {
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
        self.choose_with(choice, Value::None);
    }

    /// The same for a pick that brings `value` to the add-on.
    pub fn choose_with(&self, choice: &Choice, value: Value) {
        self.picked.set(None);
        let Choice { whose, entry } = choice;
        let is_there = match entry {
            None => self.named(whose).map(|added| self.run(&added, whose.about.clone())).is_some(),
            // An answer is of one start of one package: it says all but what the user hid.
            Some((answer, action)) => {
                !self.is_hidden(whose) && self.act_on(*answer, *action, value)
            }
        };
        if !is_there {
            self.says_gone(&whose.addon);
        }
    }

    /// The user picked something of `addon` in a menu that is not there any more: they are told.
    pub fn says_gone(&self, addon: &str) {
        tracing::info!(addon, "what was picked in a menu is gone");
        self.failed.borrow_mut().push((addon.to_owned(), t!("menu.gone").to_owned()));
    }

    /// Whether what the user picked still means what they read: its add-on runs, knows the answer it
    /// stood in, and they have not hidden it since.
    pub fn still_has(&self, choice: &Choice) -> bool {
        let Choice { whose, entry } = choice;
        let Some((Answer { view, revision }, _)) = entry else {
            return self.named(whose).is_some();
        };
        let (keys, open) = (self.keys.borrow(), self.open.borrow());
        let own = keys.get(view).and_then(|key| open.get(key));
        !self.is_hidden(whose) && own.is_some_and(|own| own.knows(*revision))
    }

    /// Has the add-on do `action` as it stood in `answer`; whether it still knows that one.
    fn act_on(&self, answer: Answer, action: u32, value: Value) -> bool {
        let Answer { view, revision } = answer;
        let keys = self.keys.borrow();
        let mut open = self.open.borrow_mut();
        let own = keys.get(&view).and_then(|key| open.get_mut(key));
        let Some(own) = own.filter(|own| own.knows(revision)) else { return false };
        own.has_acted = true;
        self.link.send(ToHost::Act { view, revision, action, value, cause: Cause::User });
        true
    }

    /// What `whose` names, while the user can have it: its add-on is on, is still that package and
    /// can run, and they have not hidden it.
    pub fn named(&self, whose: &Whose) -> Option<Rc<Added>> {
        if self.is_hidden(whose) || !self.can_run(&whose.addon) {
            return None;
        }
        let is_it = |own: &&Rc<Added>| {
            (&own.addon, own.stamp, &own.contribution.id)
                == (&whose.addon, whose.stamp, &whose.contribution)
        };
        self.added.borrow().iter().find(is_it).cloned()
    }

    fn is_hidden(&self, whose: &Whose) -> bool {
        self.hidden.borrow().contains(&format!("{}/{}", whose.addon, whose.contribution))
    }

    /// Whether the add-on would be started for something the user does: one that only crashed is.
    fn can_run(&self, addon: &str) -> bool {
        let addons = self.addons.borrow();
        let own = addons.iter().find(|own| own.package.id == addon);
        own.is_some_and(|own| !matches!(own.condition, Condition::Paused(_) | Condition::Cannot(_)))
    }
}
