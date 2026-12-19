//! [`ClipSource`]: what the player opens. A clip on this PC is a path; a clip only in the cloud
//! is a byte source the app builds and passes in (`docs/architecture.md`, Playing from the
//! bucket), so this crate reads a remote clip without naming the code that fetches it.
//!
//! - **Who reads.** The decode thread opens the source and reads every sample; the UI thread
//!   never calls it. A source that waits for its bytes (a block in flight) so holds the picture,
//!   never a frame of the UI: the clip stays loading until its index is there, and a paused or
//!   playing clip keeps its frame until the next sample arrives.
//! - **Buffering and loss are the source's to tell.** The player cannot tell a slow read from a
//!   slow decode. The app keeps a handle on the source it built and shows "buffering" or the
//!   connection's message from the source's own state. A read that fails at the open fails the
//!   clip with its reason; a sample whose bytes do not read later fails it too (`video`, Errors),
//!   so a source that lost its object shows no further picture, never one of another object.
//! - **Closing.** Dropping the player does not interrupt a read in flight: the thread ends when
//!   the read returns (`decode`, Closing), and the source goes with it.
//! - **A recording's layout.** A fragmented recording opens by a read per fragment; the app
//!   passes the stored [`Layout`] with the source and the open reads nothing. A layout of another
//!   object fails the open as a damaged clip: the object was replaced.
//! - **Two files** ([`ClipSource::TwoFiles`]). A platform that streams the picture and the sound
//!   apart (a DASH rendition each) hands two sources, one per file, in either order. The two open
//!   at once, each on a thread of its own, so a slow index costs the slower of the two and not
//!   their sum; then `bsp_media::Mp4File::join` makes one clip of them. From there on the player
//!   plays it as one file: one clock (the sound's, as for any clip), one seek that places the
//!   picture and the sound, and a read of either that waits holds the picture as above. A file that
//!   holds no track the player decodes fails the open as unsupported: the add-on chose a rendition
//!   it should not have (`bsp_media::Rendition::probe`).

use std::path::PathBuf;

use bsp_media::{ByteSource, Layout, MediaError, Mp4File};

/// One file of a clip as bytes from elsewhere, with its stored layout when there is one.
pub struct FileBytes {
    pub source: Box<dyn ByteSource>,
    pub layout: Option<Layout>,
}

impl FileBytes {
    fn open(self) -> Result<Mp4File, MediaError> {
        match self.layout {
            Some(layout) => Mp4File::from_layout(self.source, &layout),
            None => Mp4File::from_source(self.source),
        }
    }
}

/// A clip to open (module doc).
pub enum ClipSource {
    /// A clip file on this PC.
    File(PathBuf),
    /// The clip's bytes from elsewhere, with the layout of the object when one is stored.
    Bytes { source: Box<dyn ByteSource>, layout: Option<Layout> },
    /// A clip of two files, the picture in one and the sound in the other (module doc).
    TwoFiles(Box<[FileBytes; 2]>),
}

impl ClipSource {
    /// Opens the clip; off the UI thread, since it reads.
    pub(crate) fn open(self) -> Result<Mp4File, MediaError> {
        match self {
            Self::File(path) => Mp4File::open(&path),
            Self::Bytes { source, layout } => FileBytes { source, layout }.open(),
            Self::TwoFiles(parts) => {
                let [first, second] = *parts;
                let (first, second) = std::thread::scope(|scope| {
                    let second = std::thread::Builder::new()
                        .name("player-open".to_owned())
                        .spawn_scoped(scope, move || second.open());
                    let first = first.open();
                    let second = match second {
                        Ok(handle) => handle.join().unwrap_or_else(|_| {
                            Err(MediaError::InvalidInput("the open of the second file failed"))
                        }),
                        Err(error) => Err(MediaError::Io {
                            action: "open",
                            path: PathBuf::new(),
                            source: error,
                        }),
                    };
                    (first, second)
                });
                let (first, second) = (first?, second?);
                if first.tracks().is_empty() || second.tracks().is_empty() {
                    return Err(MediaError::Unsupported("a file of no track the player decodes"));
                }
                first.join(second)
            }
        }
    }
}
