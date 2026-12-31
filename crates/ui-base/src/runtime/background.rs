//! Background work on a small pool of std threads, without tokio: the UI's jobs are file reads,
//! decodes and scans, none of them async; the app makes no network call, add-ons do. Finished jobs
//! wake the UI with one repaint after their result is stored (UR-05); nothing polls in between, so
//! an idle app does no work at all. Work whose result shows nowhere wakes nobody
//! ([`Spawner::spawn_quiet`]).
//!
//! - [`Background::spawn`] returns a [`Task`] the view polls each frame it draws.
//! - [`Spawner`] starts fire-and-forget jobs from where the [`Background`] is out of reach
//!   (a texture store); [`Spawner::spawn_kept`] marks work that must end even when the app exits
//!   right after (the last write of a closing view): dropping the [`Background`] waits up to
//!   [`EXIT_WAIT`] for it.
//! - A job that panics (tests and debug builds unwind) counts out like one that ended, its task
//!   reads [`TaskPoll::Lost`], and its worker lives on.
//! - Workers run below normal priority ([`crate::platform::lower_thread_priority`]), so the UI's
//!   decodes never take a core from the game or the recorder.
//!
//! The job queue is an unbounded channel: jobs come from the user's own actions and from what is on
//! screen, so its depth is bounded by the views, and [`Background::running`] shows it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// Worker threads: two keep one decode from holding up a thumbnail behind it, and leave the
/// rest of the machine to the game. Our own number.
pub const WORKER_THREADS: usize = 2;
/// How long the app's exit waits for the kept jobs; our own budget, a write takes milliseconds.
pub const EXIT_WAIT: Duration = Duration::from_secs(2);

type Job = Box<dyn FnOnce() + Send>;

/// The worker pool. Dropping it lets the workers end after their current job.
pub struct Background {
    jobs: Sender<Job>,
    ctx: egui::Context,
    running: Arc<Count>,
    kept: Arc<Count>,
    /// The most the drop waits for the kept jobs; `None` waits until every job ended (tests).
    exit_wait: Option<Duration>,
}

impl Background {
    /// The app's pool, whose drop waits up to [`EXIT_WAIT`] for the kept jobs.
    pub fn new(ctx: egui::Context) -> Self {
        Self::with_exit_wait(ctx, Some(EXIT_WAIT))
    }

    /// A pool whose drop waits up to `exit_wait` for the kept jobs. With `None` it waits until every job
    /// ended, as a test does whose files the jobs have.
    pub fn with_exit_wait(ctx: egui::Context, exit_wait: Option<Duration>) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let queue = Arc::new(Mutex::new(queue));
        for index in 0..WORKER_THREADS {
            let queue = queue.clone();
            // Without a worker the jobs wait in the queue; the views show their loading state.
            let _no_worker_then_jobs_wait = std::thread::Builder::new()
                .name(format!("ui-worker-{index}"))
                .spawn(move || work(&queue));
        }
        Self { jobs, ctx, running: Arc::default(), kept: Arc::default(), exit_wait }
    }

    /// Runs `job` on a worker; its result arrives through the returned [`Task`].
    pub fn spawn<T, F>(&self, job: F) -> Task<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.spawner().spawn(move || {
            // Fails only when the task's owner (a view that closed) dropped its receiver; then
            // nobody waits for the value any more.
            let _owner_gone = sender.try_send(job());
        });
        Task { receiver }
    }

    /// For jobs that report progress and wake the UI before they finish.
    pub fn ctx(&self) -> egui::Context {
        self.ctx.clone()
    }

    /// Starts jobs from where the [`Background`] is out of reach.
    pub fn spawner(&self) -> Spawner {
        Spawner {
            jobs: self.jobs.clone(),
            ctx: self.ctx.clone(),
            running: self.running.clone(),
            kept: self.kept.clone(),
        }
    }

    /// Jobs started and not finished yet, queued ones included.
    pub fn running(&self) -> usize {
        self.running.get()
    }

    /// Blocks until every job counted out ([`Self::running`] is 0): the last one's guard wakes
    /// it. It has no bound, so only tests call it.
    pub fn wait_idle(&self) {
        self.running.wait_zero(None);
    }

    /// Calls `counted_out` each time a job counted out, after [`Self::running`] fell: a test
    /// that waits on the context's repaint requests sees the job's wake before its count falls,
    /// and this is the event for the count.
    #[cfg(any(test, feature = "test-support"))]
    pub fn on_count_out(&self, counted_out: impl Fn() + Send + Sync + 'static) {
        // A second call keeps the first observer: one test driver per app.
        let _first_kept = self.running.observer.set(Box::new(counted_out));
    }
}

