//! The decoders of a device ([`Decoders`]): how many have pictures there, and those of the clips that closed
//! last, kept for the next ones ([`SpareDecoder`]).
//!
//! A driver makes its buffers with the first picture of a decoder, inside that call. The device is held
//! meanwhile, and the window cannot draw: 4 to 25 ms on an RTX 5090 \[measured\]. Whoever goes from clip to
//! clip or moves over a wall of them opens several decoders a second, and most clips have one shape. So a
//! decoder that is done waits here for a clip of the same [`DecoderShape`], which needs no word about the
//! one before: a stream begins with a picture that refers to none.
//!
//! **Bound:** [`MOST`] decoders of a device, the ones used last, each for [`PATIENCE`]. A preview closes with
//! the click that opens its clip, and its decoder is of no use while that plays: 90 MB beside a clip in
//! 1440p and 4:4:4 \[measured\]. The decoder at work lets go of it ([`Decoders::let_go`]). **At rest**
//! none: they go when the window has drawn nothing for a while (`GpuDevice::tidy`), and with their device.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Texture2D, ID3D11VideoDecoder, ID3D11VideoDecoderOutputView,
};
use windows::core::GUID;

use super::PictureFormat;

/// A player and the two threads that make stills are at work at once at most; two of the three come back
/// within one clip.
const MOST: usize = 2;
/// How long one waits for the next clip. Our own number: longer than a look over the wall between two.
const PATIENCE: TimeSpan = TimeSpan::from_secs(10);

/// What two decoders have in common of which one can take the other's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecoderShape {
    pub profile: GUID,
    /// The size the stream names.
    pub coded: (u32, u32),
    pub format: PictureFormat,
    /// The size of its pictures.
    pub stored: FrameSize,
    pub slots: u8,
}

/// A decoder with the pictures it writes. It holds no share of their device, which may keep it.
#[derive(Clone)]
pub struct SpareDecoder {
    pub decoder: ID3D11VideoDecoder,
    pub pictures: ID3D11Texture2D,
    /// One of each picture.
    pub views: Vec<ID3D11VideoDecoderOutputView>,
}

/// The decoders of one device (module doc).
#[derive(Default)]
pub struct Decoders {
    /// Those with pictures.
    count: AtomicUsize,
    /// One of them went, and the driver may keep its memory.
    left_some: AtomicBool,
    spares: Mutex<Spares<DecoderShape, SpareDecoder>>,
}

impl Decoders {
    /// One a clip of `shape` left behind, for the next one.
    pub fn take(&self, shape: &DecoderShape) -> Option<SpareDecoder> {
        self.spares().take(shape)
    }

    /// Keeps `spare`, whose clip closed at `now`, for the next one of `shape`.
    pub fn keep(&self, shape: DecoderShape, spare: SpareDecoder, now: Timestamp) {
        let gone = self.spares().put(shape, spare, now);
        // Behind the lock: its end takes a while.
        drop(gone);
    }

    /// Lets go of those that waited long enough for a clip at `now`.
    pub fn let_go(&self, now: Timestamp) {
        let gone = self.spares().old(now);
        // Behind the lock, as in `keep`.
        drop(gone);
    }

    /// How many are kept.
    #[cfg(feature = "test-support")]
    pub fn kept(&self) -> usize {
        self.spares().0.len()
    }

    /// Lets go of what is kept; whether the driver may keep memory of a decoder though none has pictures.
    pub(in crate::platform) fn clear(&self) -> bool {
        let spares = self.spares().clear();
        drop(spares);
        self.count.load(Ordering::Acquire) == 0 && self.left_some.swap(false, Ordering::AcqRel)
    }

    /// A decoder has its pictures here from now on.
    pub(in crate::platform) fn came(&self) {
        self.count.fetch_add(1, Ordering::AcqRel);
    }

    /// All its pictures are gone.
    pub(in crate::platform) fn went(&self) {
        self.left_some.store(true, Ordering::Release);
        self.count.fetch_sub(1, Ordering::AcqRel);
    }

    fn spares(&self) -> MutexGuard<'_, Spares<DecoderShape, SpareDecoder>> {
        // Whoever panicked left whole decoders.
        self.spares.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What is kept and since when, the one used last at the end.
struct Spares<S, D>(Vec<(S, D, Timestamp)>);

impl<S, D> Default for Spares<S, D> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<S: PartialEq, D> Spares<S, D> {
    /// One of `shape`, which is the caller's now.
    fn take(&mut self, shape: &S) -> Option<D> {
        let at = self.0.iter().rposition(|(own, ..)| own == shape)?;
        Some(self.0.remove(at).1)
    }

    /// Keeps `spare` from `now` on; the one there was no room for any more.
    fn put(&mut self, shape: S, spare: D, now: Timestamp) -> Option<D> {
        let is_full = self.0.len() >= MOST;
        let gone = is_full.then(|| self.0.remove(0).1);
        self.0.push((shape, spare, now));
        gone
    }

    /// Those that waited long enough at `now`.
    fn old(&mut self, now: Timestamp) -> Vec<(S, D, Timestamp)> {
        // The first waits longest.
        let count = self.0.iter().take_while(|(.., since)| now - *since >= PATIENCE).count();
        self.0.drain(..count).collect()
    }

    /// All of them.
    fn clear(&mut self) -> Vec<(S, D, Timestamp)> {
        std::mem::take(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Timestamp = Timestamp::from_hns(0);

    #[test]
    fn a_spare_goes_to_one_of_its_own_shape_and_the_oldest_makes_room() {
        let mut spares = Spares::default();
        assert_eq!(spares.take(&"1440p"), None);
        assert_eq!(spares.put("1440p", 1, START), None);
        assert_eq!(spares.take(&"1080p"), None, "of another shape");
        assert_eq!(spares.put("1080p", 2, START), None);
        assert_eq!(spares.put("1440p", 3, START), Some(1), "no more than two are kept");
        assert_eq!((spares.take(&"1440p"), spares.take(&"1440p")), (Some(3), None), "one owner");
        assert_eq!((spares.clear().len(), spares.clear().len()), (1, 0));
    }

    /// Regression: the decoder of a preview stayed for as long as the clip played that was opened from it.
    #[test]
    fn a_spare_nobody_wanted_goes_after_a_while_and_not_the_one_kept_later() {
        let (mut spares, later) = (Spares::default(), START + TimeSpan::from_secs(4));
        assert_eq!(spares.put("1440p", 1, START), None);
        assert_eq!(spares.put("1440p", 2, later), None);
        let early = START + PATIENCE - TimeSpan::from_millis(1);
        assert_eq!(spares.old(early), []);
        assert_eq!(spares.old(START + PATIENCE), [("1440p", 1, START)]);
        assert_eq!(spares.old(START + PATIENCE), []);
        assert_eq!(spares.old(later + PATIENCE), [("1440p", 2, later)]);
    }
}
