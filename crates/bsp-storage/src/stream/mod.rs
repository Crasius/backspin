//! The stream server: a clip's bytes for the app's player, in blocks on data pipes.
//!
//! - **Pipes per track** ([`serve`]): each track serves a pipe for the block the decoder waits
//!   for ([`Want::Now`]), one for the app's read-ahead ([`Want::Ahead`]) and, when the track has
//!   a stored layout, one for the layout's bytes. Each pipe has its own thread, so a wanted
//!   block never waits behind a speculative one: with one pipe per track, a seek's block
//!   queued behind a read-ahead block that was still coming from the bucket (p99 108 ms
//!   against 75 ms in process).
//! - **The map pipe.** A source that keeps what it fetched ([`BlockSource::has_map`]) serves a
//!   third pipe per track, named after the two data pipes in `Track::pipes`: a request names
//!   the version of the map the app holds, and the answer is the map as it is once it differs
//!   (`bsp_ipc::held`), so the app's timeline shows what plays without a fetch and nobody
//!   polls. A stream that ended answers [`BlockStatus::Lost`].
//! - **The source decides the rest** ([`BlockSource`]). Read-ahead, the cache, retries, the
//!   rate and which fetch goes first are the source's (`bsp_cloud::source` for a bucket); a read
//!   names its [`Want`], so the source can let a wanted block overtake a speculative one.
//! - **Two tracks** (`Playback::TwoTracks`): a platform that streams the picture and the
//!   sound as two files hands [`serve`] two [`TrackSource`]s, in either order; each is a track
//!   with its own pipes, length, identity and layout, and the app joins them on one clock. Which
//!   rendition to serve is the storage's choice before it serves: `bsp_media::Rendition::probe` on
//!   a rendition's head says whether the player decodes it, and `bsp_media::Layout::walk` over the
//!   add-on's own ranged source makes the layout, following the rendition's `sidx` with one small
//!   read per fragment; bound to the identity the track names (`Layout::bound_to`), it opens the
//!   rendition in the app without a read.
//! - **The layout pipe** answers block requests over the layout's bytes, named by the track's
//!   own index. The last block is shorter than [`BLOCK`]; a layout that ends on a block's edge
//!   answers the request after it with [`BlockStatus::Refused`], which the app reads as the end.
//! - **Memory.** One block buffer per pipe, allocated when its thread starts; serving a block
//!   allocates nothing.
//! - **The end.** A pipe's thread ends when the app closes its end. [`Served::close`] ends the
//!   threads whose pipe the app never opened; a source that fails answers
//!   [`BlockStatus::Lost`] and the thread serves on: the app decides what a lost stream means.
//! - **Security.** The pipes are `bsp-ipc`'s data pipes: the user-only descriptor, remote
//!   clients rejected, one instance each (`bsp_ipc::data::listen`).

use std::fs::{File, OpenOptions};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use bsp_ipc::storage::block::{BLOCK, BLOCK_LEN, BlockRequest, BlockStatus, block_count};
use bsp_ipc::storage::message::Track;
use bsp_ipc::{data, storage_data_pipe_name};

/// What a read is for (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// The player waits for these bytes.
    Now,
    /// The app reads ahead; nobody waits yet.
    Ahead,
}

/// The bytes of one track as a stream serves them.
pub trait BlockSource: Send + Sync {
    /// The object's length in bytes.
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Reads from `offset` into `into`: how many bytes, 0 only past the end. It may block until
    /// the bytes exist; a source that cannot get them fails.
    fn read(&self, offset: u64, into: &mut [u8], want: Want) -> io::Result<usize>;
    /// Whether the source keeps a map of what it holds (module doc, The map pipe).
    fn has_map(&self) -> bool {
        false
    }
    /// The map of what the source holds once it differs from the map of version `seen`, as
    /// `bsp_ipc::held::HeldMap::encode` writes it. It waits for that change; `None` when the
    /// source ended or keeps no map.
    fn map_after(&self, _seen: u64) -> Option<Vec<u8>> {
        None
    }
}

/// Bytes in memory as a source: a layout, or a test's object.
impl BlockSource for [u8] {
    fn len(&self) -> u64 {
        u64::try_from(<[u8]>::len(self)).unwrap_or(u64::MAX)
    }

    fn read(&self, offset: u64, into: &mut [u8], _want: Want) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(<[u8]>::len(self));
        let bytes = self.get(start..).unwrap_or_default();
        let len = bytes.len().min(into.len());
        into.get_mut(..len)
            .unwrap_or_default()
            .copy_from_slice(bytes.get(..len).unwrap_or_default());
        Ok(len)
    }
}

/// One track of a stream, as the storage hands it to [`serve`].
pub struct TrackSource {
    pub source: Arc<dyn BlockSource>,
    /// What tells this object from a replaced one (an `ETag`): the app's caches key on it.
    pub identity: String,
    /// The stored layout's bytes, when one is stored (`bsp_media::Layout::encode`).
    pub layout: Option<Arc<[u8]>>,
}

/// Runs before every block a pipe serves: the storage's placement of the thread (PL-07).
pub type Placement = Arc<dyn Fn() + Send + Sync>;

/// One pipe while it serves.
struct Pipe {
    name: String,
    opened: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// A stream's pipes while they serve (module doc).
pub struct Served {
    tracks: Vec<Track>,
    pipes: Vec<Pipe>,
    stop: Arc<AtomicBool>,
}

/// What a pipe answers with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Serves {
    Blocks(Want),
    /// The map of what the source holds (module doc, The map pipe).
    Map,
}

