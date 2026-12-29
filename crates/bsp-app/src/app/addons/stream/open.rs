//! Opening a clip an add-on serves for the player ([`open`]): `OpenStream` on the add-on's link,
//! its `Opened` answer checked, the tracks' sources built and the stored layout read. It blocks
//! on the add-on's answer, so it runs on a worker, never on the UI thread.
//!
//! - **The window by time** (requirement b): [`window_blocks`] sizes a track's block buffer from
//!   the clip's bitrate, so a fast clip gets the read-ahead its decoder needs and a slow one no
//!   more memory than two blocks.
//! - **What is held** ([`Streamed::held`]): the first track's map of what its add-on holds, for
//!   the timeline's buffered band; a track without a map pipe has none.
//! - **Two tracks** (`Playback::TwoTracks`: a platform's video and audio renditions). Each track is
//!   a file of its own: its own source, block buffer, fetch threads and stored layout, read from
//!   its own layout pipe under its own index. The player gets them as `ClipSource::TwoFiles` in the
//!   order the add-on named them and joins them on one clock (`ui_player`'s `decode::clip`); the
//!   stream's state is the worse of the two, so either track's wait shows as buffering and either's
//!   loss as lost.
//! - **One stream a clip** ([`Again`]): what else reads the open clip (the strip of a clip that
//!   left before strips were kept, `super::strip`) reads the player's own sources, so the add-on
//!   opens one stream and keeps one cache folder for it.

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};

use bsp_i18n::{Kept, kept, t};
use bsp_ipc::data;
use bsp_ipc::storage::block::{ANSWER_HEAD, BLOCK, BLOCK_LEN, BlockRequest, BlockStatus};
use bsp_ipc::storage::message::stream::MAX_TRACKS;
use bsp_ipc::storage::message::{ToStorage, Track};
use bsp_media::{ByteSource, Layout, SourceIdentity};
use bsp_model::time::{Clock, TimeSpan};
use bsp_store::library::ClipEntry;
use ui_player::{ClipSource, FileBytes};

use super::super::link::{Link, LinkState, Opened, time_left};
use super::{PipeSource, PipeState, PipeStream, Setup};

/// How long the opener waits for the link, and for the add-on's answer (our own).
const ANSWER_WAIT: TimeSpan = TimeSpan::from_secs(15);
/// The longest round trip of a block before the stream counts as lost (our own: a 2 MiB block
/// over a slow line, with room).
pub const DEADLINE: TimeSpan = TimeSpan::from_secs(15);
/// The clip a track's window holds ahead of its slowest reader, by the tracks of the stream: one
/// file read at two places (a video and its sound, about 0.6 s apart) needs more than a track
/// read at one (our own, from 20 blocks at 400 Mbit/s).
const WINDOW_ONE: TimeSpan = TimeSpan::from_millis(800);
const WINDOW_EACH: TimeSpan = TimeSpan::from_millis(250);
/// Blocks a track's window holds at most (our own: 48 MiB).
const MAX_BLOCKS: usize = 24;

/// A clip ready for `Player::open_source`, with the handle on its stream.
pub struct Prepared {
    pub clip: ClipSource,
    pub stream: Streamed,
    /// The same sources for a second reader (module doc, One stream a clip).
    pub again: Again,
}

/// A track's source read by the player and by [`Again`]'s reader.
struct Shared(Arc<PipeSource>);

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
    fn path(&self) -> &std::path::Path {
        self.0.path()
    }
}

/// The sources of an open stream once more (module doc, One stream a clip). A read through
/// them moves the track's block window like a seek of the player's, so a second reader waits
/// for [`Again::wait_held`].
#[derive(Clone)]
pub struct Again {
    files: Vec<(Arc<PipeSource>, Option<Layout>)>,
    first: Option<PipeStream>,
}

impl Again {
    /// The clip for a second reader; `None` for a stream without tracks.
    pub fn clip(&self) -> Option<ClipSource> {
        clip_of(self.files.clone())
    }

    /// Blocks until the add-on holds the whole first track, so reads fetch nothing from its
    /// target; at once for a track without a map of what is held. The sentence why the stream no
    /// longer reads.
    pub fn wait_held(&self) -> Result<(), String> {
        self.first.as_ref().ok_or_else(|| "the copy has no track".to_owned())?.wait_held()
    }
}

/// The player's clip of `files`, in the order the add-on named them.
fn clip_of(files: Vec<(Arc<PipeSource>, Option<Layout>)>) -> Option<ClipSource> {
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
    tracks: Vec<PipeStream>,
}

impl Streamed {
    /// The worst state of its tracks.
    pub fn state(&self) -> PipeState {
        let states = self.tracks.iter().map(PipeStream::state);
        states
            .max_by_key(|state| match state {
                PipeState::Ready => 0,
                PipeState::Buffering => 1,
                PipeState::Lost => 2,
            })
            .unwrap_or(PipeState::Lost)
    }

    /// Why its add-on lost the stream, once it said so.
    pub fn why_lost(&self) -> Option<String> {
        self.tracks.iter().find_map(PipeStream::why_lost)
    }

    /// The parts of the clip the add-on holds and their version (module doc, What is held).
    pub fn held(&self) -> Option<(u64, super::held::Spans)> {
        self.tracks.first()?.held()
    }

    #[cfg(test)]
    pub fn tracks(&self) -> &[PipeStream] {
        &self.tracks
    }

