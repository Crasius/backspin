//! The cold tier: encoded derived results on disk (thumbnails, timeline strips, waveform peaks), so
//! a restart or scrolling back reads a file instead of decoding the clip again. Time comes from the
//! [`Clock`], and writes go through a writer thread of their own.
//!
//! - One file per key under the root the app passes (its cache folder, rule `desktop`), named by a
//!   64-bit FNV-1a hash of the key. The file starts with [`MAGIC`], the user's format version and
//!   the key, so a hash collision reads as a miss and a file of another version or a damaged one is
//!   deleted when it is read.
//! - Reads are synchronous and belong on a background job; a hit marks the file used by setting
//!   its modification time. Writes go to the writer thread, which writes a temp file, renames it
//!   into place and then holds the folder to [`COLD_BUDGET_BYTES`], least recently used first.
//! - The cache is an optimisation: a failed write leaves the entry absent and counts under
//!   [`ColdTier::failed_writes`] for the frame stats overlay; the next miss derives it again.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use bsp_model::time::Clock;

/// Disk budget of the cold tier for every kind together. Our own number: about 40,000
/// thumbnails at 12 KiB, a 20 min recording's strips several times over.
pub const COLD_BUDGET_BYTES: u64 = 512 * 1024 * 1024;

/// The first bytes of every cold file.
pub const MAGIC: &[u8; 8] = b"BSPCOLD\n";
/// Magic, version, key length.
const HEADER_BYTES: usize = 16;
/// A temp file this old belongs to a write that never finished (the app ended mid-write).
const STALE_TEMP: Duration = Duration::from_secs(60);
const ENTRY_EXTENSION: &str = "bin";
const TEMP_EXTENSION: &str = "tmp";

/// The disk tier and its writer thread. Dropping it lets the writer finish the queued writes.
pub struct ColdTier {
    store: Arc<Store>,
    writes: Option<Sender<Write>>,
    writer: Option<JoinHandle<()>>,
}

enum Write {
    Entry { key: String, bytes: Vec<u8> },
    Flush(Sender<()>),
}

