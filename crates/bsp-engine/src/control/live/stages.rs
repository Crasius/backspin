//! What the control thread asks of a run's threads that encode (`super`, module doc): what a clip
//! waits for, and their end.
//!
//! - **An end** ([`end`]): a stop, a park, another game, a game that is gone. Nothing comes after
//!   it, so it has no place in the order of submission, as a cut has. First nothing new comes in,
//!   neither pictures nor sound. Then everything that came goes its whole way: the frames that wait
//!   through the pacer and the encoder, the sound's last chunk, full or not, through its encoder,
//!   into the ring and into a recording, whose feeds are still attached. Then the feeds go, and with
//!   them the recording is over. Whoever ends the stages for good closes the capture after that. A
//!   recording that was cut at the end's key instead lost its last picture, which the pacer still
//!   held, and up to a chunk of its last tone.
//! - **A clip's wait** ([`ask`]): the threads that still hold something of it answer once everything
//!   they were handed is in the ring (`crate::ring::order`).

use std::sync::Arc;

use bsp_model::time::Timestamp;

use super::Live;
use super::detector;
#[cfg(test)]
use super::threadless;
use crate::audio::AudioCommand;
use crate::frame::encode::EncoderCommand;
use crate::frame::video::VideoStage;
use crate::ring::order::{Answers, Wake, answers};
use crate::stats::StageCounters;

/// Ends what runs of the stages (module doc, An end); the capture's session stays, parked, and so do
/// the feeds that wait in the buffer. Ends nothing twice.
pub(crate) fn end(live: &mut Live, counters: &StageCounters) {
    live.park_capture();
    #[cfg(test)]
    if let Some(took) = live.threadless.as_mut() {
        *took = threadless::Took::default();
    }
    let (video, mut audio) = (live.video.take(), live.audio.take());
    // The video thread works off what waits while the sound's captures end.
    if let Some(video) = &video {
        video.stop();
    }
    if let Some(audio) = audio.as_mut() {
        audio.end_captures(counters);
    }
    drop(video.and_then(VideoStage::end));
    if let Some(audio) = audio {
        audio.stop(counters);
    }
}

/// Asks the threads that still hold something of a clip up to `end` to answer once the ring has it
/// (module doc); `None` when no thread does: the ring holds it, or the buffer is parked. `wake` is
/// called with each answer.
pub(crate) fn ask(live: &Live, end: Timestamp, wake: &Wake) -> Option<Arc<Answers>> {
    #[cfg(test)]
    if let Some(took) = live.threadless.as_ref() {
        return took.ask(wake);
    }
    let holds_picture = live.ring.newest_video().is_none_or(|newest| newest < end);
    let video = live.video.as_ref().filter(|_| holds_picture);
    let audio = live.audio.as_ref().filter(|audio| audio.encodes());
    let audio = audio.filter(|_| !live.ring.has_sound_until(&live.specs, end));
    if video.is_none() && audio.is_none() {
        return None;
    }
    let (answer, answers) = answers(Arc::clone(wake));
    // A thread that is gone drops the command, and its answer says so.
    if let Some(video) = video {
        let _taken = video.send(EncoderCommand::Cut(answer.clone()));
    }
    if let Some(audio) = audio {
        let _taken = audio.command(AudioCommand::Cut(answer));
    }
    Some(answers)
}

/// Hands on the commands a thread had no place for (`crate::frame::outbox`), and takes back what the
/// video thread let go.
pub(crate) fn flush(live: &Live) {
    detector::tidy(live);
    if let Some(video) = live.video.as_ref() {
        video.flush();
    }
    if let Some(audio) = live.audio.as_ref() {
        audio.flush();
    }
}
