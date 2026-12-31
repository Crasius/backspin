//! The payloads the push games post, on their way through each game's code to the control thread
//! ([`Payloads`]).
//!
//! - **The listener's sink** stamps each payload on arrival and hands it to its game's thread. It
//!   waits for the code only while nothing else waits for it, and [`VERDICT_WAIT`] at most: whether
//!   the body is a payload of its game goes back to the game as a status, and a game posts its next
//!   state only after it. A game whose code is slow or gone posts on as it would, so no change of its
//!   state is lost.
//! - **One thread per game** (`push <game>`), started by its first payload, asks the code what its
//!   payloads mean, in their order, up to [`PORTION`] at once when more than one waits. It keeps what
//!   the code has to know the next time (`bsp_integration::Memory`) for as long as the engine lives,
//!   also while the listener is down, as a game's match may go on over that.
//! - **Numbers** the game's picture showed ([`Payloads::seen`], `bsp_integration::GameAsk::Seen`)
//!   take their turn among the payloads: what was posted before them is asked about before them.
//! - **Without an answer** a payload is left out: the next one holds the game's state again, and what
//!   changed is seen in it. Numbers are left out, too: the next change tells both again.
//! - **Bound.** At most [`WAITING`] payloads of a game wait, of [`WAITING_BYTES`] in all; a payload
//!   past that is dropped, logged with the game's label.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use bsp_integration::{Game, GameAnswer, GameAsk, GameCode, Memory, Said};
use bsp_model::detect::Counts;
use bsp_model::game::GameId;
use bsp_model::time::{Clock, Timestamp};

use crate::GameCodes;
use crate::clock::SharedClock;
use crate::control::ControlMessage;
use crate::holds::{Hold, Holds};

/// The longest a game waits for its status (module doc, The listener's sink; our own number: under
/// the 0.1 s between two posts of a game, `bsp_events::gsi_config`).
const VERDICT_WAIT: Duration = Duration::from_millis(50);
/// Payloads the code is asked about at once (our own number).
const PORTION: usize = 64;
/// Payloads of one game that wait (our own number: a minute of them at ten a second and room).
const WAITING: usize = 1024;
const WAITING_BYTES: usize = 16 << 20;

/// The push games' threads (module doc); cheap to clone.
#[derive(Clone)]
pub(in crate::control) struct Payloads(Arc<Inner>);

struct Inner {
    sender: SyncSender<ControlMessage>,
    clock: SharedClock,
    codes: GameCodes,
    holds: Holds,
    games: Mutex<BTreeMap<&'static str, Desk>>,
}

/// One game's thread as the sink sees it.
struct Desk {
    to: SyncSender<Word>,
    code: Arc<dyn GameCode>,
    /// How many payloads wait and their bytes.
    waiting: Arc<(AtomicUsize, AtomicUsize)>,
}

/// What a game's thread takes, in its order.
enum Word {
    Payload(Payload),
    /// The numbers the game's picture showed.
    Seen(Counts, Hold),
}

struct Payload {
    body: String,
    hold: Hold,
    /// Who waits to hear whether it is a payload of the game.
    verdict: Option<Sender<bool>>,
}

impl Payloads {
    pub(in crate::control) fn new(
        sender: SyncSender<ControlMessage>,
        clock: SharedClock,
        codes: GameCodes,
        holds: Holds,
    ) -> Self {
        Self(Arc::new(Inner { sender, clock, codes, holds, games: Mutex::default() }))
    }

    /// The listener's sink (module doc).
    pub(in crate::control) fn sink(&self) -> impl FnMut(&'static Game, &str) -> bool + use<> {
        let own = self.clone();
        move |game, body| own.take(game, body)
    }

    /// A payload of `game`; false when it is none, as far as that is known.
    fn take(&self, game: &'static Game, body: &str) -> bool {
        let hold = self.0.holds.hold(&game.game_id(), self.0.clock.now());
        let answered = {
            let mut games = self.0.games.lock().unwrap_or_else(PoisonError::into_inner);
            let desk = match games.entry(game.id) {
                std::collections::btree_map::Entry::Occupied(own) => own.into_mut(),
                std::collections::btree_map::Entry::Vacant(place) => match self.open(game) {
                    Ok(desk) => place.insert(desk),
                    Err(error) => {
                        tracing::warn!("{}: no thread: {error}", crate::gsi::label(game));
                        return true;
                    }
                },
            };
            let (count, bytes) = &*desk.waiting;
            let (verdict, answered) = mpsc::channel();
            let verdict = (count.load(Ordering::SeqCst) == 0).then_some(verdict);
            let has_room = bytes.load(Ordering::SeqCst) + body.len() <= WAITING_BYTES;
            count.fetch_add(1, Ordering::SeqCst);
            bytes.fetch_add(body.len(), Ordering::SeqCst);
            let payload = Payload { body: body.to_owned(), hold, verdict };
            if !has_room || desk.to.try_send(Word::Payload(payload)).is_err() {
                count.fetch_sub(1, Ordering::SeqCst);
                bytes.fetch_sub(body.len(), Ordering::SeqCst);
                let label = crate::gsi::label(game);
                tracing::warn!("the game's code is behind; a payload was dropped: {label}");
                return true;
            }
            answered
        };
        // An error is that nobody was asked for it, or that it is not known in time.
        answered.recv_timeout(VERDICT_WAIT).unwrap_or(true)
    }