impl Drop for Background {
    /// The app exits: the kept jobs end first, up to the pool's exit wait in all.
    fn drop(&mut self) {
        match self.exit_wait {
            Some(limit) => self.kept.wait_zero(Some(limit)),
            // A test that fails may never let go of a job.
            None if std::thread::panicking() => {}
            None => self.running.wait_zero(None),
        }
    }
}

/// Fire-and-forget access to the [`Background`]'s workers; the job reports through shared state.
#[derive(Clone)]
pub struct Spawner {
    jobs: Sender<Job>,
    ctx: egui::Context,
    running: Arc<Count>,
    kept: Arc<Count>,
}

impl Spawner {
    pub fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        self.start(Some(self.ctx.clone()), job);
    }

    /// Like [`Self::spawn`], for work whose result shows nowhere: its end wakes no frame.
    pub fn spawn_quiet(&self, job: impl FnOnce() + Send + 'static) {
        self.start(None, job);
    }

    fn start(&self, wakes: Option<egui::Context>, job: impl FnOnce() + Send + 'static) {
        let running = Running::start(&self.running, wakes);
        let job: Job = Box::new(move || {
            let _counted_out_and_woken_when_dropped = running;
            job();
        });
        // Fails only once every worker is gone (the app exits); the job is dropped with its
        // guard, which counts it out.
        let _app_exiting = self.jobs.send(job);
    }

    /// For a thread of its own that wakes the UI ([`Background::ctx`]).
    pub fn ctx(&self) -> egui::Context {
        self.ctx.clone()
    }

    /// Like [`Self::spawn`], for work that must end even when the app exits right after.
    pub fn spawn_kept(&self, job: impl FnOnce() + Send + 'static) {
        let kept = Kept::start(&self.kept);
        self.spawn(move || {
            let _ends_the_exit_wait_when_dropped = kept;
            job();
        });
    }
}

/// One worker: takes jobs until the [`Background`] is gone. A job that panics ends here; the
/// worker takes the next one.
fn work(queue: &Mutex<Receiver<Job>>) {
    crate::platform::lower_thread_priority();
    loop {
        let job = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(job) = job else {
            return;
        };
        // The panic was reported by the hook; the job's guards counted it out while unwinding.
        let _panicked = catch_unwind(AssertUnwindSafe(job));
    }
}

