//! What waits for an add-on ([`Mail`]): the core puts it in, the add-on's thread takes it out one
//! at a time.
//!
//! - **What a game says goes first** ([`GAME_INTERFACE`]): it is handled before a view that waits,
//!   since the moment it tells of must reach the recorder while its clip can still be cut. Both
//!   kinds keep their own order.
//! - **What is outdated is dropped before it starts**: a view shown again replaces its question
//!   that still waits, a look whether one changed is there once, a hidden one takes its question
//!   along, changes of clips that nobody has heard yet become one, and of what a point has only the
//!   newest waits.
//! - **What the user did is never dropped**: it is done in its order, and only then its view goes, so
//!   who chooses something and closes the app at once has chosen it.
//! - **It has an end** ([`MOST`]): events beyond it are lost with a line in the log, and a game
//!   hears at once that nobody can read it now. Whatever else waits is one per open view,
//!   operation or click, or a clip the recorder waits for the word of ([`Telling`]), which has no
//!   more under way than it keeps itself.
//! - **The other way it has one too** ([`Mail::may_say`]): an add-on that says more than the core
//!   has read yet waits.
//! - **An add-on with nothing left to do is told to the core once** ([`Taken::Quiet`]), which may
//!   let it rest if nothing came since ([`Mail::is_quiet_since`]). One that has another reason to
//!   run is not told of until that is gone ([`Mail::stay`]): a game asks its add-on ten times a
//!   second, and the core has nothing to decide after each.
//! - **An event that waits when the add-on ends by itself goes to its next start**
//!   ([`Mail::events_left`]), so one that stops while it sets itself up misses nothing.
//! - **It can be held** ([`Mail::hold`]): the add-on takes nothing more after the turn it is in, and what
//!   comes waits, until it goes on or closes. The core hears of that once ([`Taken::Held`]).

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, GAME_INTERFACE};
use backspin_contract::message::{Changed, Ticket, ToAddon, ViewId};
use backspin_contract::view::Value;

use crate::core::Telling;
use crate::runner::clicks::Click;
use crate::runner::walls::Wall;

/// Events, or questions of games, that may wait for one add-on.
const MOST: usize = 1024;
/// Changed clips that are told one by one; more of them are the whole library.
const MOST_CLIPS: usize = 1000;
/// What an add-on said in so many turns may wait for the core.
const MOST_SAID: usize = 16;

/// Something for an add-on. Its clips are filled in when it is its turn, as they are then.
#[derive(Debug)]
pub(crate) enum Letter {
    Message(ToAddon),
    /// Something it listens to.
    Event {
        topic: String,
        data: Blob,
        /// Who said it waits until this is let go of.
        telling: Option<Arc<Telling>>,
    },
    /// `is_again`: only when what the view is about looks different by now.
    Show {
        view: ViewId,
        contribution: String,
        about: About,
        is_again: bool,
    },
    Act {
        click: Click,
        view: ViewId,
        revision: u64,
        action: u32,
        value: Value,
    },
    /// All that is given to a point now, for the operation that reads it.
    Gifts {
        ticket: Ticket,
        gifts: Blob,
    },
    /// `wall`: what the wall showed when the user picked it.
    Run {
        click: Click,
        contribution: String,
        about: About,
        wall: Arc<Wall>,
    },
}

impl Letter {
    /// The same again where it is the word of a clip that somebody waits for.
    pub(super) fn of_a_clip(&self) -> Option<Self> {
        let Self::Event { topic, data, telling: Some(telling) } = self else { return None };
        let (topic, data, telling) = (topic.clone(), data.clone(), Some(Arc::clone(telling)));
        Some(Self::Event { topic, data, telling })
    }
}

/// What the add-on's thread does next.
pub(crate) enum Taken {
    Letter(Box<Letter>),
    /// Everything up to this letter is done.
    Quiet(u64),
    /// Nothing, until it goes on ([`Mail::hold`]).
    Held,
}

/// Whether the add-on takes letters ([`Mail::hold`]).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Hold {
    #[default]
    Off,
    /// None any more, which its thread has not said yet.
    Asked,
    Known,
}

