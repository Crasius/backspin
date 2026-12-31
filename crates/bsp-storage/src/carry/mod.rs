//! Carrying many clips at once from one storage to another, to this PC or into a folder: the move the
//! user orders ([`Carrier`]).
//!
//! - [`order`](bsp_store::library::clip_move::order): what was ordered and which clips are done, on the
//!   disk.
//! - `ends`: the storages as the two ends of a move, and those that are there ([`Board`]).
//! - `way`: the way of one clip, from its first look to the delete at the place it leaves.
//! - `crew`: how many clips are under way, and what the app is told.
//! - `moving`: how the clips went, and what follows a failure.
//! - `tally`: the speed and the time left.
//! - `count`: how many connections carry the parts.
//! - `index`: a clip's files as they are now.
//! - `room`: the room on the drive the clips come to.
//!
//! # Whose it is
//! The move belongs to the add-on host. The app orders it, stops it and shows it; it goes on while the
//! app is closed, and from the disk when the host starts again. Every step of a clip is decided from
//! its own files, so nothing that ends the program costs more than the parts that were on the line.
//!
//! # Fast
//! A clip's fixed calls are answered while other clips use the line: as many clips are open as keep
//! every connection busy. A clip that is not on this PC goes from place to place through memory alone.
//!
//! # Memory
//! The list of the clips, about 100 bytes for each, and what is to be said of those that did not go or left
//! something, about as much again for each of them; a thread for each open clip
//! (`End::at_once` of them at most), two more while its video is read from the disk or comes to it, and
//! one for each part on a line, with the buffers of its two connections. What videos are read into for
//! their sums has one bound for all of them (`bsp_cloud::transfer`, `summing`). Nothing of it stays once
//! the move ended.

#[cfg(test)]
mod carry_measure;
mod count;
#[cfg(test)]
mod crash_tests;
mod crew;
#[cfg(test)]
mod crew_tests;
pub(crate) mod ends;
mod index;
#[cfg(test)]
mod live_keys_tests;
#[cfg(test)]
mod live_measure;
mod moving;
#[cfg(test)]
mod rig;
mod room;
#[cfg(test)]
mod rule_tests;
mod tally;
#[cfg(test)]
pub(crate) mod town;
mod way;
#[cfg(test)]
mod whole_tests;
mod word;

use std::io;
use std::path::Path;
use std::sync::Arc;

use bsp_cloud::transfer::{Lanes, PART_SIZE};
use bsp_cloud::wait::Timing;
use bsp_i18n::Kept;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::ByteSize;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::order::{Goes, Order, Stand};

use self::crew::Crew;
pub use self::ends::Board;

/// How a move stands, for the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub from: AddonId,
    pub to: Goes,
    pub delete: bool,
    pub clips: u64,
    pub bytes: u64,
    pub done: u64,
    /// The bytes of the clips that are done and of the parts of the others that are there.
    pub done_bytes: u64,
    /// Bytes a second now.
    pub rate: u64,
    /// How long the rest takes at the pace so far; `None` while nobody can tell.
    pub left: Option<TimeSpan>,
    /// How long a move took that ended; `None` where nobody can tell.
    pub took: Option<TimeSpan>,
    pub under_way: Vec<UnderWay>,
    /// The clips that did not go, each with why.
    pub failed: Arc<Vec<(ClipId, Kept)>>,
    /// The clips that are where they go and left something at the place they left, each with why.
    pub left_there: Arc<Vec<(ClipId, Kept)>>,
    /// Those of which an older copy stays at the place they went to, beside the new one.
    pub twice: Arc<Vec<ClipId>>,
    pub stand: Stand,
    /// What it waits for by itself, while nothing goes.
    pub waits: Option<Kept>,
    /// It was told to stop, and what is under way ends.
    pub is_stopping: bool,
}

/// A clip on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnderWay {
    pub clip: ClipId,
    pub bytes: u64,
    pub done: u64,
}

/// Hears how the move stands: when a clip ended or it stands another way, and else at most five times a
/// second; `None` once there is none.
pub type Told = Box<dyn Fn(Option<Shown>) + Send + Sync>;

/// Hears which clips are other ones now.
pub type Changed = Box<dyn Fn(Vec<ClipId>) + Send + Sync>;

/// What a carrier works with.
pub struct Tools {
    /// The clips, and where the move is written down.
    pub library: Arc<Catalogue>,
    pub clock: Arc<dyn Clock>,
    /// Whose time its waits follow.
    pub timing: Timing,
    /// The storages it can lead from and to.
    pub board: Arc<Board>,
    /// Says what is free on the drive of a folder.
    pub free_space: fn(&Path) -> io::Result<ByteSize>,
    pub told: Told,
    /// Hears whose files the move changed, for whoever shows them.
    pub changed: Changed,
    /// The next clip gets no thread.
    #[cfg(test)]
    pub starts_none: Arc<std::sync::atomic::AtomicBool>,
}

/// The move of clips, one at a time (module doc).
pub struct Carrier(Arc<Crew>);

impl Carrier {
    /// Takes up what is on the disk, and goes on with a move that was under way.
    pub fn new(tools: Tools) -> Self {
        Self::cut_in(tools, ByteSize::from_bytes(PART_SIZE))
    }

    /// The same with parts of this size.
    fn cut_in(tools: Tools, part_size: ByteSize) -> Self {
        let lanes = Lanes::new(count::FIRST).entering(|| {
            if let Err(error) = crate::threads::lower_thread_priority() {
                tracing::debug!("A part's thread keeps normal priority: {error}");
            }
        });
        let crew = Arc::new(Crew::new(tools, Arc::new(lanes), part_size));
        let hears = Arc::downgrade(&crew);
        crew.board().tells(Arc::new(move || {
            if let Some(crew) = hears.upgrade() {
                crew.ends_changed();
            }
        }));
        crew.take_up();
        Self(crew)
    }

    /// Starts the move `order`; why it cannot, in the user's words.
    pub fn start(&self, order: Order) -> Result<(), Kept> {
        self.0.start(order)
    }

    /// Stops the move at once. What was sent of a clip stays for [`Self::go_on`].
    pub fn stop(&self) {
        self.0.stop();
    }

    /// Goes on with a move that was stopped or waits for the user, the clips that failed among the
    /// rest.
    pub fn go_on(&self) {
        self.0.go_on();
    }

    /// Forgets a move that is not under way.
    pub fn close(&self) {
        self.0.close();
    }

    /// How the move stands.
    pub fn shown(&self) -> Option<Shown> {
        self.0.shown()
    }

    /// Whether clips are under way: the host stays. A move that waits for a storage that is not there
    /// goes on with the next host.
    pub fn is_busy(&self) -> bool {
        self.0.is_busy()
    }

    /// Waits until nothing is under way any more.
    pub fn rest(&self) {
        self.0.rest();
    }
}

impl Drop for Carrier {
    /// Ends what is under way; the next carrier goes on with it.
    fn drop(&mut self) {
        self.0.leave();
        self.0.rest();
    }
}
