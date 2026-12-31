//! A clip only at the place for the app's player (`docs/architecture.md`, Cloud, Playing from the
//! bucket): [`open`] makes the clip's verified copy a `bsp_cloud::source::Stream`, whose files the app
//! plays from, one track (`bsp_ipc::storage::message::stream`).
//!
//! - **Beside a game** it runs like without one: the user opened the clip. The fetch threads run below
//!   normal priority and, while a game runs, on the recorder's processors (`crate::threads`).
//! - **A recording's layout** is fetched at the open and handed over as a file with
//!   `bsp_media::Layout`'s own bytes, which goes when the stream closes; a recording without its
//!   layout object opens by a walk over ranged reads in the app, slower and still right. A layout that
//!   cannot be fetched because the target does not answer fails the open, with "Try again".
//! - **The map** of what is here goes to the app from a thread of the stream's own
//!   ([`Opened::teller`]), for the reader and the timeline's buffered band.
//! - **A stream that ends** (the place refuses the sign-in, cannot be reached, the file is
//!   gone or replaced) tells the app why, in the place's sentence for it (`Words::ended`): the
//!   picture then says what happened to the copy, not only that its bytes stopped (a storage that
//!   refused every read with HTTP 403 left the picture saying only "The connection to the copy was
//!   lost.").
//! - **Closing** ([`Opened::close`]) ends the stream's threads and drops its requests. What came of
//!   the clip stays in the cache while there is room.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bsp_cloud::source::{Ended, Stream, StreamEnv, StreamSetup, StreamedClip, fetch_layout};
use bsp_cloud::target::TargetError;
use bsp_cloud::verify::bare_etag;
use bsp_i18n::{Kept, kept};
use bsp_ipc::storage::message::{Track, Want};
use bsp_media::held;
use bsp_model::clip::ClipKind;
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};

use super::Site;

/// Layouts handed over so far: each has a file of its own.
static LAYOUTS: AtomicU64 = AtomicU64::new(0);

/// An open stream (module doc).
pub(in crate::copies) struct Opened {
    stream: Stream,
    identity: String,
    layout: Option<PathBuf>,
}

impl Opened {
    pub(in crate::copies) fn tracks(&self) -> Vec<Track> {
        let folder = self.stream.folder().to_string_lossy().into_owned();
        let layout = self.layout.as_ref().map(|layout| layout.to_string_lossy().into_owned());
        vec![Track { len: self.stream.len(), identity: self.identity.clone(), folder, layout }]
    }

    /// The reader of the track says where it is or what it waits for.
    pub(in crate::copies) fn want(&self, want: Want) {
        self.stream.want(match want {
            Want::At { offset } => held::Want::At { offset },
            Want::Waits { offset, len } => held::Want::Waits { offset, len },
            Want::Gone { stretch, number } => held::Want::Gone { stretch, number },
        });
    }

    /// Hands every map of the track to its argument until the stream closed, `None`, or ended (module
    /// doc, The map). For a thread of its own.
    pub(in crate::copies) fn teller(
        &self,
    ) -> impl FnOnce(&dyn Fn(Vec<u8>)) -> Option<Ended> + use<> {
        let stream = self.stream.clone();
        move |told| stream.tell(&|map| told(map.encode()))
    }

    /// Ends the stream (module doc, Closing).
    pub(in crate::copies) fn close(self) {
        self.stream.close();
        if let Some(Err(error)) = self.layout.map(fs::remove_file) {
            // It goes with the clip's folder.
            tracing::debug!("The layout of a closed clip stays for now: {error}");
        }
    }
}

/// Why a stream did not open: the sentence, and whether "Try again" makes sense.
pub(in crate::copies) type Refusal = (Kept, bool);