#[derive(Default)]
struct Queue {
    feeds: VecDeque<Letter>,
    others: VecDeque<Letter>,
    /// How many letters came, and whether it is to be told once all of them are done.
    came: u64,
    is_news: bool,
    stays: bool,
    /// Turns whose words the core has not read.
    said: usize,
    hold: Hold,
    is_closed: bool,
}

#[derive(Default)]
pub(crate) struct Mail {
    queue: Mutex<Queue>,
    arrived: Condvar,
    read: Condvar,
}

impl Mail {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it was taken: not once it is closed or full.
    pub(crate) fn send(&self, letter: Letter) -> bool {
        let mut queue = self.queue();
        if queue.is_closed {
            return false;
        }
        match letter {
            Letter::Message(ToAddon::Call { ref interface, .. }) if interface == GAME_INTERFACE => {
                if queue.feeds.len() >= MOST {
                    return false;
                }
                queue.feeds.push_back(letter);
            }
            Letter::Message(ToAddon::Changed(Changed::Clips(clips))) => {
                merge_clips(&mut queue.others, clips);
            }
            Letter::Event { telling: None, .. } | Letter::Message(ToAddon::Progress { .. })
                if queue.others.len() >= MOST =>
            {
                tracing::warn!("An add-on is behind; it does not hear of something.");
                return false;
            }
            letter => {
                if !drop_outdated(&mut queue.others, &letter) {
                    queue.others.push_back(letter);
                }
            }
        }
        queue.came += 1;
        queue.is_news = true;
        drop(queue);
        self.arrived.notify_one();
        true
    }

