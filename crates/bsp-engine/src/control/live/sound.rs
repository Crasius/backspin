//! The sound of stages that begin (`super`, module doc, Start and Resume): opened beside the
//! picture, and before its capture begins.
//!
//! - **Why first.** Nothing of a buffer or a stretch is older than its first keyframe, the capture's
//!   first arrival (`bsp_ring`, Stretches). A sound that opens after it leaves the start of the
//!   first clip silent: 54 and 245 ms in two of four starts beside a loaded PC, while a start opened
//!   its sound behind its picture [measured: Windows 11 build 26300, two games in turn].
//! - **Beside.** The tracks open one after the other (`crate::audio`) on a thread of their own
//!   ([`Opening`]) while the control thread sets up the encoder, the conversion and the video thread.
//!   They need no device.
//! - **The wait.** Then the control thread waits for "opened" once, for at most [`SOUND_FIRST`],
//!   and begins the capture ([`first`]). A sound that did not open ends the wait as one that did.
//! - **Late.** A sound Windows takes longer for costs no picture. It joins when it opens, and every
//!   packet of it carries the time of its first sample, so a file shows it where it belongs, after
//!   silence (`crate::clips::timeline`). The control thread waits for it once the picture runs
//!   ([`beside`]): the tracks are the buffer's from then on, which stops them with its other stages.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_model::clip::AudioTrackKind;

use super::{Live, LiveStart};
use crate::audio::{AudioEncoding, AudioStart, AudioTracks};
use crate::config;

/// How long the picture waits for its sound (module doc, The wait), our own number: in four starts
/// beside a loaded PC the sound was open 14, 21, 271 and 285 ms after the detector had been set up
/// [measured: Windows 11 build 26300]. Without a bound a sound that hangs would keep the picture
/// away: a process loopback for 5 s before it fails (`bsp_audio` module `activation`), a driver's
/// own calls for as long as they take.
pub(super) const SOUND_FIRST: Duration = Duration::from_millis(300);

/// The tracks that opened, and the others with their error.
pub(super) type Opened = (AudioTracks, Vec<(AudioTrackKind, String)>);

/// A sound that opens on a thread of its own (module doc, Beside).
pub(super) struct Opening<S = Opened> {
    /// Closes when the opening is over, whatever came of it.
    over: Receiver<()>,
    thread: io::Result<JoinHandle<S>>,
    /// Told when a wait begins, for a test that opens the sound only then.
    #[cfg(test)]
    waits: Option<mpsc::Sender<()>>,
}

impl<S: Send + 'static> Opening<S> {
    fn begin(open: impl FnOnce() -> S + Send + 'static) -> Self {
        let (opens, over) = mpsc::channel();
        let thread = thread::Builder::new().name("bsp-engine sound".to_owned()).spawn(move || {
            let opened = open();
            drop(opens);
            opened
        });
        Self {
            over,
            thread,
            #[cfg(test)]
            waits: None,
        }
    }

    /// Returns once the opening is over, or after `at_most`.
    fn wait(&self, at_most: Duration) {
        #[cfg(test)]
        if let Some(waits) = &self.waits {
            waits.send(()).unwrap();
        }
        if self.over.recv_timeout(at_most) == Err(RecvTimeoutError::Timeout) {
            tracing::warn!(
                "the sound is not open after {} ms: the picture begins without it",
                at_most.as_millis()
            );
        }
    }

    /// What the opening brought, once it is over.
    fn end(self) -> Result<S, String> {
        let thread = self.thread.map_err(|error| format!("the thread that opens it: {error}"))?;
        thread.join().map_err(|_| "the thread that opens it panicked".to_owned())
    }
}

/// Begins the capture with `begin` behind the opening of `sound`, or after `at_most` (module doc,
/// The wait); at once without one, for stages whose sound runs on.
pub(super) fn first<S: Send + 'static, T>(
    sound: Option<&Opening<S>>,
    at_most: Duration,
    begin: impl FnOnce() -> T,
) -> T {
    if let Some(sound) = sound {
        sound.wait(at_most);
    }
    begin()
}

/// Runs `picture`, which begins the video stages, while `open` opens the sound (module doc, Beside
/// and Late); what `picture` returned and the tracks that did not open. The ones that did are
/// `live`'s, whatever became of the picture.
pub(super) fn beside<T>(
    live: &mut Live,
    open: impl FnOnce() -> Opened + Send + 'static,
    picture: impl FnOnce(&mut Live, &Opening) -> T,
) -> (T, Vec<(AudioTrackKind, String)>) {
    let sound = Opening::begin(open);
    let began = picture(live, &sound);
    let failed = match sound.end() {
        Ok((tracks, failed)) => {
            live.audio = Some(tracks);
            failed
        }
        Err(error) => vec![(AudioTrackKind::Game, error)],
    };
    (began, failed)
}

/// Opens the audio tracks of `start`'s game into `live`'s ring, on the thread that calls it.
pub(super) fn tracks(
    live: &Live,
    start: LiveStart<'_>,
) -> impl FnOnce() -> Opened + Send + use<> + 'static {
    let audio = AudioStart {
        sources: config::audio_sources(&start.settings.audio, start.sighting.pid),
        encoding: AudioEncoding {
            bitrate: start.settings.audio.bitrate,
            clock: start.clock.clone(),
            ring: Arc::clone(&live.ring),
            specs: Arc::clone(&live.specs),
            counters: Arc::clone(start.counters),
        },
    };
    move || AudioTracks::start(audio)
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
