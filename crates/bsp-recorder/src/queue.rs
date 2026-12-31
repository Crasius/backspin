//! The control queue: every input of the control thread in one bounded queue, so one thread
//! sees hotkeys, tray clicks, app commands and pipeline events in arrival order and needs no
//! lock around the pipeline.
//!
//! Producers: the window thread (hotkeys, tray, presence and device changes), the `bsp-analog`
//! thread (its keyboards, on a change only), the `bsp-programs` thread (one list per listing), the
//! `bsp-codecs` thread (at most seven steps per test), the IPC dispatch thread (app commands,
//! stamped by [`ControlQueue::ipc_forwarder`], but for which app has a line to an add-on host: a
//! queue that may drop is no place for who comes and goes), the thread of the line to that host (what
//! add-ons say to the user, and once that it put packages back) and the pipeline's threads (events,
//! through [`ControlQueue::pipeline_sink`]). None of them ever waits: [`ControlQueue::push`] takes
//! the lock for one push into storage reserved up front, so a pipeline thread pays a copy, never an
//! allocation or a wait on the control thread (PL-01).
//!
//! Bound and overflow policy (our own limits, RS-ENG-03):
//! - At most [`CAPACITY`] messages; pipeline results (`ClipSaved`, `CommandFailed`,
//!   `GameRemembered`, `IntegrationsChanged`), the user's presence changes (sleep, resume,
//!   lock, unlock) and the word of add-ons that were put back may also use [`RESERVE`] more slots,
//!   so a saved clip, a newly found game, an integration list or a lock is not lost to a burst of
//!   input. The engine sends a list only when it changed, so a lost one would stay stale until the
//!   next change; Windows sends a lock once, so a lost one would leave the pipeline running behind
//!   the lock screen.
//! - What a thread of the control loop's own answers always has a place, beside all others: the loop
//!   starts none of its kind before it has the answer, so a lost one would leave the listing or the
//!   codec test running for ever. `ANSWERS` is the most of them at once.
//! - A `StatusChanged` coalesces with one already queued: the control thread reads the status
//!   fresh when it handles it, so one refresh covers every change before it.
//! - When a message finds the queue at its limit, the queued `StatusChanged` is evicted first;
//!   only when none is queued is the new message dropped. Every eviction and drop is counted
//!   ([`ControlQueue::dropped`]); the control thread logs the count, the producers do not (a
//!   pipeline thread never touches the log file).
//!
//! Not `std::sync::mpsc::sync_channel`: a channel cannot evict a queued message, and the policy
//! above needs exactly that.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use backspin_contract::link::Whose;
use bsp_ipc::{ClientId, Command, FromClient, RunningProgram};
use bsp_model::control::{AnalogKeyboard, GpuInfo, PipelineEvent, PipelineSink};
use bsp_model::game::GameId;
use bsp_model::ids::RecordingId;
use bsp_model::settings::HotkeyAction;
use bsp_model::time::{Clock, Timestamp};

use crate::control::{CodecStep, PresenceEvent};
use crate::tray::Balloon;

/// Messages queued before input is refused. Our own limit: the control thread handles a message
/// in microseconds, so 64 waiting means it is stuck.
pub const CAPACITY: usize = 64;
/// Extra slots only pipeline results may use.
pub const RESERVE: usize = 32;

/// Where a user action came from, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionSource {
    Hotkey,
    Tray,
}

/// The most answers waiting at once (module doc): the running programs, the graphics cards and the
/// seven steps of a codec test.
const ANSWERS: usize = 9;

