//! Moving one clip: up, back down, and off this PC (`docs/architecture.md`, Cloud, The upload,
//! safe against a crash; Verify, then keep or remove).
//!
//! A [`Transfer`] is a target with the pace and the progress of one clip's work. Several run
//! side by side, one a clip, and an upload sends its parts side by side too; what bounds them
//! all is the [`Lanes`] they share ([`lanes`]).
//!
//! - [`upload`]: [`Transfer::upload_file`] sends one file through the journal, resumes it and
//!   verifies it.
//! - [`clip`]: [`Transfer::upload_clip`] sends a clip's video, then its picture, its input track
//!   and its sidecar, and returns the copy the caller records in the sidecar. The sidecar goes
//!   last, so a sidecar in the bucket means the clip beside it is whole.
//! - [`later`]: [`Transfer::upload_beside`] sends what changed beside a video that is up.
//! - `small`: how the files beside a video go.
//! - [`download`]: [`Transfer::download`] brings a clip's video back: ranged reads side by side into
//!   a file beside the target path, held against the copy, then renamed.
//! - [`parts`]: how a file is cut ([`PartPlan`]).
//! - [`lanes`]: the connections uploads may hold at once, and with them their memory.
//! - `memory`: what they hold of files beside that.
//! - `file`: a video as its transfers read it.
//! - `stored`: a video that goes up right from its copy at another target.
//! - `summing`: the sums of its parts, read from the disk.
//! - [`retry`]: what follows a failed call ([`Backoff`]). Every call on the target that may
//!   pass later is tried again inside the transfer, with the back-off's waits, up to [`TRIES`]
//!   times in a row; then the transfer ends with the failure, the journal stays, and the
//!   caller tries the clip again later from it. A stop ends the wait and the transfer with
//!   [`TransferError::Stopped`], and the journal stays for the resume.
//! - [`leftovers`]: aborts the unfinished uploads no journal names.
//! - [`release`]: takes a video off this PC once its copy is proven.
//!
//! Which clips are due and whether an upload may run now is not decided here (`plan` and
//! `gate`): the caller starts a transfer and stops it through the pace's
//! wait and [`crate::Target::hang_up`].

pub mod clip;
pub mod download;
mod file;
pub mod lanes;
pub mod later;
pub mod leftovers;
mod memory;
pub mod parts;
pub mod release;
pub mod retry;
mod small;
mod stored;
mod summing;
pub mod upload;

use std::fmt;
use std::fs::Metadata;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::thread::Scope;

use crate::CloudCopy;
use bsp_i18n::{Text, kept, text};
use bsp_model::units::ByteSize;

pub use clip::ClipUpload;
pub use download::{Bringing, Downloaded, forget_download, forget_expired_downloads};
pub use lanes::{CONNECTIONS, Lane, Lanes};
pub use later::BesideUpload;
pub use leftovers::{abort_leftovers, sweep_leftovers};
pub use memory::{HELD, Holding, Memory};
pub use parts::{PART_SIZE, PartPlan};
pub use release::{Kept, release_copy, still_holds};
pub use retry::{Backoff, Next, TRIES};
pub use stored::{Stored, holds_video};
pub use upload::{FileUpload, Uploaded};

use crate::pace::{Pace, Progress};
use crate::target::{Target, TargetError};
use crate::verify::{FileStamp, Mismatch};

/// A target with the pace and the progress of one clip's transfers (module doc).
pub struct Transfer<'a> {
    pub target: &'a dyn Target,
    pub pace: &'a Pace<'a>,
    pub progress: &'a Progress,
    /// The size of every part but a file's last: [`PART_SIZE`] in the product; tests cut smaller.
    pub part_size: ByteSize,
    /// The lanes an upload's calls take ([`lanes`]): those of this transfer alone, unless
    /// [`Transfer::sharing`] put the process's in their place.
    pub lanes: Arc<Lanes>,
    /// An upload the user started by hand: its calls take the next free lane ([`lanes`],
    /// First).
    pub first: bool,
    /// It is one of many that go at once, as in a move, and whoever runs them bounds what they do besides:
    /// its small calls take no lane, which are for bytes alone ([`lanes`]), and the files beside a video go
    /// ([`clip`]) and the sums are made ([`download`]) one after the other.
    pub asks_freely: bool,
    /// The copy its uploads read the video from, in the place of the file (`stored`).
    pub stored: Option<Stored<'a>>,
    /// The copy whose bytes the video has to be, wherever it is read from (`stored`, Sums).
    pub like: Option<&'a CloudCopy>,
}

