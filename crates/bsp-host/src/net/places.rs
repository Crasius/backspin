//! Where an add-on may send what is the user's: their clips, and whatever it says once it knows
//! their voice or their keys ([`Places`]).
//!
//! The user says yes to a place once, and one question about it is open at a time: whoever wants to
//! send there meanwhile waits for the answer and takes it, a no as well.
//!
//! **After a no only a click brings up the next question** (`runner::clicks`), about whatever place:
//! without one it fails and nobody is asked. That holds for the whole add-on, since one that may
//! name any address would have a new place for every question; and until the next yes or the end of
//! the host. A question nobody answered is no no.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

use backspin_contract::op::{Fault, FaultKind};

use crate::library::fault;
use crate::work::Work;

/// How a question came out: the fault of a no; nothing after a yes, or when it was taken back.
type Answer = Arc<OnceLock<Option<Fault>>>;

#[derive(Default)]
struct State {
    allowed: BTreeSet<String>,
    asked: BTreeMap<String, Answer>,
    /// The user's last word was a no (module doc).
    is_refused: bool,
}

/// The places of one add-on (module doc), each a text only `http` reads.
#[derive(Default)]
pub(crate) struct Places {
    state: Mutex<State>,
    /// Told when a question is over, and when somebody who waits is not wanted any more.
    changed: Condvar,
}

