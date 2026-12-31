//! A bench for the transfer tests: a temp folder with synthetic files, a manual clock, a wait
//! that moves it, and transfers that cut files into parts of [`PART`] bytes, so a test of four
//! parts moves a few kilobytes. Its transfers have one lane unless a test asks for more
//! ([`Bench::lanes`]), so parts go up one after another and a test names the order of its sends.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{CloudCopy, TargetId};
use bsp_model::ids::ClipId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;

use super::{ClipUpload, FileUpload, Lanes, Transfer, TransferError, Uploaded};
use crate::pace::{Pace, Progress};
use crate::target::Target;
use crate::wait::ClockWait;

/// The part size of the bench's transfers.
pub(crate) const PART: u64 = 1000;

static SEQUENCE: AtomicU32 = AtomicU32::new(0);

pub(crate) struct Bench {
    dir: PathBuf,
    pub clock: ManualClock,
    pub wait: ClockWait,
    pub progress: Progress,
    pub lanes: Arc<Lanes>,
}

impl Bench {
    /// The clip. Its lock is named by its id and shared by the whole session, so each process has its own.
    pub fn clip() -> ClipId {
        ClipId::from_u128(u128::from(std::process::id()) << 64 | 7)
    }

    /// Its sidecar as this version writes it, so it goes as it is.
    pub fn sidecar() -> String {
        Self::sidecar_of(Self::clip())
    }

    pub fn sidecar_of(clip: ClipId) -> String {
        format!(
            r#"{{"version":8,"id":"{clip}","game":"cs2","game_name":"CS2",
            "kind":"auto","created":1,"duration":10,"video":{{"codec":"av1","width":1,"height":1,
            "frame_rate":{{"num":60,"den":1}},"bitrate":1}}}}"#
        )
    }

    /// The one of another clip.
    pub fn theirs() -> String {
        Self::sidecar_of(ClipId::from_u128(8))
    }

    pub fn new(name: &str) -> Self {
        // The bench's folder is a test's own: no flush to the disk.
        bsp_model::scratch::declare();
        let unique = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join("bsp-cloud-tests")
            .join(format!("{name}-{}-{unique}", std::process::id()));
        // A process before with the same id may have left it.
        let _absent = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // 2026-11-12, so a journal's age is a real span.
        let clock =
            ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_500_000_000));
        Self {
            dir,
            wait: ClockWait::new(clock.clone()),
            clock,
            progress: Progress::new(),
            lanes: Arc::new(Lanes::new(1)),
        }
    }

    /// The same bench with `cap` lanes: up to `cap` parts go up at once.
    pub fn lanes(mut self, cap: usize) -> Self {
        self.lanes = Arc::new(Lanes::new(cap));
        self
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.dir.join(relative)
    }

    /// Writes `len` bytes that differ from part to part to `relative` and returns its path.
    pub fn file(&self, relative: &str, len: usize) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes(len)).unwrap();
        path
    }

    /// The library whose clips folder is the bench's own.
    pub fn library(&self) -> Arc<Catalogue> {
        let paths = AppPaths::new(self.path("config"), self.path("local"), self.dir.clone());
        Catalogue::of(&paths)
    }

    pub fn journal(&self) -> PathBuf {
        self.path("journals/00000000000000000000000000000007.json")
    }

    pub fn target_id() -> TargetId {
        TargetId::new("fake").unwrap()
    }

    /// Runs `work` with a transfer on `target`.
    pub fn with<T>(&self, target: &dyn Target, work: impl FnOnce(&Transfer<'_>) -> T) -> T {
        let pace = Pace::new(&self.clock, &self.wait);
        let transfer = Transfer {
            target,
            pace: &pace,
            progress: &self.progress,
            part_size: ByteSize::from_bytes(PART),
            lanes: Arc::clone(&self.lanes),
            first: false,
            asks_freely: false,
            stored: None,
            like: None,
        };
        work(&transfer)
    }

    /// Uploads `video` to `target` through the bench's journal.
    pub fn upload(
        &self,
        target: &dyn Target,
        video: &Path,
        checksum: bool,
    ) -> Result<Uploaded, TransferError> {
        let (id, journal) = (Self::target_id(), self.journal());
        self.with(target, |transfer| {
            transfer.upload_file(&FileUpload {
                clip: Self::clip(),
                target: &id,
                path: video,
                name: "cs2/clip.mp4",
                journal: &journal,
                checksum,
            })
        })
    }

    /// Uploads `video` as a clip with what lies beside it and a sidecar written there; the copy.
    pub fn upload_to(&self, target: &dyn Target, video: &Path) -> CloudCopy {
        self.upload_clip(target, video).unwrap()
    }

    /// The same, or why it did not go.
    pub fn upload_clip(
        &self,
        target: &dyn Target,
        video: &Path,
    ) -> Result<CloudCopy, TransferError> {
        fs::write(video.with_extension("json"), Self::sidecar()).unwrap();
        let (id, journal) = (Self::target_id(), self.journal());
        self.with(target, |transfer| {
            transfer.upload_clip(&ClipUpload {
                clip: Self::clip(),
                target: &id,
                video,
                recording: false,
                journal: &journal,
                checksum: false,
            })
        })
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            // A folder that stays is in the temp folder; a bench of the same name clears it.
            let _left_behind = fs::remove_dir_all(&self.dir);
        }
    }
}

/// `len` bytes of a fixed sequence without a short period.
pub(crate) fn bytes(len: usize) -> Vec<u8> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}