/// Why a transfer ended without its result.
#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    /// The target failed in a way a retry does not mend.
    Target(#[from] TargetError),
    /// The same of the target the video comes from (`stored`).
    Source(TargetError),
    /// A file on this PC could not be read or written; `what` was to be done with it.
    File { what: bsp_i18n::Kept, source: io::Error },
    /// The file changed while it was read; nothing of it stays on the target as a copy.
    FileChanged,
    /// The target holds something else than what was sent or recorded.
    WrongCopy(Mismatch),
    /// What was read is another video than the copy it has to be of ([`Transfer::like`]).
    OtherVideo(Mismatch),
    /// The transfer was told to stop; an upload's journal stays for the resume.
    Stopped,
}

impl TransferError {
    fn file(what: Text) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::File { what: what.into(), source }
    }

    /// Why, for the user.
    pub fn words(&self) -> bsp_i18n::Kept {
        match self {
            Self::Target(error) | Self::Source(error) => error.what.clone(),
            Self::File { what, source } => {
                kept!("call.failed", what = what, why = source.to_string())
            }
            Self::FileChanged => kept!("transfer.file_changed"),
            Self::WrongCopy(mismatch) => kept!("transfer.wrong_copy", why = mismatch.words()),
            Self::OtherVideo(mismatch) => kept!("transfer.other_video", why = mismatch.words()),
            Self::Stopped => kept!("transfer.stopped"),
        }
    }
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words().source())
    }
}

impl<'a> Transfer<'a> {
    /// A transfer that cuts files as the product does, on lanes of its own.
    pub fn new(target: &'a dyn Target, pace: &'a Pace<'a>, progress: &'a Progress) -> Self {
        Self {
            target,
            pace,
            progress,
            part_size: ByteSize::from_bytes(PART_SIZE),
            lanes: Arc::new(Lanes::default()),
            first: false,
            asks_freely: false,
            stored: None,
            like: None,
        }
    }

    /// The same transfer, whose uploads read the video right from a copy at another target
    /// (`stored`).
    #[must_use]
    pub const fn reading(mut self, copy: Option<Stored<'a>>) -> Self {
        self.stored = copy;
        self
    }

    /// The same transfer, whose uploads make no object of another video than the one of `copy`
    /// ([`TransferError::OtherVideo`]).
    #[must_use]
    pub const fn like(mut self, copy: Option<&'a CloudCopy>) -> Self {
        self.like = copy;
        self
    }

    /// Whether the video of `own`, read whole, is the one of `other` (`stored`, Sums); not when `other`
    /// does not record enough to tell.
    pub fn is_same(&self, own: Stored<'_>, other: &CloudCopy) -> Result<bool, TransferError> {
        stored::is_same(self, own, other)
    }

    /// The same transfer on `lanes`, which other transfers share; `first` for an upload the
    /// user started by hand ([`lanes`], First).
    #[must_use]
    pub fn sharing(mut self, lanes: Arc<Lanes>, first: bool) -> Self {
        self.lanes = lanes;
        self.first = first;
        self
    }

    /// The same transfer as one of many ([`Transfer::asks_freely`]).
    #[must_use]
    pub const fn asking_freely(mut self) -> Self {
        self.asks_freely = true;
        self
    }

    /// Uploads one file through its journal ([`upload`], One file).
    pub fn upload_file(&self, upload: &FileUpload<'_>) -> Result<Uploaded, TransferError> {
        upload::Uploading(self).upload_file(upload)
    }

    /// Uploads a clip: its video, then its picture, its input track and its sidecar ([`clip`]).
    /// The copy is the caller's to record in the sidecar; the journal goes after that.
    pub fn upload_clip(&self, clip: &ClipUpload<'_>) -> Result<CloudCopy, TransferError> {
        clip::UploadingClip(upload::Uploading(self)).upload_clip(clip)
    }

    /// Uploads what changed beside a video that is up ([`later`]): the copy with the files that
    /// went, and why the others did not.
    pub fn upload_beside(
        &self,
        upload: &BesideUpload<'_>,
    ) -> (CloudCopy, Result<(), TransferError>) {
        later::upload_beside(self, upload)
    }

    /// Downloads the video of a copy to its place ([`download`]). On any failure nothing is there;
    /// what came stays only for a download with a map. `told` hears the bytes done of the copy's
    /// size, on this thread.
    pub fn download(
        &self,
        bringing: Bringing<'_>,
        told: &dyn Fn(u64, u64),
    ) -> Result<Downloaded, TransferError> {
        download::Downloading(self).download(bringing, told)
    }