/// Opens `clip` (module doc). It blocks: a thread of the front runs it.
pub(in crate::copies) fn open(
    site: &Site,
    clip: &str,
    setup: StreamSetup,
) -> Result<Opened, Refusal> {
    let (place, words) = (site.place.as_ref(), site.place.words());
    let entry = site.entry(clip).map_err(|why| (why, false))?;
    let no_copy = || (words.no_copy_to_play(), false);
    let copy = place.copy_of(&entry).filter(|copy| copy.verified).ok_or_else(no_copy)?;
    let line = place.reach(&copy).map_err(|why| (why, false))?;
    let layout = if entry.sidecar.kind == ClipKind::Recording {
        let silent = |error: TargetError| (words.no_answer(error.what), true);
        let fetched = fetch_layout(line.as_ref(), &copy).map_err(silent)?;
        fetched.and_then(|layout| layout.encode().ok())
    } else {
        None
    };
    let bitrate = bitrate_of(copy.size, entry.sidecar.duration);
    let streamed = StreamedClip { clip: entry.id, copy: &copy, bitrate };
    let disk = |error: io::Error| (kept!("stream.not_opened", error = error.to_string()), true);
    let stream = Stream::open(line, site.cache(), &streamed, env(site, setup)).map_err(disk)?;
    let mut opened = Opened { stream, identity: bare_etag(&copy.etag), layout: None };
    if let Some(layout) = layout {
        let number = LAYOUTS.fetch_add(1, Ordering::Relaxed);
        let path = opened.stream.folder().join(format!("layout-{number}"));
        if let Err(error) = fs::write(&path, layout) {
            opened.close();
            return Err(disk(error));
        }
        opened.layout = Some(path);
    }
    Ok(opened)
}

/// What a stream of `site` runs on (module doc, Beside a game).
pub(in crate::copies) fn env(site: &Site, setup: StreamSetup) -> StreamEnv {
    let facts = Arc::clone(&site.facts);
    StreamEnv {
        clock: Arc::clone(&site.clock),
        timing: site.timing.clone(),
        placement: Arc::new(move || facts.threads.place_current()),
        setup,
    }
}

/// A clip's bitrate over all its tracks: its size over its length. Zero for a clip without a
/// length, whose window is the least there is.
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

    /// Regression: the storage answered every read of a cloud clip with HTTP 403 (40 times "Refused
    /// … (HTTP 403, `AccessDenied`)" in six opens), and the app was never told why: the picture
    /// said the connection was lost. The stream's teller ends with the reason, whose sentence goes to
    /// the app.
    #[test]
    fn a_stream_the_storage_refuses_ends_with_the_sentence_for_it() {
        use bsp_cloud::source::Cache;
        use bsp_cloud::target::fake::{Call, FakeTarget};
        use bsp_cloud::target::{Problem, TargetError};
        use bsp_cloud::wait::Timing;
        use bsp_cloud::{CloudCopy, Objects, TargetId};
        use bsp_model::ids::ClipId;
        use bsp_model::time::{ManualClock, Timestamp, WallTime};

        use crate::copies::Kind;
        use crate::copies::words::Words;

        let dir = std::env::temp_dir().join(format!("bsp-s3-refused-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let bytes = vec![7_u8; 4096];
        let target = FakeTarget::new();
        target.put_object("clip.mp4", &bytes);
        let refused = TargetError::new(Problem::KeysRefused, "HTTP 403, AccessDenied");
        target.fail_next(Call::Read, 64, &refused);
        let wall = WallTime::from_unix_millis(1);
        let copy = CloudCopy {
            beside: std::collections::BTreeMap::new(),
            sent: std::collections::BTreeMap::new(),
            objects: Objects::default(),
            target: TargetId::new("main").unwrap(),
            object: "clip.mp4".to_owned(),
            size: ByteSize::from_bytes(4096),
            file_modified: wall,
            etag: format!("\"{}\"", bsp_cloud::verify::Md5::of(&bytes)),
            crc64nvme: None,
            uploaded: wall,
            verified: true,
            left: Vec::new(),
        };
        // The stream has it as long as a thread that fetches has the stream.
        let (alive, gone) = std::sync::mpsc::channel::<std::convert::Infallible>();
        let env = StreamEnv {
            clock: Arc::new(ManualClock::new(Timestamp::from_hns(1), wall)),
            timing: Timing::real(),
            placement: Arc::new(move || {
                let _held = &alive;
            }),
            setup: StreamSetup { block: 1024, lanes: 2, ..StreamSetup::default() },
        };
        let clip = ClipId::from_u128(1);
        let clip = StreamedClip { clip, copy: &copy, bitrate: Bitrate::from_mbps(8) };
        let cache = Cache::open(dir.join("cache"), ByteSize::from_mib(8));
        let stream = Stream::open(Arc::new(target), &cache, &clip, env).unwrap();
        let opened = Opened { stream, identity: bare_etag(&copy.etag), layout: None };
        opened.want(Want::Waits { offset: 0, len: 16 });
        let why = opened.teller()(&|_map| {});
        let sentence =
            "The cloud storage refused the access. Test the connection in the Cloud settings.";
        assert_eq!(Words::new(Kind::Bucket, "Test").ended(why.unwrap()).source(), sentence);
        opened.close();
        drop(cache);
        let _nobody = gone.recv();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
