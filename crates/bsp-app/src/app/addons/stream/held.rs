//! What an add-on holds of a track, for the timeline's buffered band: [`Watch::run`] reads the
//! track's map pipe (`bsp_ipc::held`; `bsp_storage::stream`, The map pipe) on a thread of its
//! own and keeps the newest map as shares of the track.
//!
//! - **No polling.** The add-on answers a request when its map differs from the version the
//!   request names, so the thread waits in its read while nothing changes.
//! - **At least [`PAUSE`] apart.** While blocks land the map changes with each of them; the
//!   thread rests between two asks, so the UI is woken a few times a second, not per block. The
//!   rest passes on the track's clock, and the close ends it.
//! - **The UI** reads [`Held::spans`], a short lock and a shared slice, and is woken only when
//!   the spans changed.
//! - **The end.** The thread ends when the add-on says the stream ended, when the pipe breaks,
//!   when a map does not decode, or when the source closed (its pending read is cancelled with
//!   the fetch threads', `super`, Closing).

use std::fs::File;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_ipc::data;
use bsp_ipc::held::HeldMap;
use bsp_ipc::storage::block::{ANSWER_HEAD, BlockRequest, BlockStatus};
use bsp_model::time::TimeSpan;

use super::Shared;

/// The rest between two asks (module doc; our own).
const PAUSE: TimeSpan = TimeSpan::from_millis(150);
/// Bytes of the largest map the app reads (our own): one bit per piece, so half a million
/// pieces, 256 GiB in pieces of 512 KiB.
const MAP_ROOM: usize = 64 << 10;

/// Wakes the UI: a new map is there.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The held parts of a track as shares of it from 0 to 1, in order.
pub type Spans = Arc<[(f32, f32)]>;

#[derive(Default)]
struct Kept {
    spans: Mutex<Option<Spans>>,
    /// Rises with every change of the spans.
    version: AtomicU64,
}

/// The newest map of a track (module doc).
#[derive(Clone, Default)]
pub struct Held(Arc<Kept>);

impl Held {
    /// The held parts and their version; `None` before the first map.
    pub fn spans(&self) -> Option<(u64, Spans)> {
        let spans = self.0.spans.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        Some((self.0.version.load(Ordering::Acquire), spans))
    }

    /// Whether the add-on holds the whole track.
    pub(super) fn is_whole(&self) -> bool {
        self.spans().is_some_and(
            |(_, spans)| matches!(*spans, [(start, end)] if start <= 0.0 && end >= 1.0),
        )
    }

    fn set(&self, spans: Vec<(f32, f32)>) -> bool {
        let mut kept = self.0.spans.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.as_deref() == Some(spans.as_slice()) {
            return false;
        }
        *kept = Some(spans.into());
        self.0.version.fetch_add(1, Ordering::AcqRel);
        true
    }
}

/// One watcher's work: the map pipe of track `ids` of the source `shared`.
pub(super) struct Watch {
    pub shared: Arc<Shared>,
    pub pipe: File,
    pub ids: (u32, u32),
    pub held: Held,
    pub wake: Wake,
}

impl Watch {
    /// Runs until the stream ends (module doc, The end).
    pub fn run(self) {
        let Self { shared, pipe, ids: (stream, track), held, wake } = self;
        let mut buffer = vec![0_u8; ANSWER_HEAD + MAP_ROOM];
        let mut seen = 0_u64;
        while !shared.inner().closed {
            let rested = shared.clock.now() + PAUSE;
            let request = BlockRequest { stream, track, block: seen };
            let Some(map) = round_trip(&pipe, request, &mut buffer) else { return };
            seen = map.version;
            if held.set(map.spans()) {
                // Under the lock, so nobody who just saw the old map misses it.
                drop(shared.inner());
                shared.changed.notify_all();
                wake();
            }
            let mut inner = shared.inner();
            while !inner.closed && shared.clock.now() < rested {
                inner = shared.wait(inner, Some(rested));
            }
        }
    }
}

/// Asks for the map after `request.block` and reads it; `None` when the stream ended, the pipe
/// broke, the read was cancelled or the answer is no map.
fn round_trip(mut pipe: &File, request: BlockRequest, into: &mut [u8]) -> Option<HeldMap> {
    data::write_request(&mut pipe, request).ok()?;
    let answer = data::read_answer_into(&mut pipe, into).ok()?;
    if answer.status != BlockStatus::Ok {
        return None;
    }
    let len = usize::try_from(answer.len).ok()?;
    HeldMap::decode(into.get(ANSWER_HEAD..ANSWER_HEAD + len)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spans_change_their_version_only_when_they_differ() {
        let held = Held::default();
        assert!(held.spans().is_none(), "no map yet");
        assert!(held.set(vec![(0.0, 0.25)]));
        let (version, spans) = held.spans().expect("the first map");
        assert_eq!(&*spans, [(0.0, 0.25)]);
        assert!(!held.set(vec![(0.0, 0.25)]), "the same spans wake nobody");
        assert_eq!(held.spans().map(|(version, _)| version), Some(version));
        assert!(held.set(vec![(0.0, 0.5)]));
        assert_ne!(held.spans().map(|(version, _)| version), Some(version));
    }
}
