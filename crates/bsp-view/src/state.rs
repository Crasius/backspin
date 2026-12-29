//! What a control shows between the user's hand and the add-on's answer.
//!
//! An add-on answers a change by showing its view again, a few milliseconds later or, when it is
//! busy, much later. Until then the control shows what the user made of it ([`View::shown`]). Several
//! changes can be on their way (a dragged slider, a typed word): an answer that is one of them is
//! an echo of an earlier one and changes nothing, any other value is the add-on's own word and is
//! shown. An add-on that answers without taking the change over keeps its value, and so does one
//! whose handler failed.
//!
//! **Bound**: one entry per control the user is changing, with the changes on their way, at most
//! [`MOST`]; at idle none. The painter keeps them ([`Stage::keep`]).

use std::any::Any;

use backspin_contract::view::State;

use crate::id::Id;
use crate::stage::Stage;
use crate::view::View;

/// The most changes remembered of one control; an echo of an older one counts as the add-on's word.
const MOST: usize = 256;

/// The changes of one control that are on their way.
#[derive(Clone, Debug)]
struct Pending<T> {
    /// The add-on's value when the last echo came.
    theirs: T,
    sent: Vec<T>,
    /// [`View::answers`] when the last change was sent or the last echo came.
    answers: u64,
}

fn pending_id(id: Id) -> Id {
    id.with("pending")
}

/// What [`View::shown`] says.
pub(crate) fn shown<'d, S: Stage<'d>, T>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    id: Id,
    theirs: &T,
) -> T
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let pending = view.stage.recall::<Pending<T>>(on, pending_id(id));
    let had_pending = pending.is_some();
    let answers = view.answers;
    let pending = pending.and_then(|mut own| own.follow(theirs, answers).then_some(own));
    let last = pending.as_ref().and_then(|own| own.sent.last().cloned());
    let is_on_its_way = last.is_some();
    let now = last.unwrap_or_else(|| theirs.clone());
    if had_pending {
        view.stage.keep(on, pending_id(id), pending);
    }
    tell(view, id, &now, is_on_its_way);
    now
}

/// The looks that wait for it know what stands on the screen, not what the add-on said last.
fn tell<'d, S: Stage<'d>>(view: &mut View<'d, S>, id: Id, now: &dyn Any, is_on_its_way: bool) {
    let Some(at) = view.alive.with_id(id) else { return };
    let is_on = now.downcast_ref::<bool>().map(|own| Some(*own));
    if let Some(is_on) = is_on.or_else(|| now.downcast_ref::<Option<bool>>().copied()) {
        view.alive.tell(at, State::Checked, is_on == Some(true));
        view.alive.tell(at, State::Mixed, is_on.is_none());
    }
    view.alive.tell(at, State::Unsent, is_on_its_way);
}

/// What the control `id` shows now, for whoever only looks.
pub(crate) fn peek<'d, S: Stage<'d>, T>(view: &View<'d, S>, on: &S::Floor, id: Id, theirs: &T) -> T
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let pending = view.stage.recall::<Pending<T>>(on, pending_id(id));
    let last = pending.and_then(|mut own| {
        let is_under_way = own.follow(theirs, view.answers);
        own.sent.pop().filter(|_| is_under_way)
    });
    last.unwrap_or_else(|| theirs.clone())
}

/// What [`View::changed`] does.
pub(crate) fn changed<'d, S: Stage<'d>, T>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    id: Id,
    (theirs, mine): (&T, T),
) where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let id = pending_id(id);
    let answers = view.answers;
    let fresh = || Pending { theirs: theirs.clone(), sent: Vec::new(), answers };
    let mut pending = view.stage.recall::<Pending<T>>(on, id).unwrap_or_else(fresh);
    if pending.sent.len() == MOST {
        pending.sent.remove(0);
    }
    pending.sent.push(mine);
    pending.answers = answers;
    view.stage.keep(on, id, Some(pending));
}

impl<T: Clone + PartialEq> Pending<T> {
    /// Takes the add-on's value in; whether changes are still on their way.
    fn follow(&mut self, theirs: &T, answers: u64) -> bool {
        if *theirs == self.theirs {
            // An answer that changed nothing: the add-on does not take the change over.
            return answers == self.answers;
        }
        let Some(at) = self.sent.iter().position(|sent| sent == theirs) else { return false };
        self.sent.drain(..=at);
        self.theirs = theirs.clone();
        self.answers = answers;
        !self.sent.is_empty()
    }
}

/// The words of a field while the user types: they stay the user's until the add-on says others.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub text: String,
    theirs: String,
    sent: Vec<String>,
    submitted: Option<Submitted>,
    /// The pass that drew it last.
    drawn_in: u64,
}

/// Enter was pressed: the next answer decides what becomes of these words, and leaves what was typed
/// since.
#[derive(Clone, Debug)]
struct Submitted {
    text: String,
    /// [`View::answers`] then.
    answers: u64,
    /// How many of [`Draft::sent`] were on their way before it.
    before: usize,
}

