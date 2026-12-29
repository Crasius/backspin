//! What waits for an add-on ([`Mail`]): the core puts it in, the add-on's thread takes it out one
//! at a time.
//!
//! - **What a game says goes first** ([`GAME_INTERFACE`]): it is handled before a view that waits,
//!   since the moment it tells of must reach the recorder while its clip can still be cut. Both kinds keep their own order.
//! - **What is outdated is dropped before it starts**: a view shown again replaces its question
//!   that still waits, a hidden one takes its question and its clicks along, and changes of clips
//!   that nobody has heard yet become one.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use backspin_contract::link::{About, GAME_INTERFACE};
use backspin_contract::message::{Changed, ToAddon, ViewId};

/// Something for an add-on. Its clips are filled in when it is its turn, as they are then.
#[derive(Debug)]
pub(crate) enum Letter {
    Message(ToAddon),
    /// `is_again`: only when what the view is about looks different by now.
    Show {
        view: ViewId,
        contribution: String,
        about: About,
        is_again: bool,
    },
    Run {
        contribution: String,
        about: About,
    },
}

#[derive(Default)]
struct Queue {
    feeds: VecDeque<Letter>,
    others: VecDeque<Letter>,
    is_closed: bool,
}

#[derive(Default)]
pub(crate) struct Mail {
    queue: Mutex<Queue>,
    arrived: Condvar,
}

impl Mail {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn send(&self, letter: Letter) {
        let mut queue = self.queue();
        if queue.is_closed {
            return;
        }
        match letter {
            Letter::Message(ToAddon::Call { ref interface, .. }) if interface == GAME_INTERFACE => {
                queue.feeds.push_back(letter);
            }
            Letter::Message(ToAddon::Changed(Changed::Clips(clips))) => {
                merge_clips(&mut queue.others, clips);
            }
            letter => {
                drop_outdated(&mut queue.others, &letter);
                queue.others.push_back(letter);
            }
        }
        drop(queue);
        self.arrived.notify_one();
    }

    /// The next letter; `None` once it is closed, whatever still waits.
    pub(crate) fn take(&self) -> Option<Letter> {
        let mut queue = self.queue();
        loop {
            if queue.is_closed {
                return None;
            }
            let next = queue.feeds.pop_front().or_else(|| queue.others.pop_front());
            if next.is_some() {
                return next;
            }
            queue = self.arrived.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub(crate) fn close(&self) {
        *self.queue() = Queue { is_closed: true, ..Queue::default() };
        self.arrived.notify_all();
    }
}

fn drop_outdated(waiting: &mut VecDeque<Letter>, new: &Letter) {
    match new {
        Letter::Show { view, is_again, .. } => {
            let is_same =
                |old: &Letter| matches!(old, Letter::Show { view: own, .. } if own == view);
            // A look whether it changed says nothing a question that still waits would not.
            if !is_again {
                waiting.retain(|old| !is_same(old));
            }
        }
        Letter::Message(ToAddon::Hide(view)) => waiting.retain(|old| match old {
            Letter::Show { view: own, .. } | Letter::Message(ToAddon::Act { view: own, .. }) => {
                own != view
            }
            _ => true,
        }),
        _ => {}
    }
}

/// Puts the clips to a change that waits already; an empty list means all of them.
fn merge_clips(waiting: &mut VecDeque<Letter>, clips: Vec<backspin_contract::clip::ClipId>) {
    let last = waiting.iter_mut().find_map(|letter| match letter {
        Letter::Message(ToAddon::Changed(Changed::Clips(own))) => Some(own),
        _ => None,
    });
    match last {
        Some(own) if own.is_empty() || clips.is_empty() => own.clear(),
        Some(own) => own.extend(clips),
        None => waiting.push_back(Letter::Message(ToAddon::Changed(Changed::Clips(clips)))),
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::Blob;
    use backspin_contract::clip::ClipId;
    use backspin_contract::link::GAME_ASK;
    use backspin_contract::view::Value;

    use super::*;

    fn show(view: u64, game: &str) -> Letter {
        let (contribution, about) = ("page".to_owned(), About::Game(game.to_owned()));
        Letter::Show { view: ViewId(view), contribution, about, is_again: false }
    }

    fn act(view: u64) -> Letter {
        let (revision, action, value) = (1, 0, Value::None);
        Letter::Message(ToAddon::Act { view: ViewId(view), revision, action, value })
    }

    fn heard() -> Letter {
        let (interface, method) = (GAME_INTERFACE.to_owned(), GAME_ASK.to_owned());
        Letter::Message(ToAddon::Call { call: 1, interface, method, args: Blob::default() })
    }

    fn all(mail: &Mail) -> Vec<String> {
        let mut queue = mail.queue();
        let mut all: Vec<Letter> = queue.feeds.drain(..).collect();
        all.extend(queue.others.drain(..));
        all.iter()
            .map(|letter| match letter {
                Letter::Show { view, about, .. } => format!("show {} {about:?}", view.0),
                Letter::Message(ToAddon::Act { view, .. }) => format!("act {}", view.0),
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
        assert_eq!(all(&mail), ["heard", r#"show 1 Game("dota2")"#, "hide 2"]);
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
}
