//! Room on a drive for the clips that come to it ([`Room`]). Many come at once, so each one counts from
//! before its first byte: two that fit alone may not fit together. One that does not fit waits for the
//! others on their way; when there are none the drive is full, and the move waits for the user.

use std::io;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_model::units::ByteSize;

/// Says how many bytes are free on the drive of a folder.
pub(super) type FreeSpace = fn(&Path) -> io::Result<ByteSize>;

/// The clips on their way to a drive, and their bytes.
#[derive(Debug, Default)]
struct Coming {
    clips: u32,
    bytes: u64,
}

/// The room on the drive of a move's goal (module doc).
pub(super) struct Room {
    free: FreeSpace,
    /// Bytes that stay free.
    reserve: u64,
    coming: Mutex<Coming>,
    left: Condvar,
}

/// What came of asking for room.
pub(super) enum Asked {
    Fits(Taken),
    Full,
    Stopped,
}

impl Room {
    pub(super) fn new(free: FreeSpace, reserve: u64) -> Arc<Self> {
        Arc::new(Self { free, reserve, coming: Mutex::default(), left: Condvar::new() })
    }

    /// Room for `bytes` in `folder`, until the answer is dropped.
    pub(super) fn take(self: &Arc<Self>, folder: &Path, bytes: u64, stop: &StopSignal) -> Asked {
        let mut coming = self.coming.lock().unwrap_or_else(PoisonError::into_inner);
        let mut is_told = false;
        loop {
            if stop.stopped() {
                return Asked::Stopped;
            }
            // What came of the others so far is not free any more, so it counts twice while they
            // come; that ends with them. A drive that does not say is left to the write.
            let needs = coming.bytes.saturating_add(bytes).saturating_add(self.reserve);
            if (self.free)(folder).map_or(true, |free| free.as_bytes() >= needs) {
                coming.clips += 1;
                coming.bytes += bytes;
                return Asked::Fits(Taken { room: Arc::clone(self), bytes });
            }
            if coming.clips == 0 {
                return Asked::Full;
            }
            if !std::mem::replace(&mut is_told, true) {
                drop(coming);
                let own = Arc::downgrade(self);
                stop.on_stop(move || {
                    if let Some(own) = own.upgrade() {
                        let _held = own.coming.lock().unwrap_or_else(PoisonError::into_inner);
                        own.left.notify_all();
                    }
                });
                coming = self.coming.lock().unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            coming = self.left.wait(coming).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The room one clip has.
pub(super) struct Taken {
    room: Arc<Room>,
    bytes: u64,
}

impl Drop for Taken {
    fn drop(&mut self) {
        let mut coming = self.room.coming.lock().unwrap_or_else(PoisonError::into_inner);
        coming.clips -= 1;
        coming.bytes -= self.bytes;
        drop(coming);
        self.room.left.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two clips that fit alone and not together come one after the other; one that never fits is told.
    #[test]
    fn clips_that_do_not_fit_together_come_one_after_the_other() {
        let room = Room::new(|_folder| Ok(ByteSize::from_bytes(100)), 10);
        let (folder, stop) = (Path::new("clips"), StopSignal::new());
        let Asked::Fits(first) = room.take(folder, 60, &stop) else { panic!("it fits") };
        std::thread::scope(|scope| {
            let next = scope.spawn(|| matches!(room.take(folder, 60, &stop), Asked::Fits(_)));
            drop(first);
            assert!(next.join().unwrap(), "the first one is there");
        });
        assert!(matches!(room.take(folder, 91, &stop), Asked::Full));
        let Asked::Fits(_first) = room.take(folder, 60, &stop) else { panic!("it fits") };
        std::thread::scope(|scope| {
            let next = scope.spawn(|| matches!(room.take(folder, 60, &stop), Asked::Stopped));
            stop.stop();
            assert!(next.join().unwrap(), "the stop ended the wait");
        });
    }
}
