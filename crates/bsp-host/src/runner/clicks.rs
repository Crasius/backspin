//! Which click stands behind what an add-on does ([`Clicks`]). Two things hang on it, and they end
//! at different times:
//!
//! - **The window**: a question comes up where the user clicked. Every answer to something that
//!   began because of the click carries it on, however long the way is.
//! - **That the user waits** ([`Click::is_waited_for`]): a video is made although a game runs, and
//!   a page may be opened. This holds in the turn of the click, and for [`FRESH`] after it; after
//!   the answer to what began in that turn it holds for [`FRESH`] once more, since a video the
//!   user asked for takes its time. What begins later than that carries it no further, so a chain
//!   of answers without an end is not a user who waits without an end.
//! - **A pause ends the waiting** ([`Op::Sleep`]): nobody waits for what an add-on does on its own
//!   time. **An answer of the user is a new click**: they said yes, or picked a folder.

use std::collections::HashMap;

use backspin_contract::message::{Ticket, ToAddon};
use backspin_contract::op::Op;
use bsp_ipc::ClientId;
use bsp_model::time::{TimeSpan, Timestamp};

/// How long after a click, or after the answer to what it began, the user still waits. Our own
/// bound: a request or two fit in, as in a browser, which gives a click a few seconds.
const FRESH: TimeSpan = TimeSpan::from_secs(10);

/// Something the user did, as it stands behind what an add-on says in one turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Click {
    /// The window it was in.
    pub(crate) window: ClientId,
    pub(crate) number: u64,
    /// Whether the user still waits for what comes of it.
    pub(crate) is_waited_for: bool,
}

/// The click behind one turn of an add-on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turn {
    pub(crate) click: Click,
    /// Until when the user waits for what begins here.
    until: Timestamp,
    /// The user did something right before it.
    is_first: bool,
}

/// What the answer to an operation means for the click behind it.
#[derive(Clone, Copy)]
enum Answer {
    /// The user waits for it, whenever it comes.
    Awaited,
    /// The user gives it.
    OfUser,
    /// It changes nothing.
    Passed,
    /// Nobody waits any more.
    Late,
}

/// The click behind each open operation of an add-on that has one.
#[derive(Default)]
pub(crate) struct Clicks(HashMap<Ticket, (Turn, Answer)>);

impl Turn {
    /// The turn of the click itself.
    pub(crate) fn of(click: Click, now: Timestamp) -> Self {
        let click = Click { is_waited_for: true, ..click };
        Self { click, until: now + FRESH, is_first: true }
    }

    /// The turn of something the user decided nothing by: it only says in which window it was.
    pub(crate) const fn passing(click: Click, now: Timestamp) -> Self {
        let click = Click { is_waited_for: false, ..click };
        Self { click, until: now, is_first: false }
    }

    fn after(self, until: Timestamp, now: Timestamp) -> Self {
        let click = Click { is_waited_for: now < until, ..self.click };
        Self { click, until, is_first: false }
    }
}

impl Clicks {
    /// An operation begins in `turn`.
    pub(crate) fn begins(&mut self, ticket: Ticket, op: &Op, turn: Turn) {
        let answer = match op {
            Op::Sleep(_) => Answer::Late,
            Op::Confirm { .. } | Op::PickFolder { .. } | Op::AskSecret { .. } => Answer::OfUser,
            _ if turn.is_first => Answer::Awaited,
            _ => Answer::Passed,
        };
        self.0.insert(ticket, (turn, answer));
    }

    /// Nobody wants the operation any more.
    pub(crate) fn forget(&mut self, ticket: Ticket) {
        self.0.remove(&ticket);
    }

    /// The turn in which an add-on hears `message`; none for one that no click is behind.
    pub(crate) fn turn(&mut self, message: &ToAddon, now: Timestamp) -> Option<Turn> {
        match message {
            ToAddon::Done { ticket, result } => {
                let (turn, answer) = self.0.remove(ticket)?;
                Some(match answer {
                    Answer::OfUser if result.is_ok() => Turn::of(turn.click, now),
                    Answer::Awaited => turn.after(now + FRESH, now),
                    Answer::OfUser | Answer::Passed => turn.after(turn.until, now),
                    Answer::Late => turn.after(now, now),
                })
            }
            ToAddon::Progress { ticket, .. } => {
                self.0.get(ticket).map(|(turn, _)| turn.after(turn.until, now))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::Blob;
    use backspin_contract::clip::Span;
    use backspin_contract::op::{Fault, MediaOp};

    use super::*;

    const LONG: TimeSpan = TimeSpan::from_secs(600);
    /// More than half of the time a user waits.
    const SOME: TimeSpan = TimeSpan::from_secs(6);

    /// An add-on that begins one thing after the other, each in the turn of the answer before.
    struct Chain {
        clicks: Clicks,
        turn: Turn,
        now: Timestamp,
    }

    impl Chain {
        fn new() -> Self {
            let now = Timestamp::from_hns(1);
            let click = Click { window: ClientId::default(), number: 7, is_waited_for: false };
            Self { clicks: Clicks::default(), turn: Turn::of(click, now), now }
        }

        /// Whether the user waits after `op`, which took `took`.
        fn then(&mut self, op: &Op, took: TimeSpan, result: Result<Blob, Fault>) -> bool {
            let ticket = Ticket(1);
            self.clicks.begins(ticket, op, self.turn);
            self.now = self.now + took;
            self.turn = self.clicks.turn(&ToAddon::Done { ticket, result }, self.now).unwrap();
            assert_eq!(self.turn.click.number, 7, "the window is known all the way");
            self.turn.click.is_waited_for
        }
    }

    fn video() -> Op {
        Op::Media(MediaOp::GiveBack { name: String::new() })
    }

    fn sure() -> Op {
        let (title, text, yes) = (String::new(), String::new(), String::new());
        Op::Confirm { title, text, yes, is_danger: false }
    }

    #[test]
    fn the_user_waits_for_what_the_click_began_and_not_for_a_chain_without_an_end() {
        let ok = || Ok(Blob::default());
        let mut own = Chain::new();
        assert!(own.then(&video(), LONG, ok()), "a video they asked for takes its time");
        assert!(own.then(&video(), SOME, ok()), "what comes right after it");
        assert!(!own.then(&video(), SOME, ok()), "and no further");
        assert!(!own.then(&video(), TimeSpan::ZERO, ok()));
    }

    #[test]
    fn nobody_waits_for_what_a_passing_pointer_began_until_they_answer() {
        let ok = || Ok(Blob::default());
        let mut own = Chain::new();
        own.turn = Turn::passing(own.turn.click, own.now);
        assert!(!own.turn.click.is_waited_for);
        assert!(!own.then(&video(), TimeSpan::ZERO, ok()));
        assert!(own.then(&sure(), SOME, ok()), "a yes is a click");
    }

    #[test]
    fn a_pause_ends_the_waiting_and_an_answer_of_the_user_begins_it_anew() {
        let ok = || Ok(Blob::default());
        let mut own = Chain::new();
        assert!(!own.then(&Op::Sleep(Span(0)), TimeSpan::ZERO, ok()));
        assert!(!own.then(&video(), TimeSpan::ZERO, ok()));
        assert!(!own.then(&sure(), LONG, Err(Fault::default())), "nobody was there to ask");
        assert!(own.then(&sure(), LONG, ok()));
        assert!(own.then(&video(), LONG, ok()), "it is as good as a click");
    }
}
