//! What a pass reads and writes, on threads beside the one that gives the card its work: the clip's
//! samples ([`Samples`]), the new packets ([`Packets`]) and the layers (`super::layers`).
//!
//! - **The card's thread touches no file.** A disk that wakes up or a share that went away holds
//!   whoever reads for seconds or for good, and the card has to be free as soon as a pause or a cancel
//!   asks for it.
//! - **A [`lane`]** joins each of them with the card's thread: items in their order, a few at most. Every
//!   wait on one ends with the try ([`Turn::ends`]): the card's thread leaves at once, the card goes
//!   back, and only then is a thread waited for that still hangs in its file
//!   (`Control::on_the_card`).
//! - **Buffers go back** the way they came ([`Taker::give_back`], [`Giver::spare`]), so a pass has as
//!   many as are on their way: at most [`ROOM`] and the two in hand, in each direction.

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::Scope;

use bsp_media::FrameData;
use bsp_model::clip::VideoCodec;

use crate::export::ExportError;
use crate::export::control::{Turn, Wait};
use crate::export::source::Clip;
use crate::export::spool::{Spool, SpoolReader};

/// The samples or packets on their way. Ours: enough that one slow access holds up nothing; a frame at
/// 4K has some hundred KB.
const ROOM: usize = 4;

/// The way of a [`lane`].
struct Way<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
    room: usize,
}

struct State<T> {
    items: VecDeque<T>,
    spare: Vec<T>,
    end: End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Open,
    /// The giver is done: what is on its way is still taken.
    Given,
    /// Nobody takes or gives any more.
    Cut,
}

impl<T> Way<T> {
    /// The state holds no invariant a panic could break, so a poisoned lock is still good.
    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state once `is_waiting` no longer holds.
    fn after(&self, is_waiting: impl Fn(&State<T>) -> bool) -> MutexGuard<'_, State<T>> {
        let waited = self.changed.wait_while(self.state(), |state| is_waiting(state));
        waited.unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, end: End) {
        self.state().end = end;
        self.changed.notify_all();
    }
}

impl<T: Send> Wait for Way<T> {
    fn end(&self) {
        self.set(End::Cut);
    }
}

/// The end of a [`lane`] that gives; dropped, it is done.
pub(crate) struct Giver<T>(Arc<Way<T>>);

/// The end that takes; dropped, the giver's next item is refused.
pub(crate) struct Taker<T>(Arc<Way<T>>);

/// A way for items from one thread to another, `room` of them at once (module doc). It is cut when
/// `turn` is over.
pub(crate) fn lane<T: Send + 'static>(room: usize, turn: &Turn<'_>) -> (Giver<T>, Taker<T>) {
    let state = State { items: VecDeque::with_capacity(room), spare: Vec::new(), end: End::Open };
    let way = Arc::new(Way { state: Mutex::new(state), changed: Condvar::new(), room });
    turn.ends(&(Arc::clone(&way) as Arc<dyn Wait>));
    (Giver(Arc::clone(&way)), Taker(way))
}

impl<T> Giver<T> {
    /// Gives `item` once there is room; `false` when nobody takes it any more.
    pub(crate) fn put(&self, item: T) -> bool {
        let is_full = |state: &State<T>| state.end != End::Cut && state.items.len() >= self.0.room;
        let mut state = self.0.after(is_full);
        if state.end == End::Cut {
            return false;
        }
        state.items.push_back(item);
        drop(state);
        self.0.changed.notify_all();
        true
    }

    /// An item that was given back.
    pub(crate) fn spare(&self) -> Option<T> {
        self.0.state().spare.pop()
    }
}

impl<T> Drop for Giver<T> {
    fn drop(&mut self) {
        let mut state = self.0.state();
        if state.end == End::Open {
            state.end = End::Given;
        }
        drop(state);
        self.0.changed.notify_all();
    }
}

impl<T> Taker<T> {
    /// The next item, waited for; `None` once no more comes.
    pub(crate) fn take(&self) -> Option<T> {
        let mut state = self.0.after(|state| state.end == End::Open && state.items.is_empty());
        if state.end == End::Cut {
            return None;
        }
        let item = state.items.pop_front();
        drop(state);
        self.0.changed.notify_all();
        item
    }

    /// Hands `item` to the giver, to be used again.
    pub(crate) fn give_back(&self, item: T) {
        self.0.state().spare.push(item);
    }
}