impl ColdTier {
    /// Opens the tier under `root` for entries of format `version` and holds the folder to
    /// `budget` bytes now and after each write.
    pub fn open(
        root: PathBuf,
        version: u32,
        budget: u64,
        clock: Arc<dyn Clock>,
    ) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        let store = Arc::new(Store {
            #[cfg(any(test, feature = "test-support"))]
            _folder: bsp_model::scratch::Folder::around(&root),
            root,
            version,
            budget,
            clock,
            bytes: AtomicU64::new(0),
            failed_writes: AtomicUsize::new(0),
        });
        store.enforce_budget();
        let (sender, queue) = mpsc::channel::<Write>();
        let writer_store = store.clone();
        let thread =
            std::thread::Builder::new().name("ui-cold-writer".to_owned()).spawn(move || {
                crate::platform::lower_thread_priority();
                for write in queue {
                    match write {
                        Write::Entry { key, bytes } => writer_store.write(&key, &bytes),
                        Write::Flush(done) => {
                            // The flusher may have stopped waiting; then nobody needs the answer.
                            let _flusher_gone = done.send(());
                        }
                    }
                }
            })?;
        Ok(Self { store, writes: Some(sender), writer: Some(thread) })
    }

    /// The entry under `key`, if the disk holds a valid one. Blocking file I/O: call it from a
    /// background job.
    pub fn read(&self, key: &str) -> Option<Vec<u8>> {
        self.store.read(key)
    }

    /// Queues `bytes` as the entry under `key`; the writer thread writes it.
    pub fn write(&self, key: String, bytes: Vec<u8>) {
        self.send(Write::Entry { key, bytes });
    }

    /// Blocks until the writer thread answers that every write queued before this call is done;
    /// false when the writer is gone. It has no bound, so only tests call it.
    pub fn flush(&self) -> bool {
        let (done, flushed) = mpsc::channel();
        self.send(Write::Flush(done));
        flushed.recv().is_ok()
    }

    /// Bytes on disk after the last write or budget pass.
    pub fn bytes(&self) -> u64 {
        self.store.bytes.load(Ordering::Relaxed)
    }

    /// Writes that failed since the tier opened (a full disk, a locked file).
    pub fn failed_writes(&self) -> usize {
        self.store.failed_writes.load(Ordering::Relaxed)
    }

    fn send(&self, write: Write) {
        let is_sent = self.writes.as_ref().is_some_and(|writes| writes.send(write).is_ok());
        if !is_sent {
            self.store.failed_writes.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Drop for ColdTier {
    fn drop(&mut self) {
        self.writes = None;
        if let Some(writer) = self.writer.take() {
            // A writer that panicked has nothing left to finish.
            let _panicked = writer.join();
        }
    }
}

struct Store {
    /// A test's folder goes after the writer, which would write into it again.
    #[cfg(any(test, feature = "test-support"))]
    _folder: Option<bsp_model::scratch::Folder>,
    root: PathBuf,
    version: u32,
    budget: u64,
    clock: Arc<dyn Clock>,
    bytes: AtomicU64,
    failed_writes: AtomicUsize,
}

/// What a cold file holds for the key asked for.
#[derive(Debug, PartialEq, Eq)]
enum Decoded<'a> {
    Payload(&'a [u8]),
    /// Another key with the same hash: a miss; the file stays.
    OtherKey,
    /// Damaged, foreign or of another version: the file goes.
    Invalid,
}

impl Store {
    fn path(&self, key: &str, extension: &str) -> PathBuf {
        self.root.join(format!("{:016x}.{extension}", fnv1a(key.as_bytes())))
    }

    fn read(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.path(key, ENTRY_EXTENSION);
        let data = fs::read(&path).ok()?;
        match decode(&data, self.version, key) {
            Decoded::Payload(payload) => {
                self.mark_used(&path);
                Some(payload.to_vec())
            }
            Decoded::OtherKey => None,
            Decoded::Invalid => {
                // Another reader may have removed it first; either way it is gone.
                let _already_gone = fs::remove_file(&path);
                None
            }
        }
    }

    fn mark_used(&self, path: &Path) {
        // A file the OS keeps locked keeps its old time and leaves earlier: harmless.
        let _locked =
            File::options().write(true).open(path).and_then(|file| file.set_modified(self.now()));
    }

    fn write(&self, key: &str, payload: &[u8]) {
        let temp = self.path(key, TEMP_EXTENSION);
        let path = self.path(key, ENTRY_EXTENSION);
        let written = fs::write(&temp, encode(self.version, key, payload))
            .and_then(|()| fs::rename(&temp, &path))
            .and_then(|()| File::options().write(true).open(&path))
            .and_then(|file| file.set_modified(self.now()));
        if written.is_err() {
            self.failed_writes.fetch_add(1, Ordering::Relaxed);
            let _never_written = fs::remove_file(&temp);
        }
        self.enforce_budget();
    }

    /// Deletes stale temp files, then the least recently used entries while the folder is over
    /// the budget.
    fn enforce_budget(&self) {
        let Ok(listing) = fs::read_dir(&self.root) else {
            return;
        };
        let now = self.now();
        let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        for item in listing.flatten() {
            let path = item.path();
            let Ok(meta) = item.metadata() else { continue };
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            match path.extension().and_then(|extension| extension.to_str()) {
                Some(ENTRY_EXTENSION) => entries.push((path, meta.len(), modified)),
                Some(TEMP_EXTENSION)
                    if now.duration_since(modified).is_ok_and(|age| age > STALE_TEMP) =>
                {
                    let _already_gone = fs::remove_file(&path);
                }
                _ => {}
            }
        }
        entries.sort_by_key(|(_, _, modified)| *modified);
        let mut total: u64 = entries.iter().map(|(_, len, _)| len).sum();
        for (path, len, _) in &entries {
            if total <= self.budget {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= len;
            }
        }
        self.bytes.store(total, Ordering::Relaxed);
    }

    fn now(&self) -> SystemTime {
        let millis = u64::try_from(self.clock.wall_now().as_unix_millis()).unwrap_or(0);
        SystemTime::UNIX_EPOCH + Duration::from_millis(millis)
    }
}

fn encode(version: u32, key: &str, payload: &[u8]) -> Vec<u8> {
    let key_len = u32::try_from(key.len()).unwrap_or(u32::MAX);
    let mut data = Vec::with_capacity(HEADER_BYTES + key.len() + payload.len());
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&version.to_le_bytes());
    data.extend_from_slice(&key_len.to_le_bytes());
    data.extend_from_slice(key.as_bytes());
    data.extend_from_slice(payload);
    data
}

fn decode<'a>(data: &'a [u8], version: u32, key: &str) -> Decoded<'a> {
    let word = |at: usize| -> Option<u32> {
        let bytes = data.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    if data.get(..MAGIC.len()) != Some(MAGIC.as_slice()) || word(8) != Some(version) {
        return Decoded::Invalid;
    }
    let Some(key_len) = word(12).and_then(|len| usize::try_from(len).ok()) else {
        return Decoded::Invalid;
    };
    let key_end = HEADER_BYTES.saturating_add(key_len);
    let (Some(stored_key), Some(payload)) = (data.get(HEADER_BYTES..key_end), data.get(key_end..))
    else {
        return Decoded::Invalid;
    };
    if stored_key == key.as_bytes() { Decoded::Payload(payload) } else { Decoded::OtherKey }
}