impl Places {
    pub(crate) fn of(allowed: BTreeSet<String>) -> Self {
        let state = State { allowed, ..State::default() };
        Self { state: Mutex::new(state), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `work` may send to `place`: `ask` asks the user when nobody did yet.
    /// `is_waited_for`: a click is behind it.
    pub(crate) fn may_go(
        self: &Arc<Self>,
        place: &str,
        (work, is_waited_for): (&Work, bool),
        ask: impl FnOnce() -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        let mut state = self.lock();
        let answer = loop {
            if state.allowed.contains(place) {
                return Ok(());
            }
            let Some(answer) = state.asked.get(place).cloned() else {
                if state.is_refused && !is_waited_for {
                    let text = "The user said no before, and only a click asks them again";
                    return Err(fault(FaultKind::Declined, text));
                }
                let answer = Answer::default();
                state.asked.insert(place.to_owned(), Arc::clone(&answer));
                break answer;
            };
            drop(state);
            let own = Arc::clone(self);
            work.on_cancel(move || {
                // Under the lock, so it is not said between a waiter's look and its wait.
                let _state = own.lock();
                own.changed.notify_all();
            });
            let is_open = |_: &mut State| answer.get().is_none() && !work.is_cancelled();
            let waited = self.changed.wait_while(self.lock(), is_open);
            state = waited.unwrap_or_else(PoisonError::into_inner);
            work.check()?;
            if let Some(Some(no)) = answer.get() {
                return Err(no.clone());
            }
        };
        drop(state);
        let said = ask();
        let mut state = self.lock();
        state.asked.remove(place);
        // Taken back is no answer: the next one asks again.
        let no = said.as_ref().err().filter(|_| !work.is_cancelled()).cloned();
        if said.is_ok() {
            state.allowed.insert(place.to_owned());
            state.is_refused = false;
        } else if no.as_ref().is_some_and(|no| no.kind == FaultKind::Declined) {
            state.is_refused = true;
        }
        answer.get_or_init(|| no);
        drop(state);
        self.changed.notify_all();
        said
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::thread;

    use backspin_contract::message::Ticket;

    use super::*;
    use crate::library::Library;
    use crate::work::{Cancel, Key};

    fn work(ticket: u64) -> (Work, Arc<Cancel>) {
        let (events, _) = channel();
        let cancel = Arc::new(Cancel::default());
        let key = Key { addon: "own".into(), run: 1, ticket: Ticket(ticket) };
        (Work::new(key, Arc::clone(&cancel), events, Library::default()), cancel)
    }

    /// Asks once and waits for what the test says; `asked` hears that it did.
    fn asks(
        places: &Arc<Places>,
        work: &Work,
        asked: &std::sync::mpsc::Sender<u64>,
        (number, answer): (u64, &Receiver<Result<(), Fault>>),
    ) -> Result<(), Fault> {
        places.may_go("a.net#1", (work, true), || {
            asked.send(number).unwrap();
            answer.recv().unwrap()
        })
    }

    #[test]
    fn whoever_sends_to_the_same_place_meanwhile_takes_the_same_answer() {
        let no = || Err(fault(FaultKind::Declined, "no"));
        for is_yes in [true, false] {
            let places = Arc::new(Places::default());
            let (asked, hears) = channel();
            let (say, answer) = channel();
            // After a no whoever comes later asks for themselves, with a click.
            let asks_again = || {
                assert!(!is_yes, "asked again");
                no()
            };
            let said = thread::scope(|scope| {
                let (places, asked) = (&places, &asked);
                let first = scope.spawn(move || asks(places, &work(1).0, asked, (1, &answer)));
                assert_eq!(hears.recv().unwrap(), 1);
                let others: Vec<_> = (2..5)
                    .map(|own| {
                        scope.spawn(move || {
                            places.may_go("a.net#1", (&work(own).0, true), asks_again)
                        })
                    })
                    .collect();
                // Another place has a question of its own.
                places.may_go("a.net#2", (&work(9).0, true), || Ok(())).unwrap();
                say.send(if is_yes { Ok(()) } else { no() }).unwrap();
                let mut said = vec![first.join().unwrap()];
                said.extend(others.into_iter().map(|own| own.join().unwrap()));
                said
            });
            assert!(said.iter().all(|said| said.is_ok() == is_yes), "{said:?}");
        }
    }

    #[test]
    fn a_question_that_was_taken_back_is_asked_by_the_next_and_a_waiter_can_leave() {
        let places = Arc::new(Places::default());
        let (asked, hears) = channel();
        let ((say, answer), (say_next, next)) = (channel(), channel());
        let ((first, no_first), (second, _), (third, no_third)) = (work(1), work(2), work(3));
        thread::scope(|scope| {
            let (places, asked) = (&places, &asked);
            let first = scope.spawn(move || asks(places, &first, asked, (1, &answer)));
            assert_eq!(hears.recv().unwrap(), 1);
            let third =
                scope.spawn(move || places.may_go("a.net#1", (&third, true), || panic!("asked")));
            no_third.set();
            assert!(third.join().unwrap().is_err());
            let second = scope.spawn(move || asks(places, &second, asked, (2, &next)));
            no_first.set();
            say.send(Err(fault(FaultKind::Declined, "It was cancelled"))).unwrap();
            assert!(first.join().unwrap().is_err());
            assert_eq!(hears.recv().unwrap(), 2);
            say_next.send(Ok(())).unwrap();
            assert!(second.join().unwrap().is_ok());
        });
        assert!(places.lock().asked.is_empty());
    }

    #[test]
    fn after_a_no_nobody_is_asked_about_any_place_without_a_click_until_a_yes() {
        let places = Arc::new(Places::of(["kept.net#1".to_owned()].into()));
        let own = work(1).0;
        let by_itself = |place, answer| {
            let mut was_asked = false;
            let said = places.may_go(place, (&own, false), || {
                was_asked = true;
                answer
            });
            (was_asked, said.map_err(|no| no.kind))
        };
        let (no, away) = (FaultKind::Declined, FaultKind::Unreachable);
        assert_eq!(by_itself("a.net#1", Err(fault(away, "no window"))), (true, Err(away)));
        assert_eq!(by_itself("a.net#1", Err(fault(no, "no"))), (true, Err(no)));

        assert_eq!(by_itself("a.net#1", Ok(())), (false, Err(no)));
        assert_eq!(by_itself("b.net#1", Ok(())), (false, Err(no)), "nor about another place");
        assert_eq!(by_itself("kept.net#1", Err(fault(no, "no"))), (false, Ok(())));

        places.may_go("b.net#1", (&own, true), || Ok(())).unwrap();
        assert_eq!(by_itself("a.net#1", Ok(())), (true, Ok(())));
    }
}
