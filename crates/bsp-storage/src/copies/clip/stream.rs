//! A clip only at the place for the app's player (`docs/architecture.md`, Cloud, Playing from the
//! bucket): [`open`] makes the clip's verified copy a `RemoteSource` and serves it on the data
//! pipes (`crate::stream`), one track.
//!
//! - **Allowed while a game runs.** The user opened the clip. The fetch thread runs below normal
//!   priority and, while a game runs, on the recorder's processors (`crate::threads`).
//! - **Wanted first.** The track's first pipe reads with `read_at`, its second with
//!   `read_ahead_at`, so a seek's block is never fetched after the app's read-ahead
//!   (`bsp_cloud::source::remote`, A read ahead).
//! - **The rate.** While a game runs, or the recorder is not there to say, the read-ahead takes
//!   one lane and at most 1.5 times the clip's bitrate, which is the copy's size over the
//!   clip's length from its sidecar; otherwise it fills its window at the line's speed
//!   (`bsp_cloud::source`, While a game runs).
//! - **A recording's layout** is fetched at the open and served on the track's layout pipe as
//!   `bsp_media::Layout`'s own bytes; a recording without its layout object opens by a walk over
//!   ranged reads in the app, slower and still right. A layout that cannot be fetched because
//!   the target does not answer fails the open, with "Try again".
//! - **What is held.** The track's map pipe hands the app the blocks the cache holds
//!   (`bsp_cloud::source::Stream::map_after`), for the timeline's buffered band.
//! - **A stream that ends** (the place refuses the sign-in, cannot be reached, the file is
//!   gone or replaced) tells the app why once, in the place's sentence for the state
//!   (`Place::ended`, [`Lost`]), before the read that found it answers: the picture then says what happened to
//!   the copy, not only that its bytes stopped (a storage that refused every read with HTTP 403
//!   left the picture saying only "The connection to the copy was lost.").
//! - **Closing** ([`Opened::close`]) ends the source's fetch thread and the pipes; a read that
//!   waits fails, so no thread of the app or of ours waits for a closed stream.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bsp_cloud::source::{RemoteSource, Stream, StreamEnv, StreamSetup, StreamedClip, fetch_layout};
use bsp_cloud::target::TargetError;
use bsp_cloud::verify::bare_etag;
use bsp_i18n::{Kept, kept};
use bsp_ipc::held::HeldMap;
use bsp_ipc::storage::message::Track;
use bsp_media::ByteSource as _;
use bsp_model::clip::ClipKind;
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};

use super::Site;
use crate::copies::Words;
use crate::stream::{self, BlockSource, Placement, Served, TrackSource, Want};

/// An open stream (module doc).
pub(in crate::copies) struct Opened {
    served: Served,
    stream: Stream,
}

impl Opened {
    pub(in crate::copies) fn tracks(&self) -> &[Track] {
        self.served.tracks()
    }

    /// Ends the stream (module doc, Closing).
    pub(in crate::copies) fn close(self) {
        self.stream.close();
        self.served.close();
    }
}

/// Why a stream did not open: the sentence, and whether "Try again" makes sense.
pub(in crate::copies) type Refusal = (Kept, bool);

/// Tells the app why a stream ended, in the user's words (module doc, A stream that ends).
pub(in crate::copies) type Lost = Arc<dyn Fn(Kept) + Send + Sync>;

/// The remote source behind the pipes' source trait (module doc, Wanted first), with its
/// stream's handle for the map of what the cache holds.
struct Remote {
    source: RemoteSource,
    stream: Stream,
    /// Says why it ended.
    words: Words,
    lost: Lost,
    /// The app was told why the stream ended.
    told: AtomicBool,
}

impl Remote {
    /// A read failed: an ended stream says why, once (module doc, A stream that ends).
    fn tell_if_ended(&self) {
        let Some(sentence) = self.words.ended(self.stream.state()) else { return };
        if !self.told.swap(true, Ordering::AcqRel) {
            (self.lost)(sentence);
        }
    }
}

impl BlockSource for Remote {
    fn len(&self) -> u64 {
        self.source.len()
    }

