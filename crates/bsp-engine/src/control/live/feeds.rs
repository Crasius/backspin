//! A recording's feeds on a run's buffer (`super`, module doc, Device loss and A recording
//! waits): handed to the encoder and audio threads that run, kept here while no encoder thread
//! runs (a device rebuild) or while the buffer waits for its resume, then handed on or cut.

use super::Live;
use crate::audio::AudioCommand;
use crate::frame::encode::EncoderCommand;
use crate::recording::Feeds;
use crate::recording::feed::{Cut, FeedProducer};

/// The feeds a test's buffer without threads took ([`Live::without_threads`]), held as its encoder
/// and audio threads would hold them. A dropped feed is its stream's end, so without this the
/// recording's writer would end at once and report at a moment no test chose.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Took {
    pub(super) video: Option<FeedProducer>,
    pub(super) audio: Option<FeedProducer>,
}

/// Hands a recording's feeds to the encoder and audio threads; during a rebuild the video feed
/// waits in the buffer (`super`, module doc, Device loss), and while the buffer is parked both
/// wait for its resume (`super`, module doc, A recording waits). A feed a thread does not take
/// is dropped, which the writer sees as that stream's end.
pub(crate) fn start(live: &mut Live, feeds: Feeds) {
    let Feeds { video, audio } = feeds;
    if live.parked.is_some() {
        live.feed = Some(video);
        live.audio_feed = Some(audio);
        return;
    }
    if live.rebuild.is_some_and(|r| !r.given_up) {
        live.feed = Some(video);
    } else {
        send(live, video);
    }
    send_audio(live, audio);
}

/// Whether a recording can start on `live`: its stages run, or its resume is still tried
/// (`super`, module doc, A recording waits).
pub(crate) fn takes_recording(live: &Live) -> bool {
    live.parked.is_none() || live.resume.is_some_and(|resume| !resume.given_up)
}

/// Hands the feeds that waited for the resume to the stages that run again (`super`, module
/// doc, A recording waits).
pub(super) fn hand_waiting(live: &mut Live) {
    if let Some(video) = live.feed.take() {
        send(live, video);
    }
    if let Some(audio) = live.audio_feed.take() {
        send_audio(live, audio);
    }
}

/// Ends the feeds that waited for a resume whose tries are spent (`super`, module doc, A
/// recording waits): the writer finishes the file it has, cut as [`Cut::CaptureLost`].
pub(super) fn cut_waiting(live: &mut Live) {
    if let Some(video) = live.feed.take() {
        video.cut(Cut::CaptureLost);
    }
    live.audio_feed = None;
}

/// Hands a recording's video feed to the running encoder thread.
pub(super) fn send(live: &mut Live, video: FeedProducer) {
    #[cfg(test)]
    if let Some(took) = live.threadless.as_mut() {
        took.video = Some(video);
        return;
    }
    let sent = live
        .encode
        .as_ref()
        .is_some_and(|(_, c)| c.try_send(EncoderCommand::StartFeed(video)).is_ok());
    if !sent {
        tracing::error!("the encoder thread did not take the recording's feed");
    }
}

/// Hands a recording's audio feed to the running audio thread. A buffer without audio tracks has
/// none; the feed simply ends.
fn send_audio(live: &mut Live, audio: FeedProducer) {
    #[cfg(test)]
    if let Some(took) = live.threadless.as_mut() {
        took.audio = Some(audio);
        return;
    }
    let _audio_taken =
        live.audio.as_ref().is_some_and(|a| a.command(AudioCommand::StartFeed(audio)));
}

/// Tells both threads to drop a recording's feeds; feeds that wait in the buffer drop here.
pub(crate) fn stop(live: &mut Live) {
    if live.parked.is_some() {
        live.feed = None;
        live.audio_feed = None;
        return;
    }
    #[cfg(test)]
    if let Some(took) = live.threadless.as_mut() {
        *took = Took::default();
        live.feed = None;
        return;
    }
    if live.feed.take().is_none() {
        let sent =
            live.encode.as_ref().is_some_and(|(_, c)| c.try_send(EncoderCommand::StopFeed).is_ok());
        if !sent {
            tracing::error!("the encoder thread did not take the recording's stop");
        }
    }
    let _audio_taken = live.audio.as_ref().is_some_and(|a| a.command(AudioCommand::StopFeed));
}