/// One input of the control thread.
#[derive(Debug)]
pub enum ControlMsg {
    /// A command from an app; `at` is the moment it arrived at the recorder.
    Ipc {
        client: ClientId,
        command: Command,
        at: Timestamp,
    },
    /// A hotkey press or a tray menu choice; `at` is the moment of the press or click.
    Action {
        action: HotkeyAction,
        at: Timestamp,
        source: ActionSource,
    },
    /// The tray menu's recording entry: start one, or `stop` the one the menu showed.
    Record {
        stop: Option<RecordingId>,
        at: Timestamp,
    },
    /// "Don't record `<name>`" or "Record `<name>`" from the tray menu: the detected game the
    /// menu showed and the switch it sets (`crate::tray::GameSwitch`).
    SetGameRecording {
        game: GameId,
        record: bool,
    },
    /// The entry of an add-on in the tray menu.
    Added(Box<Whose>),
    /// Something an add-on says about that entry, for the user.
    Said(Balloon),
    /// The add-on host put packages back that an installation had taken out when the PC went down: they
    /// are read again.
    AddonsBack,
    /// Quit from the tray menu, a `WM_CLOSE` to the recorder's window (the shell) or the end of
    /// the Windows session.
    Quit,
    Pipeline(PipelineEvent),
    /// The actions whose binding could not be registered after the last binding change.
    HotkeysTaken(Vec<HotkeyAction>),
    /// Windows reported sleep, resume, a lock or an unlock to the recorder's window.
    Presence(PresenceEvent),
    /// Windows reported that a device was added to or removed from the system.
    DevicesChanged,
    /// The keyboards with analog keys the `bsp-analog` thread found and their states, whenever
    /// the list changed (`crate::input::analog`).
    AnalogKeyboards(Vec<AnalogKeyboard>),
    /// The programs that draw with the GPU now, from the `bsp-programs` thread's listing
    /// (`crate::control`, submodule `programs`).
    RunningPrograms(Vec<RunningProgram>),
    /// The graphics cards, from the `bsp-cards` thread's listing (`crate::control`, submodule
    /// `cards`).
    Gpus(Vec<GpuInfo>),
    /// A step of the codec test, from its `bsp-codecs` thread (`crate::control`, submodule
    /// `codecs`).
    CodecTest(CodecStep),
}

impl ControlMsg {
    fn is_status_refresh(&self) -> bool {
        matches!(self, Self::Pipeline(PipelineEvent::StatusChanged))
    }

    /// May use the reserve (module doc).
    fn is_reserved(&self) -> bool {
        matches!(
            self,
            Self::Pipeline(
                PipelineEvent::ClipSaved { .. }
                    | PipelineEvent::CommandFailed { .. }
                    | PipelineEvent::GameRemembered(_)
                    | PipelineEvent::IntegrationsChanged(_)
            ) | Self::Presence(_)
                | Self::AddonsBack
        )
    }

    /// Always has a place (module doc).
    fn is_answer(&self) -> bool {
        matches!(self, Self::RunningPrograms(_) | Self::Gpus(_) | Self::CodecTest(_))
    }
}

/// The queue; clones share it.
#[derive(Clone)]
pub struct ControlQueue {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    dropped: AtomicU64,
}

struct State {
    items: VecDeque<ControlMsg>,
    /// A `StatusChanged` is in `items` (there is never more than one).
    status_queued: bool,
    /// The answers in `items`; they take no other message's place.
    answers: usize,
}

impl State {
    fn push(&mut self, msg: ControlMsg) {
        self.status_queued |= msg.is_status_refresh();
        self.answers += usize::from(msg.is_answer());
        self.items.push_back(msg);
    }

    fn evict_status_refresh(&mut self) {
        if let Some(index) = self.items.iter().position(ControlMsg::is_status_refresh) {
            self.items.remove(index);
        }
        self.status_queued = false;
    }
}