impl Draft {
    pub fn new(theirs: &str) -> Self {
        Self { text: theirs.to_owned(), theirs: theirs.to_owned(), ..Self::default() }
    }

    /// Whether it was on the screen until now; notes that it is.
    pub fn stays(&mut self, pass: u64) -> bool {
        std::mem::replace(&mut self.drawn_in, pass) + 1 >= pass
    }

    /// Takes the add-on's words in, after `answers` answers.
    pub fn follow(&mut self, theirs: &str, answers: u64) {
        let is_new = self.theirs != theirs;
        if is_new {
            theirs.clone_into(&mut self.theirs);
            if let Some(at) = self.sent.iter().position(|sent| sent == theirs) {
                self.sent.drain(..=at);
                // An echo of what was typed before Enter: that one's answer is still to come.
                self.submitted.take_if(|own| own.before <= at);
                if let Some(own) = &mut self.submitted {
                    own.before -= at + 1;
                }
                return;
            }
        }
        let answered = self.submitted.take_if(|own| own.answers < answers);
        let has_typed_since = answered.as_ref().is_some_and(|own| own.text != self.text);
        if has_typed_since || !(is_new || answered.is_some()) {
            return;
        }
        self.sent.clear();
        theirs.clone_into(&mut self.text);
    }

    /// Whether the add-on has not taken all of it over yet.
    pub const fn is_on_its_way(&self) -> bool {
        !self.sent.is_empty()
    }

    /// The words went to the add-on.
    pub fn sent(&mut self) {
        if self.sent.len() == MOST {
            self.sent.remove(0);
        }
        self.sent.push(self.text.clone());
    }

    pub fn submitted(&mut self, answers: u64) {
        let (text, before) = (self.text.clone(), self.sent.len());
        self.submitted = Some(Submitted { text, answers, before });
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, Pending};

    #[test]
    fn an_echo_of_an_earlier_change_does_not_undo_a_later_one() {
        let mut slider = Pending { theirs: 1, sent: vec![2, 3, 4], answers: 7 };
        assert!(slider.follow(&1, 7), "nothing was answered yet");
        assert!(slider.follow(&3, 8), "an echo, and 4 is still on its way");
        assert_eq!(slider.sent, [4]);
        assert!(!slider.follow(&4, 9), "the last echo: the add-on's value is the user's");
        let mut refused = Pending { theirs: false, sent: vec![true], answers: 7 };
        assert!(!refused.follow(&false, 8), "answered without taking it over");
        let mut limited = Pending { theirs: 1, sent: vec![200], answers: 7 };
        assert!(!limited.follow(&100, 8), "the add-on's own word");
    }

    #[test]
    fn typed_words_stay_while_echoes_come_and_go_when_the_add_on_says_others() {
        let mut draft = Draft::new("");
        for typed in ["a", "ah", "ahr"] {
            draft.text = typed.to_owned();
            draft.sent();
        }
        draft.follow("a", 1);
        assert_eq!(draft.text, "ahr", "an echo changes nothing");
        draft.follow("ahr", 2);
        draft.submitted(2);
        draft.follow("", 3);
        assert_eq!(draft.text, "", "the add-on emptied it");
        draft.text = "ace".to_owned();
        draft.submitted(3);
        draft.follow("", 3);
        assert_eq!(draft.text, "ace", "Enter alone empties nothing");
        draft.follow("", 4);
        assert_eq!(draft.text, "", "the answer to Enter does, where the field follows no value");
    }

    /// Regression: the answer to Enter took away what the user had typed meanwhile.
    #[test]
    fn what_is_typed_after_enter_stands_when_the_answer_comes() {
        let mut draft = Draft::new("");
        let types = |draft: &mut Draft, text: &str| {
            draft.text = text.to_owned();
            draft.sent();
        };
        types(&mut draft, "ace");
        draft.submitted(1);
        types(&mut draft, "ace r");
        draft.follow("ace", 2);
        draft.follow("", 3);
        assert_eq!(draft.text, "ace r", "the add-on emptied what was submitted");
        draft.follow("ace r", 4);
        assert!(!draft.is_on_its_way());
        draft.follow("clutch", 5);
        assert_eq!(draft.text, "clutch", "its own word later on counts");

        draft.submitted(5);
        types(&mut draft, "clutches");
        draft.follow("clutches", 6);
        types(&mut draft, "clutch");
        draft.follow("clutches", 7);
        assert_eq!(draft.text, "clutch", "Enter has long been answered");

        let mut unbound = Draft::new("");
        "ace".clone_into(&mut unbound.text);
        unbound.submitted(1);
        "ace r".clone_into(&mut unbound.text);
        unbound.follow("", 2);
        assert_eq!(unbound.text, "ace r");
    }
}
