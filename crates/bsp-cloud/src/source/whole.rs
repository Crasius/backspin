//! A clip's whole video to this PC through its stream (for a trim of a clip that is only in the
//! cloud): [`fetch_whole`] reads a [`RemoteSource`] from its first byte to its last into a temp
//! file beside the video's place, checks the bytes against the copy and puts the file there.
//!
//! - **Why through the stream** and not `transfer::download`: the user trims the clip in the
//!   editor, whose stream has fetched a part or all of it already. A source over the same cache
//!   reads those blocks from the disk and fetches only the rest, on the stream's lanes.
//! - **While a game runs** the fetch reads as a reader that reads ahead
//!   ([`RemoteSource::read_ahead_at`]), so it gets what the stream's read-ahead gets: one lane
//!   at 1.5 times the clip's bitrate (`super`, While a game runs). Without a game the lanes
//!   bring the clip at the line's speed.
//! - **The check** is `transfer::download`'s: the size, the `ETag` that follows from the parts'
//!   hashes with the cut an upload of that size uses, and the CRC64NVME where the copy records
//!   one. Only then does the file take its place, with the modified time the copy records, so
//!   the library still sees the video the copy is of (`CloudCopy::matches_video`).
//! - **On any failure** this PC is as it was: the temp file goes.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use super::remote::{RemoteSource, Stream};
use crate::CloudCopy;
use crate::transfer::{PART_SIZE, PartPlan};
use crate::verify::{Crc64Nvme, PartHasher, bare_etag, expected_etag, is_of_parts};
use crate::wait::Wait;
use bsp_media::ByteSource as _;

/// Bytes one read asks for (our own): a block of the stream's default cut.
const READ: usize = 512 << 10;

/// Why a clip was not fetched.
#[derive(Debug)]
pub enum FetchError {
    /// The user stopped it.
    Stopped,
    /// The stream ended or a read failed; the sentence is the stream's.
    Read(String),
    /// The file on this PC could not be written.
    File(io::Error),
    /// The bytes are not the copy's.
    WrongCopy,
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stopped => f.write_str("it was stopped"),
            Self::Read(sentence) => f.write_str(sentence),
            Self::File(error) => write!(f, "the file could not be written ({error})"),
            Self::WrongCopy => f.write_str("the bytes in the cloud storage are not the clip's"),
        }
    }
}

/// Fetches the video of `copy` through `source` to `dest` (module doc). `told` hears the bytes
/// done of the copy's size after every read; `stop` ends it between two reads.
pub fn fetch_whole(
    (source, stream): (&RemoteSource, &Stream),
    copy: &CloudCopy,
    dest: &Path,
    stop: &dyn Wait,
    told: &dyn Fn(u64, u64),
) -> Result<(), FetchError> {
    let temp = bsp_store::atomic::temp_path(dest).map_err(FetchError::File)?;
    if let Some(folder) = dest.parent() {
        fs::create_dir_all(folder).map_err(FetchError::File)?;
    }
    let fetched = read_into(source, copy, &temp, stop, told)
        .map_err(|error| match error {
            // The stream's own sentence says more than a failed read's.
            FetchError::Read(read) => {
                let state = stream.state();
                let ended = state.sentence().filter(|_| state.is_ended());
                FetchError::Read(ended.map_or(read, str::to_owned))
            }
            other => other,
        })
        .and_then(|()| fs::rename(&temp, dest).map_err(FetchError::File));
    if fetched.is_err() {
        // The fetch already failed; a temp file that stays is skipped by every reader.
        let _left_behind = fs::remove_file(&temp);
    }
    fetched
}