    /// The next letter; `None` once it is closed, whatever still waits.
    pub(crate) fn take(&self) -> Option<Taken> {
        let mut queue = self.queue();
        loop {
            if queue.is_closed {
                return None;
            }
            if queue.hold == Hold::Asked {
                queue.hold = Hold::Known;
                return Some(Taken::Held);
            }
            if queue.hold == Hold::Known {
                queue = self.arrived.wait(queue).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let next = queue.feeds.pop_front().or_else(|| queue.others.pop_front());
            if let Some(letter) = next {
                return Some(Taken::Letter(Box::new(letter)));
            }
            if queue.is_news && !queue.stays {
                queue.is_news = false;
                return Some(Taken::Quiet(queue.came));
            }
            queue = self.arrived.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The add-on takes nothing more after the turn it is in (module doc).
    pub(crate) fn hold(&self) {
        let mut queue = self.queue();
        if queue.hold == Hold::Off {
            queue.hold = Hold::Asked;
            drop(queue);
            self.arrived.notify_one();
        }
    }

    /// It takes what waited meanwhile.
    pub(crate) fn go_on(&self) {
        self.queue().hold = Hold::Off;
        self.arrived.notify_one();
    }

    /// Whether it stays whatever its mail says; after that it is told anew that all is done.
    pub(crate) fn stay(&self, stays: bool) {
        let mut queue = self.queue();
        let was = std::mem::replace(&mut queue.stays, stays);
        if was && !stays && !queue.is_closed {
            queue.is_news = true;
            drop(queue);
            self.arrived.notify_one();
        }
    }

    /// The events nobody has heard yet, for the next start.
    pub(crate) fn events_left(&self) -> Vec<Letter> {
        let mut queue = self.queue();
        let all = std::mem::take(&mut queue.others);
        let is_event = |letter: &Letter| matches!(letter, Letter::Event { .. });
        all.into_iter().filter(is_event).collect()
    }

    /// Whether nothing came since `letter`.
    pub(crate) fn is_quiet_since(&self, letter: u64) -> bool {
        self.queue().came == letter
    }

    /// Waits until the core has read enough of what the add-on said, and counts one more turn.
    pub(crate) fn may_say(&self) {
        let queue = self.queue();
        let is_behind = |queue: &mut Queue| queue.said >= MOST_SAID && !queue.is_closed;
        let queue = self.read.wait_while(queue, is_behind);
        queue.unwrap_or_else(PoisonError::into_inner).said += 1;
    }

    /// The core has read a turn.
    pub(crate) fn was_read(&self) {
        let mut queue = self.queue();
        queue.said = queue.said.saturating_sub(1);
        drop(queue);
        self.read.notify_one();
    }

    pub(crate) fn close(&self) {
        *self.queue() = Queue { is_closed: true, ..Queue::default() };
        self.arrived.notify_all();
        self.read.notify_all();
    }
}

/// Drops what `new` makes needless; true when it is `new` itself.
fn drop_outdated(waiting: &mut VecDeque<Letter>, new: &Letter) -> bool {
    match new {
        Letter::Show { view, is_again, .. } => {
            let is_same =
                |old: &Letter| matches!(old, Letter::Show { view: own, .. } if own == view);
            // A look whether it changed says nothing a question that still waits would not.
            if *is_again {
                return waiting.iter().any(is_same);
            }
            waiting.retain(|old| !is_same(old));
        }
        Letter::Message(ToAddon::Hide(view)) => {
            waiting.retain(|old| !matches!(old, Letter::Show { view: own, .. } if own == view));
        }
        Letter::Gifts { ticket, .. } => {
            waiting
                .retain(|old| !matches!(old, Letter::Gifts { ticket: own, .. } if own == ticket));
        }
        _ => {}
    }
    false
}

/// Puts the clips to a change that waits already; an empty list means all of them.
fn merge_clips(waiting: &mut VecDeque<Letter>, clips: Vec<ClipId>) {
    let last = waiting.iter_mut().find_map(|letter| match letter {
        Letter::Message(ToAddon::Changed(Changed::Clips(own))) => Some(own),
        _ => None,
    });
    match last {
        Some(own) if own.is_empty() || clips.is_empty() => own.clear(),
        Some(own) => {
            for clip in clips {
                if !own.contains(&clip) {
                    own.push(clip);
                }
            }
            if own.len() > MOST_CLIPS {
                own.clear();
            }
        }
        None => waiting.push_back(Letter::Message(ToAddon::Changed(Changed::Clips(clips)))),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use backspin_contract::link::GAME_ASK;

    use super::*;

    fn show(view: u64, game: &str) -> Letter {
        let (contribution, about) = ("page".to_owned(), About::Game(game.to_owned()));
        Letter::Show { view: ViewId(view), contribution, about, is_again: false }
    }

    fn act(view: u64) -> Letter {
        let (click, revision, action, value) = (Click::default(), 1, 0, Value::None);
        Letter::Act { click, view: ViewId(view), revision, action, value }
    }

    fn heard() -> Letter {
        let (interface, method) = (GAME_INTERFACE.to_owned(), GAME_ASK.to_owned());
        let args = Blob::default();
        Letter::Message(ToAddon::Call { call: 1, interface, method, args, shape: 0 })
    }

    fn all(mail: &Mail) -> Vec<String> {
        let mut queue = mail.queue();
        let mut all: Vec<Letter> = queue.feeds.drain(..).collect();
        all.extend(queue.others.drain(..));
        all.iter()
            .map(|letter| match letter {
                Letter::Show { view, about, .. } => format!("show {} {about:?}", view.0),
                Letter::Act { view, .. } => format!("act {}", view.0),
                Letter::Message(ToAddon::Hide(view)) => format!("hide {}", view.0),
                Letter::Message(ToAddon::Call { .. }) => "heard".to_owned(),
                Letter::Message(ToAddon::Changed(Changed::Clips(clips))) => {
                    format!("clips {}", clips.len())
                }
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_game_goes_first_and_what_nobody_waits_for_any_more_is_dropped() {
        let mail = Mail::default();
        mail.send(show(1, "cs2"));
        mail.send(show(2, "cs2"));
        mail.send(act(2));
        mail.send(show(1, "dota2"));
        mail.send(Letter::Message(ToAddon::Hide(ViewId(2))));
        mail.send(heard());
        assert_eq!(all(&mail), ["heard", "act 2", r#"show 1 Game("dota2")"#, "hide 2"]);
    }

    /// Regression: a choice made right before the app was closed was thrown away with its view.
    #[test]
    fn what_the_user_did_in_a_view_is_done_before_the_view_goes() {
        let mail = Mail::default();
        mail.send(act(1));
        mail.send(show(1, "cs2"));
        mail.send(act(1));
        mail.send(Letter::Message(ToAddon::Hide(ViewId(1))));
        assert_eq!(all(&mail), ["act 1", "act 1", "hide 1"]);
    }

    #[test]
    fn changes_of_clips_nobody_heard_yet_become_one_and_all_of_them_stays_all() {
        let mail = Mail::default();
        let changed =
            |ids: &[u128]| Changed::Clips(ids.iter().copied().map(ClipId).collect::<Vec<_>>());
        let send = |ids: &[u128]| mail.send(Letter::Message(ToAddon::Changed(changed(ids))));
        send(&[1]);
        send(&[2, 3]);
        assert_eq!(all(&mail), ["clips 3"]);
        send(&[1]);
        send(&[]);
        send(&[4]);
        assert_eq!(all(&mail), ["clips 0"]);
    }

    #[test]
    fn a_burst_of_changes_asks_an_open_view_once_and_names_each_clip_once() {
        let mail = Mail::default();
        let again = || {
            let (contribution, about) = ("wall".to_owned(), About::Library("cs2".to_owned()));
            Letter::Show { view: ViewId(1), contribution, about, is_again: true }
        };
        for _ in 0..500 {
            mail.send(again());
            let clips = vec![ClipId(1), ClipId(2)];
            mail.send(Letter::Message(ToAddon::Changed(Changed::Clips(clips))));
        }
        assert_eq!(all(&mail), [r#"show 1 Library("cs2")"#, "clips 2"]);
    }

    #[test]
    fn it_has_an_end_and_a_game_hears_that() {
        let mail = Mail::default();
        let event = |telling| {
            let (topic, data) = ("some/one".to_owned(), Blob::default());
            Letter::Event { topic, data, telling }
        };
        let taken = (0..2 * MOST).filter(|_| mail.send(event(None))).count();
        assert_eq!(taken, MOST);
        let (events, told) = channel();
        let saved = Telling { clip: ClipId(1), events };
        assert!(mail.send(event(Some(Arc::new(saved)))), "the recorder waits for its word");
        assert!(told.try_recv().is_err(), "nobody has heard it");
        assert!(mail.send(show(1, "cs2")), "a view is one of few");
        let taken = (0..2 * MOST).filter(|_| mail.send(heard())).count();
        assert_eq!(taken, MOST);
    }

    #[test]
    fn it_says_once_that_everything_is_done_and_whether_something_came_since() {
        let mail = Mail::default();
        mail.send(act(1));
        assert!(matches!(mail.take(), Some(Taken::Letter(_))));
        let Some(Taken::Quiet(until)) = mail.take() else { panic!("nothing waits") };
        assert!(mail.is_quiet_since(until));
        mail.send(act(1));
        assert!(!mail.is_quiet_since(until));
    }

    /// A new version is to take its place: nothing may be cut off, and nothing begin.
    #[test]
    fn while_it_is_held_nothing_is_taken_and_nothing_is_lost() {
        let mail = Mail::default();
        mail.send(act(1));
        mail.hold();
        mail.hold();
        assert!(matches!(mail.take(), Some(Taken::Held)), "before what waits");
        mail.send(act(2));
        mail.go_on();
        for view in [1, 2] {
            let Some(Taken::Letter(own)) = mail.take() else { panic!("it waited") };
            assert!(matches!(*own, Letter::Act { view: ViewId(own), .. } if own == view));
        }
        mail.hold();
        assert!(matches!(mail.take(), Some(Taken::Held)), "said anew");
        mail.close();
        assert!(mail.take().is_none());
    }

    /// A game asks its add-on ten times a second, and each of them woke the core.
    #[test]
    fn while_it_stays_nobody_is_told_that_it_is_done_and_afterwards_once() {
        let mail = Mail::default();
        mail.stay(true);
        mail.send(heard());
        assert!(matches!(mail.take(), Some(Taken::Letter(_))));
        mail.stay(true);
        mail.send(heard());
        assert!(matches!(mail.take(), Some(Taken::Letter(_))), "no word between the two");
        mail.stay(false);
        assert!(matches!(mail.take(), Some(Taken::Quiet(2))));
        mail.stay(false);
        mail.send(act(1));
        assert!(matches!(mail.take(), Some(Taken::Letter(_))), "told once");
    }
}
