//! Where a test stands between two moments of the catalogue: between the read of the disk and the
//! row, between the row and the bell, in the middle of a listing, between the files of a new clip.
//! A test's own closure runs there, on the thread that set it.

use std::cell::RefCell;
use std::io;
use std::path::Path;

use crate::platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::library) enum Moment {
    /// The disk was read, the row is not written.
    Read,
    /// The row is written, nobody was told.
    Written,
    /// A root was listed, its game folders were not.
    RootListed,
    /// A file of a rename has its new name, the others have the old one.
    Moved,
    /// The sidecar of a new clip stands, its input track has not its name.
    Published,
}

type Own<T> = RefCell<Option<Box<T>>>;
type VolumeOf = dyn Fn(&Path) -> Option<u32>;

thread_local! {
    static AT: Own<dyn FnMut(Moment)> = const { RefCell::new(None) };
    static VOLUME: Own<VolumeOf> = const { RefCell::new(None) };
}

/// Runs the test's closure at `moment`. It is out of its place meanwhile, so what it does to the
/// catalogue itself passes no seam.
pub(in crate::library) fn at(moment: Moment) {
    let own = AT.with_borrow_mut(Option::take);
    if let Some(mut own) = own {
        own(moment);
        AT.with_borrow_mut(|at| {
            at.get_or_insert(own);
        });
    }
}

/// Has `own` run at each moment of this thread from now on.
pub(in crate::library) fn set(own: impl FnMut(Moment) + 'static) {
    AT.with_borrow_mut(|at| *at = Some(Box::new(own)));
}

/// Has `own` say which volume a root is on.
pub(super) fn set_volume(own: impl Fn(&Path) -> Option<u32> + 'static) {
    VOLUME.with_borrow_mut(|volume| *volume = Some(Box::new(own)));
}

/// Takes the closures of this thread away.
pub(in crate::library) fn clear() {
    AT.with_borrow_mut(Option::take);
    VOLUME.with_borrow_mut(Option::take);
}

pub(super) fn volume_serial(root: &Path) -> io::Result<u32> {
    let said = VOLUME.with_borrow(|own| own.as_ref().map(|own| own(root)));
    match said {
        Some(own) => own.ok_or_else(|| io::ErrorKind::NotFound.into()),
        None => platform::volume_serial(root),
    }
}
