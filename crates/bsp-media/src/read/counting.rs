//! [`CountingSource`]: a [`ByteSource`] over bytes in memory for the tests of this crate and the
//! crates above it (rule `testing`, test-support). It stands in for a remote object: it logs
//! every range it serves, can wait before each read the way a ranged request does, and can fail
//! from an offset on the way a lost connection does. Only tests turn the feature on.

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::read::source::{ByteSource, SourceIdentity};

/// The ranges a [`CountingSource`] served, in order, and the offsets it was told a read would
/// come at ([`ByteSource::will_read`]); a handle that outlives the source.
#[derive(Clone, Default)]
pub struct ReadLog(Arc<Mutex<Vec<Range<u64>>>>, Arc<Mutex<Vec<u64>>>);

impl ReadLog {
    /// Every range served so far.
    pub fn reads(&self) -> Vec<Range<u64>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Every offset a hint named so far.
    pub fn hints(&self) -> Vec<u64> {
        self.1.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// How many reads were served.
    pub fn count(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// The end of the furthest range served; 0 before the first read.
    pub fn furthest(&self) -> u64 {
        self.reads().iter().map(|range| range.end).max().unwrap_or(0)
    }

    /// Forgets the reads and the hints so far.
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.1.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    fn push(&self, range: Range<u64>) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(range);
    }
}

/// Bytes in memory behind the [`ByteSource`] contract (module doc).
pub struct CountingSource {
    bytes: Vec<u8>,
    path: PathBuf,
    identity: SourceIdentity,
    delay: Duration,
    fails_from: u64,
    log: ReadLog,
}

impl CountingSource {
    /// A source of `bytes` with the identity `tag`, as a remote object has an entity tag.
    pub fn new(bytes: Vec<u8>, tag: &str) -> Self {
        Self {
            bytes,
            path: PathBuf::from("counting-source.mp4"),
            identity: SourceIdentity::new(tag.as_bytes()).expect("a short tag"),
            delay: Duration::ZERO,
            fails_from: u64::MAX,
            log: ReadLog::default(),
        }
    }

    /// Waits `delay` before every read.
    #[must_use]
    pub fn delayed(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// Fails every read that reaches `offset` or beyond.
    #[must_use]
    pub fn failing_from(mut self, offset: u64) -> Self {
        self.fails_from = offset;
        self
    }

    /// The log of this source's reads.
    pub fn log(&self) -> ReadLog {
        self.log.clone()
    }
}

impl ByteSource for CountingSource {
    fn len(&self) -> u64 {
        u64::try_from(self.bytes.len()).unwrap_or(u64::MAX)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if !self.delay.is_zero() {
            #[expect(
                clippy::disallowed_methods,
                reason = "a test source waits like a ranged request; a few milliseconds a read"
            )]
            std::thread::sleep(self.delay);
        }
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(self.bytes.len());
        let end = start.saturating_add(buf.len()).min(self.bytes.len());
        let served = self.bytes.get(start..end).unwrap_or_default();
        let range = offset..offset.saturating_add(u64::try_from(served.len()).unwrap_or(0));
        self.log.push(range.clone());
        if range.end > self.fails_from {
            return Err(io::Error::other("the test source lost its connection"));
        }
        if let Some(target) = buf.get_mut(..served.len()) {
            target.copy_from_slice(served);
        }
        Ok(served.len())
    }

    fn will_read(&self, offset: u64) {
        self.log.1.lock().unwrap_or_else(PoisonError::into_inner).push(offset);
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn path(&self) -> &Path {
        &self.path
    }
}
