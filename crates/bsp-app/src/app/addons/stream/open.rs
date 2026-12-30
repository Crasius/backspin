//! Opening a clip a storage serves for the player ([`open`]): `OpenStream` on the storage's link,
//! its `Opened` answer checked, the tracks' sources built and the stored layout read. It blocks
//! on the storage's answer, so it runs on a worker, never on the UI thread.
//!
//! - **What is held** ([`Streamed::held`]): the first track's map of what is here, for the timeline's
//!   buffered band.
//! - **Two tracks** (`Playback::TwoTracks`: a platform's video and audio renditions). Each track is
//!   a file of its own: its own source, folder and stored layout. The player gets them as
//!   `ClipSource::TwoFiles` in the order the storage named them and joins them on one clock
//!   (`ui_player`'s `decode::clip`); the stream's state is the worse of the two, so either track's
//!   wait shows as buffering and either's loss as lost.
//! - **One stream a clip** ([`Again`]): what else reads the open clip (the strip of a clip that
//!   left before strips were kept, `super::strip`) reads the player's own sources, so the storage
//!   opens one stream for it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};

use bsp_i18n::{Kept, kept};
use bsp_ipc::storage::message::stream::MAX_TRACKS;
use bsp_ipc::storage::message::{ToStorage, Track, Want};
use bsp_media::held::{self, HeldSetup, HeldSource, HeldState, HeldStream, Spans, Wake};
use bsp_media::{ByteSource, Layout, SourceIdentity};
use bsp_model::time::{Clock, TimeSpan};
use bsp_store::library::ClipEntry;
use ui_player::{ClipSource, FileBytes};

use super::super::link::{Link, LinkState, Opened, time_left};

/// How long the opener waits for the link, and for the add-on's answer (our own).
const ANSWER_WAIT: TimeSpan = TimeSpan::from_secs(15);
/// The longest a read waits without a word of the storage before the stream counts as lost (our own):
/// it says something every second while bytes come (`bsp_cloud::source`).
pub const DEADLINE: TimeSpan = TimeSpan::from_secs(15);

/// A clip ready for `Player::open_source`, with the handle on its stream.
pub struct Prepared {
    pub clip: ClipSource,
    pub stream: Streamed,
    /// The same sources for a second reader (module doc, One stream a clip).
    pub again: Again,
}

/// A track's source read by the player and by [`Again`]'s reader.
struct Shared(Arc<HeldSource>);

impl ByteSource for Shared {
    fn len(&self) -> u64 {
        self.0.len()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_at(offset, buf)
    }
    fn will_read(&self, offset: u64) {
        self.0.will_read(offset);
    }
    fn identity(&self) -> &SourceIdentity {
        self.0.identity()
    }
    fn path(&self) -> &Path {
        self.0.path()
    }
}

/// The sources of an open stream once more (module doc, One stream a clip). A read through
/// them moves what is fetched next like a seek of the player's, so a second reader waits
/// for [`Again::wait_held`].
#[derive(Clone)]
pub struct Again {
    files: Vec<(Arc<HeldSource>, Option<Layout>)>,
    first: Option<HeldStream>,
}

impl Again {
    /// The clip for a second reader; `None` for a stream without tracks.
    pub fn clip(&self) -> Option<ClipSource> {
        clip_of(self.files.clone())
    }

    /// Blocks until the whole first track is here, so reads fetch nothing. The sentence why the
    /// stream no longer reads.
    pub fn wait_held(&self) -> Result<(), String> {
        self.first.as_ref().ok_or_else(|| "the copy has no track".to_owned())?.wait_held()
    }
}

/// The player's clip of `files`, in the order the add-on named them.
fn clip_of(files: Vec<(Arc<HeldSource>, Option<Layout>)>) -> Option<ClipSource> {
    let mut files: Vec<FileBytes> = files
        .into_iter()
        .map(|(source, layout)| FileBytes { source: Box::new(Shared(source)), layout })
        .collect();
    match files.len() {
        1 => files.pop().map(|FileBytes { source, layout }| ClipSource::Bytes { source, layout }),
        _ => <[FileBytes; 2]>::try_from(files).ok().map(|two| ClipSource::TwoFiles(Box::new(two))),
    }
}

/// The host's handle on an open stream: its state for the Viewer, and its close.
pub struct Streamed {
    link: Arc<Link>,
    stream: u32,
    tracks: Vec<HeldStream>,
}

impl Streamed {
    /// The worst state of its tracks.
    pub fn state(&self) -> HeldState {
        let states = self.tracks.iter().map(HeldStream::state);
        states
            .max_by_key(|state| match state {
                HeldState::Ready => 0,
                HeldState::Buffering => 1,
                HeldState::Lost => 2,
            })
            .unwrap_or(HeldState::Lost)
    }

    /// Why its add-on lost the stream, once it said so.
    pub fn why_lost(&self) -> Option<String> {
        self.tracks.iter().find_map(HeldStream::why_lost)
    }

    /// The parts of the clip that are here and their version (module doc, What is held).
    pub fn held(&self) -> Option<(u64, Spans)> {
        self.tracks.first()?.held()
    }

    #[cfg(test)]
    pub fn tracks(&self) -> &[HeldStream] {
        &self.tracks
    }

