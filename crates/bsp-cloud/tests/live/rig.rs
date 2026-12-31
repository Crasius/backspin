//! One test's folder on this PC and in the bucket ([`Rig`]), and what the tests share to make
//! files and uploads.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use bsp_cloud::TargetId;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{ObjectPlan, Piece, Probe, Target, Unfinished};
use bsp_cloud::transfer::{
    CONNECTIONS, FileUpload, Lanes, PART_SIZE, Transfer, TransferError, Uploaded,
};
use bsp_cloud::verify::{Md5, expected_etag};
use bsp_cloud::wait::StopSignal;
use bsp_model::ids::ClipId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;

use super::{Live, ROOT, Watched, live};

/// What the connection test found, asked once per process.
pub static PROBE: OnceLock<Probe> = OnceLock::new();

/// One test's folder on this PC and in the bucket.
pub struct Rig {
    pub live: &'static Live,
    pub dir: PathBuf,
    pub prefix: String,
    /// Stands still: the transfers stamp their journals with it.
    pub clock: ManualClock,
    pub stop: StopSignal,
    pub progress: Progress,
    /// The parts it sends at the same time.
    pub lanes: usize,
    pub owns_dir: bool,
}

impl Rig {
    pub fn new(name: &str) -> Self {
        let live = live();
        let dir = std::env::temp_dir().join(format!("bsp-cloud-b2-live-{}-{name}", live.run));
        fs::create_dir_all(&dir).expect("the test's own files and names are sound");
        Self::at(dir, format!("{ROOT}/{}/{name}", live.run), true)
    }

    pub fn at(dir: PathBuf, prefix: String, owns_dir: bool) -> Self {
        let (stop, progress) = (StopSignal::new(), Progress::new());
        let wall = WallTime::from_unix_millis(1_794_500_000_000);
        let clock = ManualClock::new(Timestamp::from_hns(1), wall);
        let lanes = CONNECTIONS;
        Self { live: live(), dir, prefix, clock, stop, progress, lanes, owns_dir }
    }

    pub fn say(&self, line: impl AsRef<str>) {
        self.live.say(line);
    }

    /// What the connection test found (path addressing, the endpoint's region).
    pub fn probe(&self) -> Probe {
        *PROBE.get_or_init(|| {
            let target = self.live.target(&self.prefix, false);
            self.live.hold("the connection test", Watched::new(&target).check())
        })
    }

    /// The target as the app sets it up: with what its connection test found.
    pub fn target(&self) -> S3Target {
        self.live.target(&self.prefix, self.probe().stores_crc64nvme)
    }

    pub fn journal(&self, name: &str) -> PathBuf {
        self.dir.join("uploads").join(format!("{name}.json"))
    }

    /// Writes `len` bytes without a short period to `relative`.
    pub fn file(&self, relative: &str, len: usize) -> PathBuf {
        let path = self.dir.join(relative);
        fs::create_dir_all(path.parent().expect("the test's own files and names are sound"))
            .expect("the test's own files and names are sound");
        let mut state = 0x2545_F491_4F6C_DD1D_u64
            ^ u64::try_from(len).expect("the test's own files and names are sound");
        let mut bytes = Vec::with_capacity(len + 8);
        while bytes.len() < len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.extend_from_slice(&state.to_le_bytes());
        }
        bytes.truncate(len);
        fs::write(&path, bytes).expect("the test's own files and names are sound");
        path
    }

    pub fn transfer<T>(
        &self,
        target: &dyn Target,
        part_size: u64,
        work: impl FnOnce(&Transfer<'_>) -> T,
    ) -> T {
        let pace = Pace::new(&self.clock, &self.stop);
        let lanes = Arc::new(Lanes::new(self.lanes));
        let mut transfer = Transfer::new(target, &pace, &self.progress).sharing(lanes, false);
        transfer.part_size = ByteSize::from_bytes(part_size);
        work(&transfer)
    }

    pub fn upload(
        &self,
        target: &dyn Target,
        video: &Path,
        part_size: u64,
    ) -> Result<Uploaded, TransferError> {
        let text = |name: Option<&std::ffi::OsStr>| {
            name.and_then(std::ffi::OsStr::to_str)
                .expect("the test's own files and names are sound")
                .to_owned()
        };
        let (id, journal) = (target_id(), self.journal(&text(video.file_stem())));
        let name = format!("cs2/{}", text(video.file_name()));
        self.transfer(target, part_size, |transfer| {
            transfer.upload_file(&FileUpload {
                clip: ClipId::from_u128(7),
                target: &id,
                path: video,
                name: &name,
                journal: &journal,
                checksum: self.probe().stores_crc64nvme,
            })
        })
    }

    /// Puts the small file `path` in the place of whatever `object` is, as a program of somebody else
    /// does.
    pub fn replace(&self, target: &dyn Target, object: &str, path: &Path) {
        let sound = "the test's own files and names are sound";
        let bytes = fs::read(path).expect(sound);
        let len = u64::try_from(bytes.len()).expect(sound);
        let plan = ObjectPlan {
            name: object.to_owned(),
            is_full_name: true,
            size: ByteSize::from_bytes(len),
            part_size: ByteSize::from_bytes(PART_SIZE),
            checksum: false,
            over: None,
        };
        let session = target.begin(&plan, None).expect(sound);
        let (md5, mut body) = (Some(Md5::of(&bytes)), bytes.as_slice());
        let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body, cut: None };
        self.live.hold("replacing an object", target.send(&session, piece));
    }

    /// Removes what the test stored in the bucket and ends it (`live`, Cleanup and Lines).
    pub fn end(&self) {
        let swept = self.live.sweep(&self.prefix);
        self.say(format!(
            "cleanup of {}: {} versions ({} B) and {} markers deleted by version id, {} \
             unfinished uploads aborted; stays: {:?}",
            self.prefix, swept.versions, swept.bytes, swept.markers, swept.uploads, swept.stays
        ));
        self.live.secret_check();
        assert!(swept.stays.is_empty(), "something stays in the bucket");
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if self.owns_dir && !std::thread::panicking() {
            // A folder that stays is in the temp folder; the next run uses a new one.
            let _left_behind = fs::remove_dir_all(&self.dir);
        }
    }
}

pub fn target_id() -> TargetId {
    TargetId::new("b2-live").expect("the test's own files and names are sound")
}

/// The `ETag` an S3 target must report for `bytes` cut into parts of `part_size`.
pub fn etag_of(bytes: &[u8], part_size: u64) -> String {
    let part = usize::try_from(part_size).expect("the test's own files and names are sound");
    if bytes.len() <= part {
        return expected_etag(&[Md5::of(bytes)], true);
    }
    let md5s: Vec<Md5> = bytes.chunks(part).map(Md5::of).collect();
    expected_etag(&md5s, false)
}

pub fn ids(uploads: &[Unfinished]) -> BTreeSet<String> {
    uploads.iter().filter_map(|upload| upload.session.upload_id.clone()).collect()
}