/// Reads the whole source into `temp` and holds it against `copy`.
fn read_into(
    source: &RemoteSource,
    copy: &CloudCopy,
    temp: &Path,
    stop: &dyn Wait,
    told: &dyn Fn(u64, u64),
) -> Result<(), FetchError> {
    let total = copy.size.as_bytes();
    let plan = PartPlan::cut(copy.size, PART_SIZE);
    let mut file = File::create_new(temp).map_err(FetchError::File)?;
    let mut buffer = vec![0_u8; READ];
    let mut md5s = Vec::new();
    let mut crc = Crc64Nvme::new();
    told(0, total);
    for number in 1..=plan.count() {
        let Some(part) = plan.part(number) else { break };
        let mut hasher = PartHasher::new();
        let (mut at, end) = (part.start, part.start + part.len);
        while at < end {
            if stop.stopped() {
                return Err(FetchError::Stopped);
            }
            let want = usize::try_from(end - at).unwrap_or(usize::MAX).min(READ);
            let into = buffer.get_mut(..want).unwrap_or_default();
            let read = source
                .read_ahead_at(at, into)
                .map_err(|error| FetchError::Read(error.to_string()))?;
            let bytes = into.get(..read).filter(|bytes| !bytes.is_empty());
            let bytes = bytes.ok_or(FetchError::WrongCopy)?;
            hasher.update(bytes);
            crc.update(bytes);
            file.write_all(bytes).map_err(FetchError::File)?;
            at += u64::try_from(read).unwrap_or(0);
            told(at.min(total), total);
        }
        md5s.push(hasher.finish());
    }
    let single = plan.is_single() && !is_of_parts(&copy.etag);
    let is_copy = source.len() == total
        && copy.crc64nvme.is_none_or(|recorded| recorded == crc.value())
        && expected_etag(&md5s, single) == bare_etag(&copy.etag);
    if !is_copy {
        return Err(FetchError::WrongCopy);
    }
    let millis = u64::try_from(copy.file_modified.as_unix_millis()).unwrap_or(0);
    let modified = UNIX_EPOCH + Duration::from_millis(millis);
    file.sync_all().and_then(|()| file.set_modified(modified)).map_err(FetchError::File)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use bsp_model::time::QpcClock;
    use bsp_model::units::{Bitrate, ByteSize};
    use bsp_testkit::Watchdog;

    use super::super::Cache;
    use super::super::test_target::{
        Slow, TestDir, copy_of, env_with_lanes, open, write_long_clip,
    };
    use super::*;
    use crate::target::Target;
    use crate::target::fake::{FakeTarget, ROOT};
    use crate::wait::StopSignal;

    const FAST: Bitrate = Bitrate::from_mbps(4000);

    struct Rig {
        dir: TestDir,
        bytes: Vec<u8>,
        copy: CloudCopy,
        slow: Arc<Slow<FakeTarget>>,
        target: Arc<dyn Target>,
        cache: Arc<Cache>,
    }

    fn rig(name: &str) -> Rig {
        let dir = TestDir::new(name);
        let made = dir.join("made.mp4");
        write_long_clip(&made, 20);
        let bytes = fs::read(&made).unwrap();
        let object = format!("{ROOT}/cs2/clip.mp4");
        let fake = FakeTarget::new();
        fake.put_object(&object, &bytes);
        let copy = copy_of(&object, &bytes);
        let slow = Arc::new(Slow::new(fake));
        let target: Arc<dyn Target> = Arc::clone(&slow) as Arc<dyn Target>;
        let cache = Cache::open(dir.join("cache"), ByteSize::from_gib(1), Arc::new(QpcClock));
        Rig { dir, bytes, copy, slow, target, cache }
    }

    /// The clip comes to this PC whole and checked, with the copy's modified time, and
    /// the blocks a stream already holds are not fetched again.
    #[test]
    fn a_whole_clip_lands_checked_and_held_blocks_are_not_fetched_again() {
        let _watchdog = Watchdog::new("fetch-whole", Duration::from_secs(120));
        let rig = rig("fetch-whole");
        let dest = rig.dir.join("clips").join("clip.mp4");
        let mut whole = env_with_lanes(4);
        whole.setup.whole = true;
        let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, whole.clone());
        let last = AtomicU64::new(0);
        let told = |done: u64, total: u64| {
            assert_eq!(total, rig.copy.size.as_bytes());
            assert!(done >= last.swap(done, Ordering::Relaxed), "the bytes done never go back");
        };
        fetch_whole((&source, &stream), &rig.copy, &dest, &StopSignal::new(), &told).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), rig.bytes, "the copy's bytes");
        assert_eq!(last.load(Ordering::Relaxed), rig.copy.size.as_bytes(), "told to the end");
        let stamp = crate::transfer::file_stamp(&dest).unwrap();
        assert!(rig.copy.matches_video(stamp.size, stamp.modified), "the copy's video: {stamp:?}");
        let first = rig.slow.reads();
        assert!(first > 0);

        // A second source over the same cache, while the first (the editor's stream) is open.
        let again = rig.dir.join("clips").join("again.mp4");
        let (second, handle) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, whole);
        fetch_whole((&second, &handle), &rig.copy, &again, &StopSignal::new(), &|_, _| {}).unwrap();
        assert_eq!(fs::read(&again).unwrap(), rig.bytes);
        assert_eq!(rig.slow.reads(), first, "no block is fetched twice");
    }

    /// On a stop, an ended stream or bytes that are not the copy's, this PC is as it was: no
    /// file in the video's place and no temp file beside it.
    #[test]
    fn a_fetch_that_fails_leaves_nothing_on_this_pc() {
        let _watchdog = Watchdog::new("fetch-fails", Duration::from_secs(120));
        let rig = rig("fetch-fails");
        let folder = rig.dir.join("clips");
        let dest = folder.join("clip.mp4");
        let left = || fs::read_dir(&folder).map_or(0, Iterator::count);
        // A cache of its own per fetch: the one before may still be closing its folder.
        let caches = std::cell::Cell::new(0_u32);
        let fetch = |copy: &CloudCopy, stop: &StopSignal| {
            caches.set(caches.get() + 1);
            let dir = rig.dir.join(&format!("other-{}", caches.get()));
            let cache = Cache::open(dir, ByteSize::from_gib(1), Arc::new(QpcClock));
            let (source, stream) = open(&rig.target, &cache, (2, copy), FAST, env_with_lanes(2));
            fetch_whole((&source, &stream), copy, &dest, stop, &|_, _| {})
        };

        let stop = StopSignal::new();
        stop.stop();
        assert!(matches!(fetch(&rig.copy, &stop), Err(FetchError::Stopped)));
        assert_eq!(left(), 0, "stopped");

        // The same object under another modified time and hash: the bytes are not this copy's.
        let mut other = rig.copy.clone();
        other.crc64nvme = Some(1);
        assert!(matches!(fetch(&other, &StopSignal::new()), Err(FetchError::WrongCopy)));
        assert_eq!(left(), 0, "wrong bytes");

        rig.slow.fail_reads(Some(crate::target::Problem::KeysRefused));
        let refused = fetch(&rig.copy, &StopSignal::new());
        let Err(FetchError::Read(sentence)) = refused else { panic!("{refused:?}") };
        assert!(sentence.contains("refused the access"), "{sentence}");
        assert_eq!(left(), 0, "refused");
    }
}