/// A count that can be waited on to reach zero.
#[derive(Default)]
struct Count {
    value: Mutex<usize>,
    changed: Condvar,
    /// A test's driver, told after each fall ([`Background::on_count_out`]).
    #[cfg(any(test, feature = "test-support"))]
    observer: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Count {
    fn get(&self) -> usize {
        *self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self) {
        *self.value.lock().unwrap_or_else(PoisonError::into_inner) += 1;
    }

    fn sub(&self) {
        let mut value = self.value.lock().unwrap_or_else(PoisonError::into_inner);
        *value = value.saturating_sub(1);
        self.changed.notify_all();
        drop(value);
        #[cfg(any(test, feature = "test-support"))]
        if let Some(observer) = self.observer.get() {
            observer();
        }
    }

    /// Blocks until the count is zero, at most `limit`; [`Self::sub`] wakes it.
    fn wait_zero(&self, limit: Option<Duration>) {
        let value = self.value.lock().unwrap_or_else(PoisonError::into_inner);
        let runs = |value: &mut usize| *value > 0;
        match limit {
            // Past the limit the app exits with the job still running.
            Some(limit) => drop(self.changed.wait_timeout_while(value, limit, runs)),
            None => drop(self.changed.wait_while(value, runs)),
        }
    }
}

/// One job in [`Background::running`]. Wakes the UI once and counts the job out when dropped,
/// after the job stored its result (UR-05), also when the job panicked. The wake comes first:
/// once the count says that nothing runs, no wake is still on its way, so whoever waited for the
/// workers finds every repaint already asked for.
struct Running {
    count: Arc<Count>,
    /// The UI to wake; none for a quiet job.
    wakes: Option<egui::Context>,
}

impl Running {
    fn start(count: &Arc<Count>, wakes: Option<egui::Context>) -> Self {
        count.add();
        Self { count: count.clone(), wakes }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(ctx) = &self.wakes {
            ctx.request_repaint();
        }
        self.count.sub();
    }
}

/// One kept job not ended yet; ends the exit wait for it when dropped, also after a panic.
struct Kept(Arc<Count>);

impl Kept {
    fn start(count: &Arc<Count>) -> Self {
        count.add();
        Self(count.clone())
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.0.sub();
    }
}

/// The result of one [`Background::spawn`] job.
pub struct Task<T> {
    receiver: Receiver<T>,
}

pub enum TaskPoll<T> {
    Pending,
    Done(T),
    /// The job panicked or was dropped.
    Lost,
}

impl<T> Task<T> {
    pub fn poll(&mut self) -> TaskPoll<T> {
        match self.receiver.try_recv() {
            Ok(value) => TaskPoll::Done(value),
            Err(TryRecvError::Empty) => TaskPoll::Pending,
            Err(TryRecvError::Disconnected) => TaskPoll::Lost,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, OnceLock};

    use super::{Background, TaskPoll};

    #[test]
    fn a_result_is_stored_before_the_ui_is_woken() {
        let ctx = egui::Context::default();
        let (woken, wakes) = mpsc::channel::<()>();
        ctx.set_request_repaint_callback(move |_| {
            // The test reads the wake below; a closed test only drops it.
            let _test_ended = woken.send(());
        });
        let background = Background::new(ctx);
        let mut task = background.spawn(|| 41 + 1);
        wakes.recv().expect("the job woke the UI");
        assert!(matches!(task.poll(), TaskPoll::Done(42)), "the woken frame finds the result");
    }

    /// Regression: the job counted out before it woke the UI. A walkthrough that waited for the
    /// workers saw none run, drew its last frames and went on, and the wake arrived after them:
    /// "an idle window asks for no frame" then found a repaint asked for.
    #[test]
    fn a_job_wakes_the_ui_before_it_counts_out() {
        let ctx = egui::Context::default();
        let count: Arc<OnceLock<Arc<super::Count>>> = Arc::default();
        let (woken, wakes) = mpsc::channel::<usize>();
        let counted = count.clone();
        ctx.set_request_repaint_callback(move |_| {
            if let Some(count) = counted.get() {
                // The test reads the wake below; a closed test only drops it.
                let _test_ended = woken.send(count.get());
            }
        });
        let background = Background::new(ctx);
        assert!(count.set(background.running.clone()).is_ok());
        background.spawner().spawn(|| {});
        let running = wakes.recv().expect("the job woke the UI");
        assert_eq!(running, 1, "the job still counts while it wakes the UI");
        background.wait_idle();
    }

    #[test]
    fn a_panicking_job_counts_out_and_its_worker_lives_on() {
        let background = Background::new(egui::Context::default());
        let mut lost = background.spawn::<(), _>(|| panic!("the job fails"));
        background.spawner().spawn_kept(|| panic!("the job fails"));
        background.wait_idle();
        assert!(matches!(lost.poll(), TaskPoll::Lost), "the user sees the task lost");
        let mut after = background.spawn(|| "still working");
        background.wait_idle();
        assert!(matches!(after.poll(), TaskPoll::Done("still working")));
    }

    /// The app's pool waits for a kept job. Regression: a test's pool did not wait for the others, whose
    /// files then kept the test's folder.
    #[test]
    fn dropping_the_pool_waits_for_a_kept_job_and_in_a_test_for_every_job() {
        let long = Some(super::Duration::MAX);
        for (exit_wait, is_kept) in [(long, true), (None, true), (None, false)] {
            let background = Background::with_exit_wait(egui::Context::default(), exit_wait);
            let (release, released) = mpsc::channel::<()>();
            let ended = Arc::new(AtomicBool::new(false));
            let done = ended.clone();
            let job = move || {
                // The test's thread releases the job; whether before or after the drop started is
                // the scheduler's, and the drop must wait either way.
                let _released = released.recv();
                done.store(true, Ordering::SeqCst);
            };
            let spawner = background.spawner();
            if is_kept {
                spawner.spawn_kept(job);
            } else {
                spawner.spawn(job);
            }
            let unblock = std::thread::spawn(move || {
                let _job_gone = release.send(());
            });
            drop(background);
            assert!(ended.load(Ordering::SeqCst), "the job ended before the drop returned");
            unblock.join().expect("the releasing thread ends");
        }
    }
}
