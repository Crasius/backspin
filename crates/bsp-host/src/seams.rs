//! Where the parts of the host that know videos, the recorder and games are put in.
//!
//! The host checks the permission, gives the work a thread and takes the answer; a part does the
//! work and knows nothing of tickets, add-ons that stop, or the pipe.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use backspin_contract::Blob;
use backspin_contract::message::{Fed, GameRun};
use backspin_contract::op::{Fault, FaultKind, MediaOp, RecorderOp};
use backspin_contract::package::Package;
use bsp_store::AppPaths;

use crate::core::Event;
use crate::library::{Librarian, Library, fault};
use crate::pictures::Pictures;
use crate::work::Work;

/// What the host is put together from; the default has none of the parts.
pub struct Seams {
    pub media: Box<dyn MediaWork>,
    pub recorder: Box<dyn RecorderWork>,
    pub sources: Box<dyn Sources>,
}

impl Default for Seams {
    fn default() -> Self {
        Self {
            media: Box::new(NoMedia),
            recorder: Box::new(NoRecorder),
            sources: Box::new(NoGames),
        }
    }
}

/// Work on pictures, sound and videos.
pub trait MediaWork: Send + Sync {
    /// Called once, before anything else. A clip that was made comes into the library with
    /// [`Librarian::made`].
    fn begin(&mut self, _: AppPaths, _: Library, _: Librarian, _: Pictures) {}

    /// Does `op` and answers with what is written at it, encoded ([`answer`]). It runs on a thread
    /// of its own and may take as long as it needs, as long as it looks at
    /// [`Work::is_cancelled`] or tears itself down in [`Work::on_cancel`].
    fn run(&self, op: MediaOp, work: &Work) -> Result<Blob, Fault>;

    /// The file behind the `Media::Temp(name)` that [`MediaWork::run`] gave the add-on `addon`, to
    /// send it.
    fn temp_file(&self, addon: &str, name: &str) -> Option<PathBuf>;

    /// The add-on stopped: its temporary files go.
    fn forget(&self, addon: &str);
}

/// What an add-on may ask of the recorder.
pub trait RecorderWork: Send + Sync {
    /// What one step of an add-on said, in its order: moments, facts that hold from now on and
    /// bookmarks belong together and are given on as one. It runs on the host's own thread and
    /// never waits.
    fn step(&self, addon: &str, ops: Vec<RecorderOp>);

    /// Saves a clip or holds a recording, on a thread of its own. A recording is a lease named
    /// [`Work::name`]: it says `true` as progress once it runs and lasts until
    /// [`Work::await_cancel`] returns or it ends by itself.
    fn run(&self, op: RecorderOp, work: &Work) -> Result<Blob, Fault>;

    /// The add-on stopped: nothing it said holds any more.
    fn forget(&self, addon: &str);
}

/// The sources of the games' data: a listener, a file that grows, an address that is asked.
pub trait Sources: Send {
    /// The packages that bring a game and are switched on, at the start and whenever that changed.
    /// What a source delivers goes to `feed`.
    fn follow(&mut self, packages: &[Package], feed: &Feed);
}

/// Where the sources put what they hear; cheap to clone into their threads.
#[derive(Clone)]
pub struct Feed(pub(crate) Sender<Event>);

impl Feed {
    /// Something for the add-on `addon`, which is started for it if it does not run. It goes
    /// before everything else that waits for the add-on.
    pub fn fed(&self, addon: &str, fed: Fed) {
        self.send(Event::Fed { addon: addon.to_owned(), fed });
    }

    /// The game that runs, or that none does any more.
    pub fn game(&self, run: Option<GameRun>) {
        self.send(Event::Game(run));
    }

    /// The recorder wrote a clip; its sidecar stands beside `video`.
    pub fn clip_saved(&self, video: PathBuf) {
        self.send(Event::Saved(video));
    }

    fn send(&self, event: Event) {
        // It fails only when the host ends.
        let _ending = self.0.send(event);
    }
}

/// An answer of a [`MediaWork`] or a [`RecorderWork`].
pub fn answer<T: serde::Serialize>(value: &T) -> Blob {
    Blob(backspin_contract::encode(value))
}

struct NoMedia;

impl MediaWork for NoMedia {
    fn run(&self, _: MediaOp, _: &Work) -> Result<Blob, Fault> {
        Err(fault(FaultKind::Failed, "This Backspin makes no videos for add-ons"))
    }
    fn temp_file(&self, _: &str, _: &str) -> Option<PathBuf> {
        None
    }
    fn forget(&self, _: &str) {}
}

struct NoRecorder;

impl RecorderWork for NoRecorder {
    fn step(&self, _: &str, _: Vec<RecorderOp>) {}
    fn run(&self, _: RecorderOp, _: &Work) -> Result<Blob, Fault> {
        Err(fault(FaultKind::Unreachable, "The recorder does not answer"))
    }
    fn forget(&self, _: &str) {}
}

struct NoGames;

impl Sources for NoGames {
    fn follow(&mut self, _: &[Package], _: &Feed) {}
}