    fn read(&self, offset: u64, into: &mut [u8], want: Want) -> io::Result<usize> {
        let read = match want {
            Want::Now => self.source.read_at(offset, into),
            Want::Ahead => self.source.read_ahead_at(offset, into),
        };
        if read.is_err() {
            self.tell_if_ended();
        }
        read
    }

    fn has_map(&self) -> bool {
        true
    }

    fn map_after(&self, seen: u64) -> Option<Vec<u8>> {
        let map = self.stream.map_after(seen)?;
        let held = HeldMap { version: map.version, len: map.len, piece: map.block, bits: map.bits };
        Some(held.encode())
    }
}

/// Opens `clip` as stream `number` of the storage `addon`'s data pipes (module doc); `lost`
/// hears why the stream ended, should it end. It blocks: a thread of the front runs it.
pub(in crate::copies) fn open(
    site: &Site,
    (addon, number): (&str, u32),
    clip: &str,
    setup: StreamSetup,
    lost: Lost,
) -> Result<Opened, Refusal> {
    let (place, words) = (site.place.as_ref(), site.place.words());
    let entry = site.entry(clip).map_err(|why| (why, false))?;
    let no_copy = || (words.no_copy_to_play(), false);
    let copy = place.copy_of(&entry).filter(|copy| copy.verified).ok_or_else(no_copy)?;
    let line = place.reach(&copy).map_err(|why| (why, false))?;
    let env = env(site, setup);
    let layout = if entry.sidecar.kind == ClipKind::Recording {
        let silent = |error: TargetError| (words.no_answer(error.what), true);
        let fetched = fetch_layout(line.as_ref(), &copy).map_err(silent)?;
        fetched.and_then(|layout| layout.encode().ok()).map(Arc::<[u8]>::from)
    } else {
        None
    };
    let streamed = StreamedClip {
        clip: entry.id,
        copy: &copy,
        path: &entry.video_path,
        bitrate: bitrate_of(copy.size, entry.sidecar.duration),
    };
    let disk = |error: io::Error| (kept!("stream.not_opened", error = error.to_string()), true);
    let (source, stream) = RemoteSource::open(line, site.cache(), &streamed, env).map_err(disk)?;
    let told = AtomicBool::new(false);
    let remote = Remote { source, stream: stream.clone(), words: words.clone(), lost, told };
    let track = TrackSource { source: Arc::new(remote), identity: bare_etag(&copy.etag), layout };
    let facts = Arc::clone(&site.facts);
    let place: Placement = Arc::new(move || facts.threads.place_current());
    match stream::serve(addon, number, vec![track], &place) {
        Ok(served) => Ok(Opened { served, stream }),
        Err(error) => {
            stream.close();
            Err((kept!("stream.no_pipes", error = error.to_string()), true))
        }
    }
}

/// What a stream of `site` runs on (module doc, Allowed while a game runs; The rate).
pub(in crate::copies) fn env(site: &Site, setup: StreamSetup) -> StreamEnv {
    let (facts, gamer) = (Arc::clone(&site.facts), Arc::clone(&site.facts));
    StreamEnv {
        clock: Arc::clone(&site.clock),
        timing: site.timing.clone(),
        placement: Arc::new(move || facts.threads.place_current()),
        // Unknown counts as a game: the recorder is not there to say (`Facts::no_game`).
        game: Arc::new(move || !gamer.no_game()),
        setup,
    }
}

