//! [`ByteSource`]: where the reader's bytes come from. A clip on this PC is a [`FileSource`]; a
//! clip only in the cloud is a source `bsp-cloud` builds over ranged reads
//! (`docs/architecture.md`, Playing from the bucket), which this crate never names.
//!
//! - **Positioned reads only.** The reader asks for a range by offset and keeps no position, so
//!   one source serves the video and the audio tracks interleaved, and a remote source maps each
//!   range onto its blocks.
//! - **Waiting is the source's business.** [`ByteSource::read_at`] may block until the bytes are
//!   there (a block still in flight). Every caller is a worker thread: the player's decode thread,
//!   a scan, a trim. A source that waits knows it does, so the "buffering" the user sees comes
//!   from the source's own state, which its builder keeps a handle on; the reader carries no
//!   signal for it.
//! - **Hints.** [`ByteSource::will_read`] says where a read comes next, before it comes: the
//!   player's decode thread names the first sample of the picture and of the sound after a seek.
//!   A source that fetches from far away starts on it at once, so the two files of a clip
//!   (`Mp4File::join`) fetch side by side and a seek waits for the slower, not for both in turn.
//! - **Identity.** [`SourceIdentity`] names the object's content as far as the source can tell:
//!   two sources with the same identity and length serve the same bytes, and a replaced object
//!   has another one. A [`Layout`](super::Layout) is bound to it, so a layout walked from one
//!   object never opens another.
//! - **Errors** are `io::Error`: [`Mp4File`](super::Mp4File) wraps them with
//!   [`ByteSource::path`], the path the app shows with the error.

use std::fs::File;
use std::io;
use std::os::windows::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::error::{MediaError, Result};

/// A readable object of a fixed length: a file, or a remote object behind ranged reads.
///
/// `Send + Sync`, because an opened file moves to the thread that reads it and its samples are
/// read through a shared reference.
pub trait ByteSource: Send + Sync {
    /// The object's length in bytes. It never changes while the source lives.
    fn len(&self) -> u64;

    /// Whether the object holds no byte.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads bytes at `offset` into `buf` and returns how many, like
    /// [`FileExt::seek_read`]: fewer than `buf.len()` is no error, and 0 means `offset` is at or
    /// past the end. It may block until the bytes are there and allocates nothing.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;

    /// A hint that a read at `offset` comes soon (module doc, Hints). It never blocks; a file
    /// ignores it.
    fn will_read(&self, _offset: u64) {}

    /// What tells this object from one that replaced it (module doc, Identity).
    fn identity(&self) -> &SourceIdentity;

    /// The path errors name: the file, or where a clip only in the cloud would lie on this PC.
    fn path(&self) -> &Path;
}

/// An opaque name for an object's content, compared for equality only: a file's length and
/// times, a remote object's entity tag.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceIdentity(Box<[u8]>);

impl SourceIdentity {
    /// The longest identity a [`Layout`](super::Layout) stores. Our own bound: an entity tag is
    /// a few dozen bytes.
    pub const MAX_LEN: usize = 1024;

    /// An identity of `bytes`; `None` above [`SourceIdentity::MAX_LEN`].
    pub fn new(bytes: &[u8]) -> Option<Self> {
        (bytes.len() <= Self::MAX_LEN).then(|| Self(bytes.into()))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// A file on this PC, read with positioned reads on one handle.
///
/// Its identity is the file's length, creation time and last write time as Windows reports them
/// at the open. A file rewritten in place to the same length within the clock's resolution keeps
/// its identity; nothing here writes a clip that way (clips and trims are written to a new file).
pub struct FileSource {
    file: File,
    path: PathBuf,
    len: u64,
    identity: SourceIdentity,
}

impl FileSource {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| MediaError::io("open", path, e))?;
        Self::of(file, path)
    }

    /// The open `file`, which lay at `path`: another one may have that name by now.
    pub fn of(file: File, path: &Path) -> Result<Self> {
        let metadata = file.metadata().map_err(|e| MediaError::io("read", path, e))?;
        let len = metadata.len();
        let mut identity = [0; 24];
        let fields = [len, metadata.creation_time(), metadata.last_write_time()];
        for (slot, field) in identity.as_chunks_mut::<8>().0.iter_mut().zip(fields) {
            *slot = field.to_be_bytes();
        }
        let identity = SourceIdentity(identity.into());
        Ok(Self { file, path: path.to_path_buf(), len, identity })
    }
}

impl ByteSource for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.file.seek_read(buf, offset)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

/// Fills `buf` from `offset`; an object that ends before it is an `UnexpectedEof`.
pub(super) fn read_exact_at(
    source: &dyn ByteSource,
    mut buf: &mut [u8],
    mut offset: u64,
) -> Result<()> {
    while !buf.is_empty() {
        let n = match source.read_at(offset, buf) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => Ok(n),
            Err(error) => Err(error),
        }
        .map_err(|e| MediaError::io("read", source.path(), e))?;
        buf = buf.get_mut(n..).unwrap_or_default();
        offset = offset.saturating_add(u64::try_from(n).unwrap_or(0));
    }
    Ok(())
}