    /// Ends the stream here and at the add-on; the player closes its clip first.
    pub fn close(self) {
        self.tracks.iter().for_each(HeldStream::close);
        self.link.board().streams.retain(|(open, _)| *open != self.stream);
        // An add-on that is gone has nothing to close.
        let _gone = self.link.send(&ToStorage::CloseStream { stream: self.stream });
    }
}

/// Waits until `link` is ready, dialling again when it is gone; the sentence why not.
fn ready(link: &Link, clock: &dyn Clock) -> Result<(), Kept> {
    link.redial();
    match link.settled(clock, ANSWER_WAIT) {
        LinkState::Ready => Ok(()),
        LinkState::Refused(why) | LinkState::Gone(why) => Err(why),
        LinkState::Connecting => Err(kept!("stream.no_answer", name = link.storage.name.as_str())),
    }
}

/// The add-on's answer to `OpenStream`; `None` when none came within [`ANSWER_WAIT`] on `clock`.
fn answer_of(answered: &mpsc::Receiver<Opened>, clock: &dyn Clock) -> Option<Opened> {
    let due = clock.now() + ANSWER_WAIT;
    loop {
        match answered.recv_timeout(time_left(clock, due)?) {
            Ok(opened) => return Some(opened),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Opens `entry`'s copy on `link` as stream `stream` (module doc); `near` for a preview, whose
/// add-on then fetches near what it reads and never the clip whole.
pub fn open(
    link: &Arc<Link>,
    (stream, near): (u32, bool),
    entry: &ClipEntry,
    (clock, wake): (&Arc<dyn Clock>, &Wake),
) -> Result<Prepared, Kept> {
    ready(link, &**clock)?;
    let (answer, answered) = mpsc::channel();
    link.board().opening.push((stream, answer));
    let clip = entry.id.to_string();
    link.send(&ToStorage::OpenStream { stream, clip, near })?;
    let tracks = match answer_of(&answered, &**clock) {
        Some(Ok(tracks)) => tracks,
        Some(Err((sentence, _retry))) => return Err(sentence),
        None => {
            link.board().opening.retain(|(open, _)| *open != stream);
            return Err(kept!("stream.too_slow", name = link.storage.name.as_str()));
        }
    };
    let built = build(link, stream, entry, (clock, wake), &tracks);
    if built.is_err() {
        let _gone = link.send(&ToStorage::CloseStream { stream });
    }
    built
}

fn build(
    link: &Arc<Link>,
    stream: u32,
    entry: &ClipEntry,
    (clock, wake): (&Arc<dyn Clock>, &Wake),
    tracks: &[Track],
) -> Result<Prepared, Kept> {
    let malformed = || kept!("stream.malformed", name = link.storage.name.as_str());
    if tracks.is_empty() || tracks.len() > MAX_TRACKS {
        return Err(malformed());
    }
    let mut files = Vec::with_capacity(tracks.len());
    let mut handles = Vec::with_capacity(tracks.len());
    for (index, track) in (0_u32..).zip(tracks) {
        let identity = SourceIdentity::new(track.identity.as_bytes()).ok_or_else(malformed)?;
        let layout = track.layout.as_ref().map(|path| read_layout(Path::new(path), &identity));
        // Weak: the link holds the stream, and the stream says through it what it wants.
        let asked = Arc::downgrade(link);
        let (source, handle) = HeldSource::open(HeldSetup {
            folder: PathBuf::from(&track.folder),
            len: track.len,
            identity,
            path: entry.video_path.clone(),
            deadline: DEADLINE,
            clock: Arc::clone(clock),
            want: Arc::new(move |want| {
                let want = ToStorage::ReadStream { stream, track: index, want: as_said(want) };
                if let Some(Err(error)) = asked.upgrade().map(|link| link.send(&want)) {
                    // A link that ended loses the stream itself.
                    tracing::debug!("A clip's reader was not heard: {}", error.source());
                }
            }),
            wake: Arc::clone(wake),
        });
        handles.push(handle);
        files.push((Arc::new(source), layout.transpose()?));
    }
    let mut board = link.board();
    board.streams.push((stream, handles.clone()));
    let is_ready = matches!(board.state, Some(LinkState::Ready));
    drop(board);
    if !is_ready {
        // The link ended since the answer came: no word comes to these readers.
        for track in &handles {
            track.lose(None);
        }
    }
    let again = Again { files, first: handles.first().cloned() };
    let streamed = Streamed { link: Arc::clone(link), stream, tracks: handles };
    let clip = again.clip().ok_or_else(malformed)?;
    Ok(Prepared { clip, stream: streamed, again })
}

/// What a reader wants, as the storage hears it.
const fn as_said(want: held::Want) -> Want {
    match want {
        held::Want::At { offset } => Want::At { offset },
        held::Want::Waits { offset, len } => Want::Waits { offset, len },
        held::Want::Gone { stretch, number } => Want::Gone { stretch, number },
    }
}

/// The stored layout of a track in the file at `path`, which is of its object `identity`.
fn read_layout(path: &Path, identity: &SourceIdentity) -> Result<Layout, Kept> {
    let failed = |what: String| kept!("stream.no_layout", what = what);
    let bytes = std::fs::read(path).map_err(|error| failed(error.to_string()))?;
    let layout = Layout::decode(&bytes).map_err(|error| failed(error.to_string()))?;
    Ok(layout.bound_to(identity.clone()))
}
