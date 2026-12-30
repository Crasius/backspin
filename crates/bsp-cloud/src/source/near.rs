//! [`Near`]: a clip only at its place as a file of the very program that fetches it. A public link's
//! files are made from one (`bsp_storage`); the app reads the same parts from its own process.
//!
//! A thread hands the source every map of the stream, and at last why it ended. Dropping the clip
//! closes the stream, and the thread ends with it.

use std::io;
use std::path::Path;
use std::sync::Arc;

use bsp_media::held::{HeldSetup, HeldSource, HeldStream};
use bsp_media::{ByteSource, SourceIdentity};
use bsp_model::time::TimeSpan;

use super::{Stream, StreamedClip, identity_of};

/// The longest a read waits without a word of the stream (our own): it gives up a target by itself
/// before (`super::StreamSetup::patience`).
const DEADLINE: TimeSpan = TimeSpan::from_secs(15);

/// A stream's clip (module doc).
pub struct Near {
    source: HeldSource,
    stream: Stream,
    handle: HeldStream,
}

impl Near {
    /// The clip of `stream`, which is one of `clip`; `path` is where it would lie on this PC.
    pub fn of(stream: Stream, clip: &StreamedClip<'_>, path: &Path) -> io::Result<Self> {
        let identity = identity_of(clip.copy).ok_or(io::ErrorKind::InvalidInput)?;
        let (asked, told) = (stream.clone(), stream.clone());
        let (source, handle) = HeldSource::open(HeldSetup {
            folder: stream.folder().to_path_buf(),
            len: stream.len(),
            identity,
            path: path.to_path_buf(),
            deadline: DEADLINE,
            clock: Arc::clone(stream.clock()),
            want: Arc::new(move |want| asked.want(want)),
            wake: Arc::new(|| {}),
        });
        let clip = Self { source, stream, handle };
        let held = clip.handle.clone();
        std::thread::Builder::new().name("cloud-near".to_owned()).spawn(move || {
            let ended = told.tell(&|map| held.came(map));
            held.lose(ended.map(|why| why.sentence().source()));
        })?;
        Ok(clip)
    }

    /// What the reader waits for and what is here.
    pub fn handle(&self) -> &HeldStream {
        &self.handle
    }
}

impl ByteSource for Near {
    fn len(&self) -> u64 {
        self.source.len()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.source.read_at(offset, buf)
    }
    fn will_read(&self, offset: u64) {
        self.source.will_read(offset);
    }
    fn identity(&self) -> &SourceIdentity {
        self.source.identity()
    }
    fn path(&self) -> &Path {
        self.source.path()
    }
}

impl Drop for Near {
    fn drop(&mut self) {
        self.stream.close();
    }
}