/// 64-bit FNV-1a: stable across builds and platforms, unlike std's hasher.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

    use super::{ColdTier, Decoded, decode, encode};

    /// A fresh folder of this test under the system temp folder.
    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("bsp-cold-{name}-{}", std::process::id()));
        // A leftover of an earlier run would change the counts.
        let _absent = std::fs::remove_dir_all(&root);
        root
    }

    fn clock() -> ManualClock {
        ManualClock::new(Timestamp::default(), WallTime::from_unix_millis(1_794_000_000_000))
    }

    #[test]
    fn an_entry_reads_back_and_another_version_drops_it() {
        let root = folder("roundtrip");
        let tier = ColdTier::open(root.clone(), 1, 1 << 20, Arc::new(clock())).expect("opens");
        tier.write("thumb/clip-1".to_owned(), vec![1, 2, 3]);
        assert!(tier.flush());
        assert_eq!(tier.read("thumb/clip-1"), Some(vec![1, 2, 3]));
        assert_eq!(tier.read("thumb/clip-2"), None);
        drop(tier);
        let newer = ColdTier::open(root.clone(), 2, 1 << 20, Arc::new(clock())).expect("opens");
        assert_eq!(newer.read("thumb/clip-1"), None, "another version is a miss");
        assert_eq!(std::fs::read_dir(&root).expect("listed").count(), 0, "and its file is gone");
        drop(newer);
        let _cleaned = std::fs::remove_dir_all(root);
    }

    #[test]
    fn damaged_and_colliding_files_never_read_as_entries() {
        let data = encode(3, "strip/a", b"payload");
        assert_eq!(decode(&data, 3, "strip/a"), Decoded::Payload(b"payload"));
        assert_eq!(decode(&data, 3, "strip/b"), Decoded::OtherKey);
        assert_eq!(decode(&data, 4, "strip/a"), Decoded::Invalid);
        assert_eq!(decode(data.get(..12).expect("short"), 3, "strip/a"), Decoded::Invalid);
        assert_eq!(decode(b"BSPCOLD\n\x03\0\0\0\xff\xff\xff\xff", 3, "x"), Decoded::Invalid);
    }

    #[test]
    fn the_least_recently_used_entry_leaves_beyond_the_budget() {
        let root = folder("budget");
        let clock = clock();
        let entry_bytes = u64::try_from(encode(1, "k/a", &[0; 100]).len()).expect("small");
        let tier = ColdTier::open(root.clone(), 1, 3 * entry_bytes, Arc::new(clock.clone()))
            .expect("opens");
        for key in ["k/a", "k/b", "k/c"] {
            tier.write(key.to_owned(), vec![0; 100]);
            assert!(tier.flush());
            clock.advance(TimeSpan::from_secs(10));
        }
        assert!(tier.read("k/a").is_some(), "a is now the most recently used");
        clock.advance(TimeSpan::from_secs(10));
        tier.write("k/d".to_owned(), vec![0; 100]);
        assert!(tier.flush());
        assert_eq!(tier.read("k/b"), None, "b, used longest ago, left");
        assert!(tier.read("k/a").is_some() && tier.read("k/c").is_some());
        assert_eq!((tier.bytes(), tier.failed_writes()), (3 * entry_bytes, 0));
        drop(tier);
        let _cleaned = std::fs::remove_dir_all(root);
    }
}