impl Default for ControlQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlQueue {
    pub fn new() -> Self {
        let items = VecDeque::with_capacity(CAPACITY + RESERVE + ANSWERS);
        let state = State { items, status_queued: false, answers: 0 };
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                ready: Condvar::new(),
                dropped: AtomicU64::new(0),
            }),
        }
    }

    /// Queues `msg` without waiting, with the policy of the module doc. `Err` gives back a
    /// message that was dropped (and counted).
    pub fn push(&self, msg: ControlMsg) -> Result<(), ControlMsg> {
        let refresh = msg.is_status_refresh();
        let limit = if msg.is_reserved() { CAPACITY + RESERVE } else { CAPACITY };
        let mut state = self.lock();
        if refresh && state.status_queued {
            return Ok(());
        }
        let queued = state.items.len() - state.answers;
        let is_full = queued >= limit && !msg.is_answer();
        let makes_room = queued == limit && state.status_queued && !refresh;
        if is_full && makes_room {
            state.evict_status_refresh();
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
        } else if is_full {
            drop(state);
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
            return Err(msg);
        }
        state.push(msg);
        drop(state);
        self.shared.ready.notify_one();
        Ok(())
    }

    /// The next message, waiting at most `timeout` (`None`: until one arrives). `None` after the
    /// timeout or a spurious wake-up; the caller loops.
    pub fn recv(&self, timeout: Option<Duration>) -> Option<ControlMsg> {
        let mut state = self.lock();
        if state.items.is_empty() {
            state = match timeout {
                None => self.shared.ready.wait(state).unwrap_or_else(PoisonError::into_inner),
                Some(timeout) => {
                    let waited = self.shared.ready.wait_timeout(state, timeout);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
        let msg = state.items.pop_front()?;
        state.answers -= usize::from(msg.is_answer());
        if msg.is_status_refresh() {
            state.status_queued = false;
        }
        Some(msg)
    }

    /// Messages evicted or dropped since the queue was made.
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// The sink the pipeline gets at start: it only pushes to this queue.
    pub fn pipeline_sink(&self) -> PipelineSink {
        let queue = self.clone();
        Box::new(move |event| {
            // A dropped event is counted by the queue and logged by the control thread; a
            // pipeline thread never logs.
            let _counted = queue.push(ControlMsg::Pipeline(event));
        })
    }

    /// The `bsp-ipc` callback: stamps each command with its arrival time and queues it.
    /// `has_host` hears at once of an app that has a line to an add-on host, and of every app that
    /// left (module doc).
    pub fn ipc_forwarder(
        &self,
        clock: Arc<dyn Clock>,
        has_host: impl Fn(ClientId, bool) + Send + 'static,
    ) -> impl FnMut(ClientId, FromClient<Command>) + Send + 'static {
        let queue = self.clone();
        move |client, heard| {
            let command = match heard {
                FromClient::Command(Command::HostRuns) => return has_host(client, true),
                FromClient::Command(command) => command,
                FromClient::Gone => return has_host(client, false),
            };
            let message = ControlMsg::Ipc { client, command, at: clock.now() };
            if let Err(dropped) = queue.push(message) {
                tracing::warn!(?dropped, "the control queue is full; an app command was dropped");
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A poisoned lock means a producer panicked mid-push; the deque itself stays valid.
        self.shared.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;

    use bsp_model::clip::ClipKind;
    use bsp_model::ids::ClipId;
    use bsp_model::time::ManualClock;

    use super::*;

    fn press(n: i64) -> ControlMsg {
        let at = Timestamp::from_hns(n);
        ControlMsg::Action { action: HotkeyAction::Bookmark, at, source: ActionSource::Hotkey }
    }

    fn saved(n: u128) -> ControlMsg {
        ControlMsg::Pipeline(PipelineEvent::ClipSaved {
            id: ClipId::from_u128(n),
            video_path: PathBuf::from(r"C:\clips\a.mp4"),
            kind: ClipKind::Manual,
        })
    }

    fn status() -> ControlMsg {
        ControlMsg::Pipeline(PipelineEvent::StatusChanged)
    }

    fn drain(queue: &ControlQueue) -> Vec<ControlMsg> {
        // A push of one thread is seen by its own next receive, so an empty queue ends the drain.
        std::iter::from_fn(|| queue.recv(Some(Duration::ZERO))).collect()
    }

    #[test]
    fn status_refreshes_coalesce_into_one_until_it_is_handled() {
        let queue = ControlQueue::new();
        queue.push(status()).unwrap();
        queue.push(press(1)).unwrap();
        queue.push(status()).unwrap();
        let first = drain(&queue);
        assert!(
            matches!(first.as_slice(), [m, ControlMsg::Action { .. }] if m.is_status_refresh())
        );
        queue.push(status()).unwrap();
        assert_eq!(drain(&queue).len(), 1, "a refresh after the handled one queues again");
        assert_eq!(queue.dropped(), 0, "coalescing loses nothing");
    }

    #[test]
    fn a_full_queue_evicts_the_status_refresh_first_then_drops_input() {
        let queue = ControlQueue::new();
        queue.push(status()).unwrap();
        for n in 1..i64::try_from(CAPACITY).unwrap() {
            queue.push(press(n)).unwrap();
        }
        queue.push(press(100)).unwrap();
        assert_eq!(queue.dropped(), 1, "the status refresh made room");
        assert!(matches!(queue.push(press(101)), Err(ControlMsg::Action { .. })));
        assert!(queue.push(status()).is_err(), "no room for a new refresh either");
        assert_eq!(queue.dropped(), 3);
        let left = drain(&queue);
        assert_eq!(left.len(), CAPACITY);
        assert!(left.iter().all(|m| !m.is_status_refresh()));
    }

    /// Regression: in a full queue the word of an app that has a line to a host was dropped, though
    /// the app says it once, and so was that it left.
    #[test]
    fn who_has_a_host_is_heard_however_full_the_queue_is() {
        let queue = ControlQueue::new();
        for n in 0..i64::try_from(CAPACITY).unwrap() {
            queue.push(press(n)).unwrap();
        }
        let (says, said) = mpsc::channel();
        let has_host = move |app, is_there| says.send((app, is_there)).unwrap();
        let mut forward = queue.ipc_forwarder(Arc::new(ManualClock::default()), has_host);
        let app = ClientId::default();
        forward(app, FromClient::Command(Command::HostRuns));
        forward(app, FromClient::Gone);
        assert_eq!(said.try_iter().collect::<Vec<_>>(), [(app, true), (app, false)]);
        assert_eq!(queue.dropped(), 0);
    }

    /// Regression: the list of the graphics cards was dropped in a full queue. The loop waited for it
    /// for ever, so no app got the cards before the recorder started again.
    #[test]
    fn an_answer_the_loop_waits_for_has_a_place_and_takes_no_others() {
        let queue = ControlQueue::new();
        let answers = || [ControlMsg::Gpus(Vec::new()), ControlMsg::RunningPrograms(Vec::new())];
        let [early, late] = answers();
        queue.push(early).unwrap();
        for n in 0..i64::try_from(CAPACITY).unwrap() {
            queue.push(press(n)).unwrap();
        }
        for n in 0..u128::try_from(RESERVE).unwrap() {
            queue.push(saved(n)).unwrap();
        }
        assert!(queue.push(press(0)).is_err() && queue.push(saved(0)).is_err(), "full");
        queue.push(late).unwrap();
        let left = drain(&queue);
        assert_eq!(left.len(), CAPACITY + RESERVE + 2);
        assert!(left.first().unwrap().is_answer() && left.last().unwrap().is_answer());
        queue.push(press(0)).unwrap();
        assert_eq!((drain(&queue).len(), queue.dropped()), (1, 2), "and none counts for good");
    }

    #[test]
    fn saved_clips_and_integration_lists_use_the_reserve_when_input_fills_the_queue() {
        let queue = ControlQueue::new();
        for n in 0..i64::try_from(CAPACITY).unwrap() {
            queue.push(press(n)).unwrap();
        }
        for n in 1..u128::try_from(RESERVE).unwrap() {
            queue.push(saved(n)).unwrap();
        }
        // The engine sends its list only on a change, so a lost one would stay stale.
        let list = ControlMsg::Pipeline(PipelineEvent::IntegrationsChanged(Vec::new()));
        queue.push(list).unwrap();
        assert_eq!(queue.dropped(), 0, "every saved clip and the list fit");
        assert!(queue.push(saved(999)).is_err(), "the reserve is bounded too");
        let left = drain(&queue);
        assert_eq!(left.len(), CAPACITY + RESERVE);
        assert!(left.iter().rev().take(RESERVE).all(ControlMsg::is_reserved));
        let newest = left.last().unwrap();
        assert!(matches!(newest, ControlMsg::Pipeline(PipelineEvent::IntegrationsChanged(_))));
    }
}
