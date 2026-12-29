//! The recorder's pipe, served by a test.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};

use bsp_ipc::{Command, IpcServer, Notice, NoticeSender};
use bsp_model::game::GameId;
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::TimeSpan;

use super::{OWN, lock};
use crate::pacing::Steps;

/// The recorder: it says its state when it is asked and when the test has it report.
pub struct Recorder {
    server: IpcServer,
    state: Arc<Mutex<RecorderState>>,
    /// The reports that reached a client.
    delivered: Arc<AtomicU64>,
    asked: Receiver<()>,
}

pub fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

fn status_of(state: &RecorderState) -> Notice {
    Notice::Status {
        state: state.clone(),
        stats: PipelineStats::default(),
        health: Vec::new(),
        version: "test".to_owned(),
        running: Vec::new(),
        switched_off: None,
    }
}

impl Recorder {
    /// Starts on `pipe` and says `state`; `before` reports reached the storage from the recorders
    /// before this one.
    pub fn start(pipe: &str, state: RecorderState, before: u64) -> Self {
        let state = Arc::new(Mutex::new(state));
        let delivered = Arc::new(AtomicU64::new(before));
        let sender: Arc<OnceLock<NoticeSender>> = Arc::default();
        let (held, answers, sent) =
            (Arc::clone(&state), Arc::clone(&sender), Arc::clone(&delivered));
        let (ask, asked) = mpsc::channel();
        let server = IpcServer::start(pipe, move |client, command| {
            if matches!(command, Command::QueryStatus) {
                let _test_gone = ask.send(());
                let answers = answers.wait();
                // Held until it is sent: an older word never follows a newer report.
                let held = lock(&held);
                if answers.send(client, &status_of(&held)).is_ok() {
                    sent.fetch_add(1, Ordering::SeqCst);
                }
            }
        })
        .expect(OWN);
        assert!(sender.set(server.notices().clone()).is_ok());
        Self { server, state, delivered, asked }
    }

    /// Blocks until the storage asked for the state.
    pub fn is_asked(&self) {
        self.asked.recv().expect("the storage asks the recorder");
    }

    /// How often it was asked since the last look.
    pub fn asks(&self) -> usize {
        self.asked.try_iter().count()
    }

    /// Another storage begins: what the one before it asked and heard does not count for it.
    pub fn begin_anew(&self) {
        while self.asked.try_recv().is_ok() {}
        self.delivered.store(0, Ordering::SeqCst);
    }

    /// Waits until the storage has the recorder's word.
    pub fn heard(&self, steps: &Steps) {
        self.is_asked();
        self.report();
        steps.wait_rest(self.reports());
    }

    /// Says its state to everybody.
    pub fn report(&self) {
        let clients = u64::try_from(self.server.notices().clients().len()).expect(OWN);
        let state = lock(&self.state);
        self.server.broadcast(&status_of(&state)).expect(OWN);
        self.delivered.fetch_add(clients, Ordering::SeqCst);
    }

    /// The reports that reached a client so far.
    pub fn reports(&self) -> u64 {
        self.delivered.load(Ordering::SeqCst)
    }

    /// Says `state` from now on, and says it now.
    pub fn says(&self, state: &RecorderState) {
        lock(&self.state).clone_from(state);
        self.report();
    }

    /// Reports `state` once a second of the clock, as the recorder does.
    pub fn walk(&self, steps: &Steps, state: &RecorderState, seconds: u32) {
        self.says(state);
        for _ in 0..seconds {
            steps.advance(TimeSpan::from_secs(1));
            self.report();
            steps.wait_rest(self.reports());
        }
    }
}