/// What one pipe serves: the stream, the track and its object.
struct Serving {
    stream: u32,
    track: u32,
    source: Arc<dyn BlockSource>,
    serves: Serves,
    place: Placement,
    opened: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

/// Opens the pipes of stream `stream` of the storage `addon` for `sources` and serves each on a
/// thread of its own. The pipes exist when this returns, so [`Served::tracks`] can go to the
/// app at once in `Opened`.
pub fn serve(
    addon: &str,
    stream: u32,
    sources: Vec<TrackSource>,
    place: &Placement,
) -> io::Result<Served> {
    let stop = Arc::new(AtomicBool::new(false));
    let mut served = Served { tracks: Vec::new(), pipes: Vec::new(), stop: Arc::clone(&stop) };
    for (track, source) in (0_u32..).zip(sources) {
        let base = storage_data_pipe_name(addon, stream, track)?;
        let mut open = |role: &str, source: Arc<dyn BlockSource>, serves: Serves| {
            let serving = Serving {
                stream,
                track,
                source,
                serves,
                place: Arc::clone(place),
                opened: Arc::new(AtomicBool::new(false)),
                stop: Arc::clone(&stop),
            };
            let pipe = start(format!("{base}.{role}"), serving)?;
            let name = pipe.name.clone();
            served.pipes.push(pipe);
            io::Result::Ok(name)
        };
        let mut pipes = vec![
            open("now", Arc::clone(&source.source), Serves::Blocks(Want::Now))?,
            open("ahead", Arc::clone(&source.source), Serves::Blocks(Want::Ahead))?,
        ];
        if source.source.has_map() {
            pipes.push(open("held", Arc::clone(&source.source), Serves::Map)?);
        }
        let layout_pipe = match source.layout {
            Some(layout) => {
                Some(open("layout", Arc::new(Bytes(layout)), Serves::Blocks(Want::Now))?)
            }
            None => None,
        };
        let len = source.source.len();
        served.tracks.push(Track { len, identity: source.identity, pipes, layout_pipe });
    }
    Ok(served)
}

/// A layout's bytes behind the source trait.
struct Bytes(Arc<[u8]>);

impl BlockSource for Bytes {
    fn len(&self) -> u64 {
        BlockSource::len(&*self.0)
    }

    fn read(&self, offset: u64, into: &mut [u8], want: Want) -> io::Result<usize> {
        self.0.read(offset, into, want)
    }
}

fn start(name: String, serving: Serving) -> io::Result<Pipe> {
    let pipe = data::listen(&name)?;
    let opened = Arc::clone(&serving.opened);
    let label = format!("addon-stream-{}-{}", serving.stream, serving.track);
    let thread = std::thread::Builder::new().name(label).spawn(move || {
        // A client that goes away ends the thread; there is no one to tell.
        let _ended = data::accept(&pipe).and_then(|()| {
            serving.opened.store(true, Ordering::Release);
            run(&pipe, &serving)
        });
    })?;
    Ok(Pipe { name, opened, thread: Some(thread) })
}

fn run(mut pipe: &File, serving: &Serving) -> io::Result<()> {
    let mut block = vec![0_u8; BLOCK_LEN];
    loop {
        let request = data::read_request(&mut pipe)?;
        if serving.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        (serving.place)();
        match serving.serves {
            Serves::Blocks(want) => {
                let (status, len) = fill(serving, request, want, &mut block);
                data::write_answer(&mut pipe, status, block.get(..len).unwrap_or_default())?;
            }
            Serves::Map => match serving.source.map_after(request.block) {
                Some(map) if map.len() <= BLOCK_LEN => {
                    data::write_answer(&mut pipe, BlockStatus::Ok, &map)?;
                }
                _ => data::write_answer(&mut pipe, BlockStatus::Lost, &[])?,
            },
        }
    }
}

/// Reads the block `request` names into `block`: its status and how many bytes it has.
fn fill(
    serving: &Serving,
    request: BlockRequest,
    want: Want,
    block: &mut [u8],
) -> (BlockStatus, usize) {
    let len = serving.source.len();
    let named = request.stream == serving.stream && request.track == serving.track;
    if !named || request.block >= block_count(len) {
        return (BlockStatus::Refused, 0);
    }
    let start = request.block * BLOCK;
    let whole = usize::try_from((len - start).min(BLOCK)).unwrap_or(BLOCK_LEN).min(block.len());
    let mut filled = 0;
    while filled < whole {
        let into = block.get_mut(filled..whole).unwrap_or_default();
        let offset = start + u64::try_from(filled).unwrap_or(0);
        match serving.source.read(offset, into, want) {
            Ok(read) if read > 0 => filled += read,
            // An object shorter than its length, or a source that failed.
            Ok(_) | Err(_) => return (BlockStatus::Lost, 0),
        }
    }
    (BlockStatus::Ok, filled)
}

impl Served {
    /// The tracks for `Opened`: their lengths, identities and pipes.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Ends the stream's pipes (module doc, The end): a pipe the app never opened is opened
    /// here once, so its thread leaves its wait; a pipe the app holds ends when the app closes
    /// it. Returns at once; the threads end by themselves.
    pub fn close(mut self) {
        self.stop.store(true, Ordering::Release);
        for pipe in &mut self.pipes {
            if !pipe.opened.load(Ordering::Acquire) {
                // Busy or gone: the app opened it meanwhile, or the thread has ended.
                let _ended_already = OpenOptions::new().read(true).write(true).open(&pipe.name);
            }
            drop(pipe.thread.take());
        }
    }
}

#[cfg(test)]
mod pipe_measure;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;
