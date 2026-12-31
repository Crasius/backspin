//! Where the parts of the host that make videos and move clips elsewhere are put in.
//!
//! The host checks the permission, gives the work a thread and takes the answer; a part does the
//! work and knows nothing of tickets, add-ons that stop, or the pipe.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::op::{Fault, FaultKind, MediaOp};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;

use crate::core::Storages;
use crate::library::pictures::Pictures;
use crate::library::{Librarian, Library, fault};
use crate::manners::Behave;
use crate::work::Work;

/// How long an add-on waits for more: longer than a user takes from one clip or menu to the next
/// (our own number). Its memory, a few MB, stays that long.
pub const RESTS_AFTER: Duration = Duration::from_secs(12);

/// What the host is put together from; the default has none of the parts.
pub struct Seams {
    pub media: Box<dyn MediaWork>,
    /// What the add-ons that keep clips elsewhere run on; without it they keep none.
    pub storages: Option<Storages>,
    /// How the program behaves beside a game; a host in a test leaves its process alone.
    pub behave: Behave,
    /// Has the recorder read the packages again ([`crate::recorder`]); a test has none.
    pub rereads: Box<dyn Fn() + Send>,
    /// How long an add-on that is done waits for more before it rests; [`RESTS_AFTER`] for a user.
    pub rests_after: Duration,
    #[cfg(feature = "test-support")]
    pub in_test: crate::testing::InTest,
}

impl Default for Seams {
    fn default() -> Self {
        Self {
            media: Box::new(NoMedia),
            storages: None,
            behave: Box::new(|_| {}),
            rereads: Box::new(|| {}),
            rests_after: Duration::ZERO,
            #[cfg(feature = "test-support")]
            in_test: crate::testing::InTest::default(),
        }
    }
}

/// Work on pictures, sound and videos.
pub trait MediaWork: Send + Sync {
    /// Called once, before anything else. A clip that was made comes into the library with
    /// [`Librarian::made`].
    fn begin(&mut self, _: (AppPaths, Arc<Catalogue>), _: Library, _: Librarian, _: Pictures) {}

    /// Does `op` and answers with what is written at it, as [`backspin_contract::answer`] says. It
    /// runs on a thread for work, no two that write a video at once, and may take as long as it
    /// needs, as long as it looks at [`Work::is_cancelled`] or tears itself down in
    /// [`Work::on_cancel`].
    fn run(&self, op: MediaOp, work: &Work) -> Result<Blob, Fault>;

    /// The file behind the `Media::Temp(name)` that [`MediaWork::run`] gave the add-on `addon`, to
    /// send it, and the clips it was made of: the user is asked about those.
    fn temp_file(&self, addon: &str, name: &str) -> Option<(PathBuf, Vec<ClipId>)>;

    /// The add-on stopped: its temporary files go.
    fn forget(&self, addon: &str);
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