    /// The numbers the picture of `game` showed, for its code; nothing for a game that has not
    /// posted yet, whose code cannot have asked for them.
    pub(in crate::control) fn seen(&self, game: &GameId, counts: Counts) {
        let games = self.0.games.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(desk) = games.get(game.as_str()) else { return };
        let hold = self.0.holds.hold(game, self.0.clock.now());
        if desk.to.try_send(Word::Seen(counts, hold)).is_err() {
            tracing::warn!(
                "{}: its code is behind; numbers were dropped",
                crate::gsi::label_of(game)
            );
        }
    }

    fn open(&self, game: &'static Game) -> std::io::Result<Desk> {
        let (to, words) = mpsc::sync_channel(WAITING);
        let code = (self.0.codes)(game);
        let waiting = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let reader = Reader {
            game,
            code: Arc::clone(&code),
            sender: self.0.sender.clone(),
            waiting: Arc::clone(&waiting),
            memory: Memory::default(),
        };
        let name = format!("push {}", game.id);
        thread::Builder::new().name(name).spawn(move || reader.run(&words))?;
        Ok(Desk { to, code, waiting })
    }

    /// Ends every thread: none waits for an answer any more.
    pub(in crate::control) fn stop(&self) {
        let games =
            std::mem::take(&mut *self.0.games.lock().unwrap_or_else(PoisonError::into_inner));
        for desk in games.into_values() {
            desk.code.stop();
        }
    }
}

/// One game's thread.
struct Reader {
    game: &'static Game,
    code: Arc<dyn GameCode>,
    sender: SyncSender<ControlMessage>,
    waiting: Arc<(AtomicUsize, AtomicUsize)>,
    memory: Memory,
}

impl Reader {
    fn run(mut self, words: &Receiver<Word>) {
        let mut next = None;
        while let Some(word) = next.take().or_else(|| words.recv().ok()) {
            let is_open = match word {
                Word::Seen(counts, hold) => self.see(counts, hold),
                Word::Payload(first) => {
                    let mut portion = vec![first];
                    while portion.len() < PORTION && next.is_none() {
                        match words.try_recv() {
                            Ok(Word::Payload(payload)) => portion.push(payload),
                            Ok(seen) => next = Some(seen),
                            Err(_) => break,
                        }
                    }
                    let count = portion.len();
                    let bytes: usize = portion.iter().map(|own| own.body.len()).sum();
                    let is_open = self.read(portion);
                    self.waiting.0.fetch_sub(count, Ordering::SeqCst);
                    self.waiting.1.fetch_sub(bytes, Ordering::SeqCst);
                    is_open
                }
            };
            if !is_open {
                return;
            }
        }
    }

    /// Asks what `counts` mean. False when the engine is gone.
    fn see(&mut self, counts: Counts, hold: Hold) -> bool {
        let ask = GameAsk::Seen { counts, memory: self.memory.clone() };
        let GameAnswer::Pushed(said, memory) = self.code.ask(ask) else { return true };
        self.memory = memory;
        said.into_iter().flatten().next().is_none_or(|said| self.send(said, hold))
    }

    /// What was said goes to the control thread. False when the engine is gone.
    fn send(&self, said: Said, hold: Hold) -> bool {
        let said = ControlMessage::Gsi(self.game.game_id(), Box::new(said), hold.at());
        self.sender.send(ControlMessage::Late(Box::new(said), hold)).is_ok()
    }

    /// Asks about `portion`; when the code ends on it, about each alone, up to the second in a row
    /// that has no answer. False when the engine is gone.
    fn read(&mut self, portion: Vec<Payload>) -> bool {
        if let Some(said) = self.ask(&portion) {
            return self.tell(portion, said);
        }
        if portion.len() < 2 {
            return true;
        }
        let mut lost = 0;
        for payload in portion {
            let one = vec![payload];
            let Some(said) = self.ask(&one) else {
                lost += 1;
                if lost == 2 {
                    break;
                }
                continue;
            };
            lost = 0;
            if !self.tell(one, said) {
                return false;
            }
        }
        true
    }

    fn ask(&mut self, portion: &[Payload]) -> Option<Vec<Option<Said>>> {
        let bodies: Vec<(String, Timestamp)> =
            portion.iter().map(|own| (own.body.clone(), own.hold.at())).collect();
        let ask = GameAsk::Push { bodies, memory: self.memory.clone() };
        let GameAnswer::Pushed(said, memory) = self.code.ask(ask) else { return None };
        self.memory = memory;
        Some(said)
    }

    /// What was said of each payload of `portion` goes to the control thread.
    fn tell(&self, portion: Vec<Payload>, said: Vec<Option<Said>>) -> bool {
        for (Payload { hold, verdict, .. }, said) in portion.into_iter().zip(said) {
            if let Some(verdict) = verdict {
                // The game has its status already.
                let _in_time = verdict.send(said.is_some());
            }
            if said.is_some_and(|said| !self.send(said, hold)) {
                return false;
            }
        }
        true
    }
}