/// A clip's bitrate over all its tracks: its size over its length. Zero for a clip without a
/// length, which the stream reads at its slowest read-ahead.
pub(in crate::copies) fn bitrate_of(size: ByteSize, duration: TimeSpan) -> Bitrate {
    let millis = u64::try_from(duration.as_millis()).unwrap_or(0);
    if millis == 0 {
        return Bitrate::from_bps(0);
    }
    let bps = size.as_bytes().saturating_mul(8000) / millis;
    Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the storage answered every read of a cloud clip with HTTP 403 (40 times "Refused
    /// … (HTTP 403, `AccessDenied`)" in six opens), and the app was never told why: the picture
    /// said the connection was lost. The read that finds the stream ended tells the app the state's
    /// sentence, once.
    #[test]
    fn a_stream_the_storage_refuses_tells_the_app_why_once() {
        use std::sync::Mutex;

        use bsp_cloud::source::{Cache, StreamEnv};
        use bsp_cloud::target::fake::{Call, FakeTarget};
        use bsp_cloud::target::{Problem, Target, TargetError};
        use bsp_cloud::wait::Timing;
        use bsp_cloud::{CloudCopy, TargetId};
        use bsp_model::ids::ClipId;
        use bsp_model::time::{ManualClock, Timestamp, WallTime};

        use crate::copies::Kind;

        let dir = std::env::temp_dir().join(format!("bsp-s3-refused-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let bytes = vec![7_u8; 4096];
        let target = FakeTarget::new();
        target.put_object("clip.mp4", &bytes);
        let refused = TargetError::new(Problem::KeysRefused, "HTTP 403, AccessDenied");
        target.fail_next(Call::Read, 64, &refused);
        let copy = CloudCopy {
            beside: std::collections::BTreeMap::new(),
            sent: std::collections::BTreeMap::new(),
            target: TargetId::new("main").unwrap(),
            object: "clip.mp4".to_owned(),
            size: ByteSize::from_bytes(4096),
            file_modified: WallTime::from_unix_millis(1),
            etag: format!("\"{}\"", bsp_cloud::verify::Md5::of(&bytes)),
            crc64nvme: None,
            uploaded: WallTime::from_unix_millis(1),
            verified: true,
        };
        let wall = WallTime::from_unix_millis(1);
        let clock: Arc<dyn bsp_model::time::Clock> =
            Arc::new(ManualClock::new(Timestamp::from_hns(1), wall));
        let cache = Cache::open(dir.join("cache"), ByteSize::from_mib(8), Arc::clone(&clock));
        let env = StreamEnv {
            clock,
            timing: Timing::real(),
            placement: Arc::new(|| {}),
            game: Arc::new(|| false),
            setup: StreamSetup { block: 1024, lanes: 2, ..StreamSetup::default() },
        };
        let path = dir.join("clip.mp4");
        let clip = StreamedClip {
            clip: ClipId::from_u128(1),
            copy: &copy,
            path: &path,
            bitrate: Bitrate::from_mbps(8),
        };
        let line: Arc<dyn Target> = Arc::new(target);
        let (source, stream) = RemoteSource::open(line, &cache, &clip, env).unwrap();
        let told = Arc::new(Mutex::new(Vec::new()));
        let hears = Arc::clone(&told);
        let lost: Lost = Arc::new(move |why| hears.lock().unwrap().push(why.source()));
        let words = Words::new(Kind::Bucket, "Test");
        let told_now = AtomicBool::new(false);
        let remote = Remote { source, stream: stream.clone(), words, lost, told: told_now };
        assert!(remote.read(0, &mut [0; 16], Want::Now).is_err());
        assert!(remote.read(2048, &mut [0; 16], Want::Ahead).is_err());
        let sentence =
            "The cloud storage refused the access. Test the connection in the Cloud settings.";
        assert_eq!(*told.lock().unwrap(), [sentence], "the state's sentence, once");
        stream.close();
        drop(remote);
        let _cleaned = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clips_bitrate_is_its_size_over_its_length() {
        let second = TimeSpan::from_secs(1);
        assert_eq!(bitrate_of(ByteSize::from_bytes(1_000_000), second), Bitrate::from_mbps(8));
        let minute = TimeSpan::from_secs(60);
        assert_eq!(bitrate_of(ByteSize::from_mib(375), minute), Bitrate::from_bps(52_428_800));
        assert_eq!(bitrate_of(ByteSize::from_gib(1), TimeSpan::ZERO), Bitrate::from_bps(0));
        let huge = ByteSize::from_gib(1 << 20);
        assert_eq!(bitrate_of(huge, second), Bitrate::from_bps(u32::MAX), "never wraps");
    }
}