impl<T> Drop for Taker<T> {
    fn drop(&mut self) {
        self.0.set(End::Cut);
    }
}

/// Work on a thread of its own, and what it comes to (module doc).
pub(crate) struct Beside<R>(Taker<Result<R, ExportError>>);

impl<R: Send + 'static> Beside<R> {
    /// Does `work` on the thread `name` of `files`, which waits for it after the card is free.
    pub(crate) fn start<'scope>(
        files: &'scope Scope<'scope, '_>,
        name: &str,
        turn: &Turn<'_>,
        work: impl FnOnce() -> Result<R, ExportError> + Send + 'scope,
    ) -> Result<Self, ExportError> {
        let (says, heard) = lane(1, turn);
        let said = move || {
            says.put(work());
        };
        let thread = std::thread::Builder::new().name(format!("bsp-export-{name}"));
        let started = thread.spawn_scoped(files, said);
        started.map_err(|error| ExportError::Thread(error.to_string()))?;
        Ok(Self(heard))
    }

    /// What the work came to, waited for as long as the try lasts.
    pub(crate) fn finish(&self) -> Result<R, ExportError> {
        self.0.take().unwrap_or_else(|| Err(ended_early()))
    }

    /// Why the work ended before its time; after a try that is over the answer says nothing, and
    /// nobody hears it (`Control::on_the_card`).
    pub(crate) fn failure(&self) -> ExportError {
        self.finish().err().unwrap_or_else(ended_early)
    }
}

fn ended_early() -> ExportError {
    ExportError::Thread("the work beside the pictures ended before them".to_owned())
}

/// The samples of a clip's part, from its keyframe on, read ahead of the decoder.
pub(crate) struct Samples {
    read: Taker<FrameData>,
    reading: Beside<()>,
}

impl Samples {
    pub(crate) fn of<'scope>(
        clip: &'scope Clip,
        files: &'scope Scope<'scope, '_>,
        turn: &Turn<'_>,
    ) -> Result<Self, ExportError> {
        let (samples, read) = lane::<FrameData>(ROOM, turn);
        let work = move || {
            for index in clip.key..=clip.last {
                let mut data = samples.spare().unwrap_or_default();
                if index == clip.key {
                    clip.file.read_start(clip.video, index, &mut data)?;
                } else {
                    clip.file.read_frame(clip.video, index, &mut data)?;
                }
                if !samples.put(data) {
                    break;
                }
            }
            Ok(())
        };
        Ok(Self { read, reading: Beside::start(files, "read", turn, work)? })
    }

    /// What the next frame needs.
    pub(crate) fn next(&self) -> Result<FrameData, ExportError> {
        self.read.take().ok_or_else(|| self.reading.failure())
    }

    pub(crate) fn give_back(&self, data: FrameData) {
        self.read.give_back(data);
    }
}

/// One frame as the encoder wrote it, and whether it is a keyframe.
type Packet = (Vec<u8>, bool);

/// The packets of the new video on their way into its spool.
pub(crate) struct Packets {
    given: Giver<Packet>,
    writing: Beside<SpoolReader>,
}

impl Packets {
    /// Keeps the packets of `codec`, about `frames` of them, beside `destination`.
    pub(crate) fn into_spool<'scope>(
        (destination, codec, frames): (PathBuf, VideoCodec, usize),
        files: &'scope Scope<'scope, '_>,
        turn: &Turn<'_>,
    ) -> Result<Self, ExportError> {
        let (given, packets) = lane::<Packet>(ROOM, turn);
        let write = move || -> io::Result<SpoolReader> {
            let mut spool = Spool::create(&destination, codec, frames)?;
            while let Some(packet) = packets.take() {
                spool.push(&packet.0, packet.1)?;
                packets.give_back(packet);
            }
            spool.finish()
        };
        let work = move || write().map_err(ExportError::Write);
        Ok(Self { given, writing: Beside::start(files, "write", turn, work)? })
    }

    /// Appends one frame.
    pub(crate) fn push(&self, data: &[u8], keyframe: bool) -> Result<(), ExportError> {
        let (mut packet, _) = self.given.spare().unwrap_or_default();
        packet.clear();
        packet.extend_from_slice(data);
        if self.given.put((packet, keyframe)) { Ok(()) } else { Err(self.writing.failure()) }
    }

    /// The spool with every packet.
    pub(crate) fn finish(self) -> Result<SpoolReader, ExportError> {
        drop(self.given);
        self.writing.finish()
    }
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
