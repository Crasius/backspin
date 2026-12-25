//! One test's folder on this PC and in the bucket ([`Rig`]), and what the tests share to make
//! files, uploads and rates.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use bsp_cloud::TargetId;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{Probe, Session, Target};
use bsp_cloud::transfer::{FileUpload, Transfer, TransferError, Uploaded};
use bsp_cloud::verify::{Md5, expected_etag};
use bsp_cloud::wait::StopSignal;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock as _, QpcClock, Timestamp};
use bsp_model::units::{Bitrate, ByteSize};

use super::{Live, Metered, ROOT, live};

/// What the connection test found, asked once per process.
pub static PROBE: OnceLock<Probe> = OnceLock::new();

/// One test's folder on this PC and in the bucket.
pub struct Rig {
    pub live: &'static Live,
    pub dir: PathBuf,
    pub prefix: String,
    pub clock: QpcClock,
    pub stop: StopSignal,
    pub progress: Progress,
    pub owns_dir: bool,
}

impl Rig {
    pub fn new(name: &str) -> Self {
        let live = live();
        let dir = std::env::temp_dir().join("bsp-cloud-b2-live").join(&live.run).join(name);
        fs::create_dir_all(&dir).expect("the test's own files and names are sound");
        Self::at(dir, format!("{ROOT}/{}/{name}", live.run), true)
    }

    pub fn at(dir: PathBuf, prefix: String, owns_dir: bool) -> Self {
        let (stop, progress) = (StopSignal::new(), Progress::new());
        Self { live: live(), dir, prefix, clock: QpcClock, stop, progress, owns_dir }
    }

    pub fn say(&self, line: impl AsRef<str>) {
        self.live.say(line);
    }

    /// Seconds since `began`.
    pub fn since(&self, began: Timestamp) -> f64 {
        self.clock.now().since(began).as_secs_f64()
    }

    /// What the connection test found (path addressing, the endpoint's region).
    pub fn probe(&self) -> Probe {
        *PROBE.get_or_init(|| {
            let target = self.live.target(&self.prefix, false);
            self.live.hold("the connection test", Metered::new(&target).check())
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
        rate: Option<Bitrate>,
        part_size: u64,
        work: impl FnOnce(&Transfer<'_>) -> T,
    ) -> T {
        let pace = Pace::new(&self.clock, &self.stop, rate);
        let mut transfer = Transfer::new(target, &pace, &self.progress);
        transfer.part_size = ByteSize::from_bytes(part_size);
        work(&transfer)
    }

    pub fn upload(
        &self,
        target: &dyn Target,
        video: &Path,
        rate: Option<Bitrate>,
        part_size: u64,
    ) -> Result<Uploaded, TransferError> {
        let text = |name: Option<&std::ffi::OsStr>| {
            name.and_then(std::ffi::OsStr::to_str)
                .expect("the test's own files and names are sound")
                .to_owned()
        };
        let (id, journal) = (target_id(), self.journal(&text(video.file_stem())));
        let name = format!("cs2/{}", text(video.file_name()));
        self.transfer(target, rate, part_size, |transfer| {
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

pub fn ids(uploads: &[Session]) -> BTreeSet<String> {
    uploads.iter().filter_map(|upload| upload.upload_id.clone()).collect()
}

/// `megabytes` in `seconds` as a rate.
pub fn rate_of(bytes: usize, seconds: f64) -> String {
    let megabytes = f64::from(u32::try_from(bytes).unwrap_or(u32::MAX)) / 1e6;
    format!(
        "{megabytes:.1} MB in {seconds:.2} s = {:.1} MB/s = {:.0} Mbit/s",
        megabytes / seconds,
        megabytes * 8.0 / seconds
    )
}
