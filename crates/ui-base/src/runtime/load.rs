//! The asynchronous values a view shows: [`Load`] for a value loaded once, [`Live`] for one that
//! stays on screen while a newer copy loads (stale-while-revalidate) and that may stream values on
//! the way to its result.
//!
//! Errors arrive as the plain sentence the job made of them (UW-03: the job maps a locked file
//! or a missing codec to words before it returns), never as an internal code.

use std::fmt::Display;
use std::sync::mpsc::{self, Receiver, Sender};

use super::background::{Background, Task, TaskPoll};

/// What a view says when a job ended without a result (it panicked).
pub const LOST: &str = "The background work stopped unexpectedly.";

/// The state of one value loaded once.
#[derive(Default)]
pub enum Load<T> {
    #[default]
    Idle,
    Loading(Task<Result<T, String>>),
    Ready(T),
    Failed(String),
}

impl<T: Send + 'static> Load<T> {
    pub fn start<E, F>(&mut self, background: &Background, job: F)
    where
        E: Display,
        F: FnOnce() -> Result<T, E> + Send + 'static,
    {
        *self = Self::Loading(background.spawn(move || job().map_err(|error| error.to_string())));
    }

    /// Moves a finished job into `Ready` or `Failed`. True when the state changed this frame.
    pub fn poll(&mut self) -> bool {
        let Self::Loading(task) = self else {
            return false;
        };
        let next = match task.poll() {
            TaskPoll::Pending => return false,
            TaskPoll::Done(Ok(value)) => Self::Ready(value),
            TaskPoll::Done(Err(error)) => Self::Failed(error),
            TaskPoll::Lost => Self::Failed(LOST.to_owned()),
        };
        *self = next;
        true
    }
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }

    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(message) => Some(message),
            _ => None,
        }
    }
}

/// A value that stays on screen while a newer copy loads. Views show skeletons only before the
/// first value arrived (or was seeded from disk, US-04); later loads swap the new value in once
/// it is there. A load started with [`Self::start_streaming`] also hands over values on the way
/// to its result: each replaces the shown one while the load still runs (US-06).
pub struct Live<T> {
    current: Option<T>,
    next: Load<T>,
    partial: Option<Receiver<T>>,
    error: Option<String>,
    /// Grows with every value that arrived, so watchers can tell a fresh value from the old one.
    version: u64,
}

impl<T> Default for Live<T> {
    fn default() -> Self {
        Self { current: None, next: Load::Idle, partial: None, error: None, version: 0 }
    }
}

impl<T: Send + 'static> Live<T> {
    pub fn start<E, F>(&mut self, background: &Background, job: F)
    where
        E: Display,
        F: FnOnce() -> Result<T, E> + Send + 'static,
    {
        self.partial = None;
        self.next.start(background, job);
    }

    /// [`Self::start`] for a load that hands over values on the way through its [`Publisher`].
    pub fn start_streaming<E, F>(&mut self, background: &Background, job: F)
    where
        E: Display,
        F: FnOnce(&Publisher<T>) -> Result<T, E> + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let publisher = Publisher { sender, ctx: background.ctx() };
        self.next.start(background, move || job(&publisher));
        self.partial = Some(receiver);
    }

    /// True when a new value arrived this frame: the result, or the latest one on the way.
    pub fn poll(&mut self) -> bool {
        if !self.next.poll() {
            return self.poll_partial();
        }
        self.partial = None;
        match std::mem::take(&mut self.next) {
            Load::Ready(value) => {
                self.set(value);
                true
            }
            Load::Failed(message) => {
                self.error = Some(message);
                false
            }
            Load::Idle | Load::Loading(_) => false,
        }
    }

    fn poll_partial(&mut self) -> bool {
        let Some(receiver) = &self.partial else {
            return false;
        };
        let Some(value) = receiver.try_iter().last() else {
            return false;
        };
        self.set(value);
        true
    }
}

/// Hands a running load's values on the way to its result to its [`Live`], each with one
/// repaint after it is stored (UR-05).
pub struct Publisher<T> {
    sender: Sender<T>,
    ctx: egui::Context,
}

impl<T> Publisher<T> {
    pub fn publish(&self, value: T) {
        // Fails only when the Live dropped the load (another one replaced it); then nobody shows
        // the value any more.
        if self.sender.send(value).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

impl<T> Live<T> {
    /// A remembered value (from disk) shown until the first answer replaces it.
    pub fn seeded(value: Option<T>) -> Self {
        Self { current: value, ..Self::default() }
    }

    pub fn ready(&self) -> Option<&T> {
        self.current.as_ref()
    }

    /// The failure to show in place of the value; `None` while a value is on screen.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref().filter(|_| self.current.is_none())
    }

    /// A refresh failed while the older value stayed on screen.
    pub fn refresh_error(&self) -> Option<&str> {
        self.error.as_deref().filter(|_| self.current.is_some())
    }

    pub fn is_loading(&self) -> bool {
        self.next.is_loading()
    }

    /// A newer copy loads behind the value on screen.
    pub fn is_refreshing(&self) -> bool {
        self.current.is_some() && self.next.is_loading()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Drops the value, the load and the error. The version stays: versions only grow, so a
    /// watcher that saw one before the clear never takes a later value for the one it saw.
    pub fn clear(&mut self) {
        *self = Self { version: self.version, ..Self::default() };
    }

    /// A value that arrived another way (the user's own write, applied at once) replaces the shown
    /// one.
    pub fn set(&mut self, value: T) {
        self.current = Some(value);
        self.error = None;
        self.version += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{Live, Load};
    use crate::runtime::Background;

    const LIMIT: Duration = Duration::from_secs(10);

    #[test]
    fn a_value_on_the_way_shows_until_the_result_replaces_it() {
        let background = Background::new(egui::Context::default());
        let (published, on_the_way) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<()>();
        let mut live = Live::default();
        live.start_streaming(&background, move |publisher| {
            publisher.publish(1);
            let _test_waits = published.send(());
            let _released_or_test_gone = released.recv_timeout(LIMIT);
            Ok::<_, String>(3)
        });
        on_the_way.recv_timeout(LIMIT).expect("the value is on its way");
        assert!(live.poll());
        assert_eq!((live.ready(), live.is_loading(), live.version()), (Some(&1), true, 1));
        release.send(()).expect("the load waits");
        assert!(background.wait_idle(LIMIT));
        assert!(live.poll());
        assert_eq!((live.ready(), live.is_loading(), live.version()), (Some(&3), false, 2));
    }

    #[test]
    fn a_failed_refresh_keeps_the_value_and_says_why() {
        let background = Background::new(egui::Context::default());
        let mut live = Live::seeded(Some(5));
        live.start(&background, || Err::<u32, _>("The clip folder is locked by another program."));
        assert!(background.wait_idle(LIMIT));
        assert!(!live.poll(), "no new value");
        assert_eq!(live.ready(), Some(&5));
        assert_eq!(live.error(), None, "the value stays on screen");
        assert_eq!(live.refresh_error(), Some("The clip folder is locked by another program."));
        let mut load = Load::<u32>::default();
        load.start(&background, || -> Result<u32, String> { panic!("the job fails") });
        assert!(background.wait_idle(LIMIT));
        assert!(load.poll());
        assert_eq!(load.error(), Some(super::LOST));
    }

    #[test]
    fn versions_keep_growing_across_a_clear() {
        let mut live = Live::default();
        live.set(1);
        live.set(2);
        live.clear();
        live.set(3);
        assert_eq!((live.ready(), live.version()), (Some(&3), 3), "the clear kept the version");
    }
}
