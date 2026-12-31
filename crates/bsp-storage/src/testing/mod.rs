//! What stands in for the other programs in a test: the recorder at its pipe ([`Recorder`]), its
//! program that writes videos ([`FakeWorker`]) and the app's player ([`read_start`]).

mod platform;
mod recorder;
mod worker;

use std::fs::File;
use std::os::windows::fs::FileExt as _;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_ipc::storage::message::{ToStorage, Track, Want};
use bsp_media::held::{HeldMap, Lies, file_name};

pub use platform::await_files;
pub use recorder::{Recorder, in_game};
pub use worker::{FakeWorker, STRIP, Work};

/// Why an `expect` here cannot fail in a sound test.
const OWN: &str = "the test's own files, pipes and names are sound";

/// Reads the first `len` bytes of `track`, the one of stream `stream`, as the app's player does: it
/// says through `send` what it waits for and reads the files by the maps `next` hands over.
pub fn read_start(
    (stream, track): (u32, &Track),
    len: u64,
    send: impl Fn(&ToStorage),
    mut next: impl FnMut() -> Vec<u8>,
) -> Vec<u8> {
    let mut read = Vec::new();
    let mut map = None;
    while u64::try_from(read.len()).expect(OWN) < len {
        let offset = u64::try_from(read.len()).expect(OWN);
        let here = |map: &HeldMap| map.lies(offset, len - offset);
        let Some(Lies { stretch, number, at, len }) = map.as_ref().and_then(here) else {
            let want = Want::Waits { offset, len: len - offset };
            send(&ToStorage::ReadStream { stream, track: 0, want });
            map = Some(HeldMap::decode(&next()).expect("a map of the track"));
            continue;
        };
        let file = File::open(Path::new(&track.folder).join(file_name(stretch, number)));
        let mut bytes = vec![0; usize::try_from(len).expect(OWN)];
        file.expect(OWN).seek_read(&mut bytes, at).expect(OWN);
        read.extend_from_slice(&bytes);
    }
    read
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