    /// Ends the stream here and at the add-on; the player closes its clip first.
    pub fn close(self) {
        self.tracks.iter().for_each(PipeStream::close);
        self.link.board().streams.retain(|(open, _)| *open != self.stream);
        // An add-on that is gone has nothing to close.
        let _gone = self.link.send(&ToStorage::CloseStream { stream: self.stream });
    }
}

/// Blocks in a track's window for a clip of `bitrate` bits a second read as one of `tracks`
/// tracks (module doc).
pub fn window_blocks(bits_per_second: u64, tracks: usize) -> usize {
    let span = if tracks > 1 { WINDOW_EACH } else { WINDOW_ONE };
    let millis = u64::try_from(span.as_millis()).unwrap_or(0);
    let bytes = (bits_per_second / 8).saturating_mul(millis) / 1000;
    let blocks = usize::try_from(bytes.div_ceil(BLOCK)).unwrap_or(MAX_BLOCKS);
    (2 + blocks).min(MAX_BLOCKS)
}

/// A track's bitrate: its length over the clip's.
fn bits_per_second(len: u64, duration: TimeSpan) -> u64 {
    let millis = u64::try_from(duration.as_millis()).unwrap_or(0).max(1);
    len.saturating_mul(8000) / millis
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
    (clock, wake): (&Arc<dyn Clock>, &super::held::Wake),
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
    (clock, wake): (&Arc<dyn Clock>, &super::held::Wake),
    tracks: &[Track],
) -> Result<Prepared, Kept> {
    let malformed = || kept!("stream.malformed", name = link.storage.name.as_str());
    if tracks.is_empty() || tracks.len() > MAX_TRACKS || !tracks.iter().all(Track::is_well_formed) {
        return Err(malformed());
    }
    let mut files = Vec::with_capacity(tracks.len());
    let mut handles = Vec::with_capacity(tracks.len());
    for (index, track) in (0_u32..).zip(tracks) {
        let identity = SourceIdentity::new(track.identity.as_bytes()).ok_or_else(malformed)?;
        let rate = bits_per_second(track.len, entry.sidecar.duration);
        let setup = Setup {
            pipes: track.pipes.clone(),
            stream,
            track: index,
            len: track.len,
            identity,
            path: entry.video_path.clone(),
            blocks: window_blocks(rate, tracks.len()),
            deadline: DEADLINE,
            clock: Arc::clone(clock),
            wake: Arc::clone(wake),
        };
        let (source, handle) = PipeSource::open(setup).map_err(|error| {
            kept!("stream.unread", name = link.storage.name.as_str(), error = error.to_string())
        })?;
        handles.push(handle);
        let layout = match &track.layout_pipe {
            Some(pipe) => Some(read_layout(pipe, stream, index, track)?),
            None => None,
        };
        files.push((Arc::new(source), layout));
    }
    link.board().streams.push((stream, handles.clone()));
    let again = Again { files, first: handles.first().cloned() };
    let streamed = Streamed { link: Arc::clone(link), stream, tracks: handles };
    let clip = again.clip().ok_or_else(malformed)?;
    Ok(Prepared { clip, stream: streamed, again })
}

/// The stored layout of track `index` from its pipe, which names it by that index: its blocks in
/// order until a short one or a refusal past the end.
fn read_layout(pipe: &str, stream: u32, index: u32, track: &Track) -> Result<Layout, Kept> {
    let failed = |what: &str| kept!("stream.no_layout", what = what);
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe)
        .map_err(|error| failed(&error.to_string()))?;
    let mut bytes = Vec::new();
    let mut buffer = vec![0_u8; ANSWER_HEAD + BLOCK_LEN];
    for block in 0.. {
        let request = BlockRequest { stream, track: index, block };
        data::write_request(&mut file, request).map_err(|error| failed(&error.to_string()))?;
        let answer = data::read_answer_into(&mut file, &mut buffer)
            .map_err(|error| failed(&error.to_string()))?;
        if answer.status != BlockStatus::Ok {
            break;
        }
        let len = usize::try_from(answer.len).map_err(|_| failed(t!("stream.long_block")))?;
        let got = buffer
            .get(ANSWER_HEAD..ANSWER_HEAD + len)
            .ok_or_else(|| failed(t!("stream.long_block")))?;
        bytes.extend_from_slice(got);
        if len < BLOCK_LEN {
            break;
        }
    }
    let identity = SourceIdentity::new(track.identity.as_bytes())
        .ok_or_else(|| failed(t!("stream.bad_id")))?;
    Layout::decode(&bytes)
        .map(|layout| layout.bound_to(identity))
        .map_err(|error| failed(&error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window holds the clip's bitrate for its span, two blocks at least, 24 at most.
    #[test]
    fn a_tracks_window_follows_the_clips_bitrate() {
        assert_eq!(window_blocks(0, 1), 2);
        // 50 Mbit/s: 5 MB in 0.8 s, three 2 MiB blocks ahead.
        assert_eq!(window_blocks(50_000_000, 1), 5);
        // 400 Mbit/s: 40 MB in 0.8 s, 20 blocks ahead; two tracks: 12.5 MB in 0.25 s, six.
        assert_eq!(window_blocks(400_000_000, 1), 22);
        assert_eq!(window_blocks(400_000_000, 2), 8);
        assert_eq!(window_blocks(u64::MAX, 1), MAX_BLOCKS);
        assert_eq!(bits_per_second(1_000_000, TimeSpan::from_secs(1)), 8_000_000);
        assert_eq!(bits_per_second(1_000, TimeSpan::ZERO), 8_000_000, "no length: a millisecond");
    }
}
