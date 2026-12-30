//! What the clip that closed last was shown on, kept for the next one ([`keep`], [`take`]).
//!
//! The desktop makes the chain of a film below the page, and nobody can say how long it takes for it: 3 ms
//! as a rule, once 9.7 s in which every window of the PC stood still, ours with them \[measured on a busy
//! PC\]. A rest on a clip in the library opens it ahead of the click, and an arrow key opens the next, so a
//! chain was made several times a second.
//!
//! **Bound:** one of each [`Place`], for a video of one size. **At rest** none: they go when the window has
//! drawn nothing for a while, and with its device ([`forget`]).

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use bsp_gpu::GpuDevice;

use super::{On, Place, Screen};

static KEPT: Mutex<[Option<Screen>; 2]> = Mutex::new([None, None]);

fn at<T>(place: Place, deed: impl FnOnce(&mut Option<Screen>) -> T) -> T {
    // Whoever panicked left one or none, both of which are whole.
    let [below, within] = &mut *KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    deed(match place {
        Place::Below => below,
        Place::Within => within,
    })
}

/// Keeps `screen`, whose clip at `place` closed, in place of the one before.
pub(super) fn keep(place: Place, screen: Screen) {
    let gone = at(place, |kept| kept.replace(screen));
    // Behind the lock: its end takes a while.
    drop(gone);
}

/// The one kept for `place`, if a picture of `gpu` can be shown on it, `size` pixels large. The desktop has
/// to be done with its last picture.
pub(super) fn take(place: Place, gpu: &GpuDevice, size: [u32; 2]) -> Option<Screen> {
    let mut screen = at(place, Option::take)?;
    let is_free = match &mut screen.on {
        On::Chain(chain) => chain.has_slot_within(Duration::ZERO),
        On::Sheet(_) => true,
    };
    let is_right = is_free && screen.fits(gpu, size);
    is_right.then_some(Screen { is_known: false, has_anothers: true, ..screen })
}

/// Lets go of all of them.
pub(crate) fn forget() {
    let gone = [Place::Below, Place::Within].map(|place| at(place, Option::take));
    drop(gone);
}
