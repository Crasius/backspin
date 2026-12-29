//! Where an add-on may send what is the user's: their clips, and whatever it says once it knows
//! their voice or their keys ([`Places`]).
//!
//! The user says yes to a place once, and one question about it is open at a time: whoever wants to
//! send there meanwhile waits for the answer and takes it, a no as well.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

use backspin_contract::op::Fault;

use crate::work::Work;

/// How a question came out: the fault of a no; nothing after a yes, or when it was taken back.
type Answer = Arc<OnceLock<Option<Fault>>>;

#[derive(Default)]
struct State {
    allowed: BTreeSet<String>,
    asked: BTreeMap<String, Answer>,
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
        let state = State { allowed, asked: BTreeMap::new() };
        Self { state: Mutex::new(state), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `work` may send to `place`: `ask` asks the user when nobody did yet.
    pub(crate) fn may_go(
        self: &Arc<Self>,
        place: &str,
        work: &Work,
        ask: impl FnOnce() -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        let mut state = self.lock();
        let answer = loop {
            if state.allowed.contains(place) {
                return Ok(());
            }
            let Some(answer) = state.asked.get(place).cloned() else {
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
        if said.is_ok() {
            state.allowed.insert(place.to_owned());
        }
        // Taken back is no answer: the next one asks again.
        let no = said.as_ref().err().filter(|_| !work.is_cancelled()).cloned();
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
    use backspin_contract::op::FaultKind;

    use super::*;
    use crate::library::{Library, fault};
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
        places.may_go("a.net#1", work, || {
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
            let said = thread::scope(|scope| {
                let (places, asked) = (&places, &asked);
                let first = scope.spawn(move || asks(places, &work(1).0, asked, (1, &answer)));
                assert_eq!(hears.recv().unwrap(), 1);
                let others: Vec<_> = (2..5)
                    .map(|own| {
                        scope.spawn(move || {
                            places.may_go("a.net#1", &work(own).0, || {
                                // After a no whoever comes later asks for themselves.
                                assert!(!is_yes, "asked again");
                                no()
                            })
                        })
                    })
                    .collect();
                // Another place has a question of its own.
                places.may_go("a.net#2", &work(9).0, || Ok(())).unwrap();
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
            let third = scope.spawn(move || places.may_go("a.net#1", &third, || panic!("asked")));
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
}