    /// Runs `call` until it succeeds, waiting out a failure that may pass up to [`TRIES`]
    /// times in a row (module doc, [`retry`]).
    fn attempt<T>(
        &self,
        backoff: &mut Backoff,
        what: Text,
        mut call: impl FnMut() -> Result<T, TargetError>,
    ) -> Result<T, TransferError> {
        loop {
            if self.pace.wait.stopped() {
                return Err(TransferError::Stopped);
            }
            self.lanes.entered();
            let error = match call() {
                Ok(value) => {
                    backoff.succeeded();
                    self.progress.set_problem(None);
                    return Ok(value);
                }
                Err(error) => error,
            };
            if self.pace.wait.stopped() {
                return Err(TransferError::Stopped);
            }
            let wait = match backoff.after(&error) {
                Next::RetryIn(wait) => wait,
                Next::GiveUp => {
                    let what = what.source();
                    tracing::warn!("{what} failed {TRIES} times in a row, giving up: {error}");
                    return Err(TransferError::Target(error));
                }
                Next::StopTarget | Next::SkipClip(_) => return Err(TransferError::Target(error)),
            };
            tracing::warn!("{} failed, trying again in {wait}: {error}", what.source());
            self.progress.set_problem(Some(error.what));
            if self.pace.wait.wait(self.pace.clock.now(), wait) {
                return Err(TransferError::Stopped);
            }
        }
    }

    /// [`Transfer::attempt`] for a small call of an upload: each try holds a lane while it runs and
    /// gives it back before a wait ([`lanes`]), when the transfer's calls take any.
    fn attempt_on_lane<T>(
        &self,
        backoff: &mut Backoff,
        what: Text,
        mut call: impl FnMut() -> Result<T, TargetError>,
    ) -> Result<T, TransferError> {
        self.attempt(backoff, what, || {
            let lane = || self.lanes.take(self.pace.wait, self.first);
            let _lane = if self.asks_freely {
                None
            } else {
                Some(lane().ok_or_else(|| TargetError::stopped(what))?)
            };
            call()
        })
    }

    /// Room for a part of `len` bytes in memory ([`HELD`]), once there is some; `None` when the transfer
    /// was stopped.
    fn room(&self, len: u64) -> Option<Holding<'static>> {
        let room = HELD.take(self.pace.wait, len);
        self.lanes.entered();
        room
    }

    /// A back-off seeded by the clock.
    fn backoff(&self) -> Backoff {
        Backoff::new(self.pace.clock.now().as_hns().cast_unsigned())
    }
}

/// Runs `work` on a thread of `scope` with this name; `failed` hears why there is none.
fn spawn<'scope>(
    scope: &'scope Scope<'scope, '_>,
    (name, work): (&str, impl FnOnce() + Send + 'scope),
    failed: &dyn Fn(TransferError),
) {
    let thread = std::thread::Builder::new().name(name.to_owned());
    if let Err(error) = thread.spawn_scoped(scope, work) {
        failed(TransferError::file(text!("file.start_thread"))(error));
    }
}

/// The length and modified time of the file at `path`, as the library's scan stamps a video
/// (`bsp_store::library::ClipEntry`): the time to the millisecond.
pub fn file_stamp(path: &Path) -> io::Result<FileStamp> {
    stamp_of(&std::fs::metadata(path)?)
}

fn stamp_of(meta: &Metadata) -> io::Result<FileStamp> {
    Ok(FileStamp {
        size: ByteSize::from_bytes(meta.len()),
        modified: bsp_store::library::wall_time(meta.modified()?),
    })
}

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod throughput_measure;

#[cfg(test)]
mod tests {
    use bsp_i18n::{LANGUAGES, set_language, text};

    use super::TransferError;
    use crate::target::{Problem, TargetError};

    /// A cause a caller keeps is told in the language in use each time, with the causes in it;
    /// its log line stays English.
    #[test]
    fn a_kept_cause_follows_a_switch_of_the_language() {
        let [english, german, ..] = &LANGUAGES;
        let (what, why) = (text!("call.part"), text!("why.no_connection"));
        let cause = TransferError::from(TargetError::of_call(Problem::Unreachable, what, why));
        let kept = cause.words();
        let in_english = "Sending a part: no connection to the endpoint";
        assert_eq!(kept.said(), in_english);
        set_language(german);
        assert_eq!(kept.said(), "Teil senden: keine Verbindung zum Endpunkt");
        assert_eq!(cause.to_string(), in_english, "the log's line");
        set_language(english);
        assert_eq!(kept.said(), in_english);
    }
}
