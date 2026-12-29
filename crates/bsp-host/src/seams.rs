//! Where the parts of the host that make videos and move clips elsewhere are put in.
//!
//! The host checks the permission, gives the work a thread and takes the answer; a part does the
//! work and knows nothing of tickets, add-ons that stop, or the pipe.

use std::path::PathBuf;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::op::{Fault, FaultKind, MediaOp};
use bsp_store::AppPaths;

use crate::core::Storages;
use crate::library::{Librarian, Library, fault};
use crate::pictures::Pictures;
use crate::work::Work;

/// What the host is put together from; the default has none of the parts.
pub struct Seams {
    pub media: Box<dyn MediaWork>,
    /// What the add-ons that keep clips elsewhere run on; without it they keep none.
    pub storages: Option<Storages>,
}

impl Default for Seams {
    fn default() -> Self {
        Self { media: Box::new(NoMedia), storages: None }
    }
}

/// Work on pictures, sound and videos.
pub trait MediaWork: Send + Sync {
    /// Called once, before anything else. A clip that was made comes into the library with
    /// [`Librarian::made`].
    fn begin(&mut self, _: AppPaths, _: Library, _: Librarian, _: Pictures) {}

    /// Does `op` and answers with what is written at it, encoded ([`answer`]). It runs on a thread
    /// for work, no two that write a video at once, and may take as long as it needs, as long as it
    /// looks at [`Work::is_cancelled`] or tears itself down in [`Work::on_cancel`].
    fn run(&self, op: MediaOp, work: &Work) -> Result<Blob, Fault>;

    /// The file behind the `Media::Temp(name)` that [`MediaWork::run`] gave the add-on `addon`, to
    /// send it, and the clips it was made of: the user is asked about those.
    fn temp_file(&self, addon: &str, name: &str) -> Option<(PathBuf, Vec<ClipId>)>;

    /// The add-on stopped: its temporary files go.
    fn forget(&self, addon: &str);
}

/// An answer of a [`MediaWork`].
pub fn answer<T: serde::Serialize>(value: &T) -> Blob {
    Blob(backspin_contract::encode(value))
}

struct NoMedia;

impl MediaWork for NoMedia {
    fn run(&self, _: MediaOp, _: &Work) -> Result<Blob, Fault> {
        Err(fault(FaultKind::Failed, "This Backspin makes no videos for add-ons"))
    }
    fn temp_file(&self, _: &str, _: &str) -> Option<(PathBuf, Vec<ClipId>)> {
        None
    }
    fn forget(&self, _: &str) {}
}
