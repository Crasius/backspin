//! A recording's feeds on a run's buffer (`super`, module doc, Device loss and A recording
//! waits): handed to the video and audio threads that run, kept here while no video thread
//! runs (a device rebuild) or while the buffer waits for its resume, then handed on or cut.

use bsp_model::time::Timestamp;

use super::Live;
#[cfg(test)]
use super::threadless;
use crate::audio::AudioCommand;
use crate::frame::encode::EncoderCommand;
use crate::recording::feed::{Cut, FeedProducer};
use crate::recording::{AudioFeeds, Feeds};

/// Hands a recording's feeds to the video and audio threads; during a rebuild the video feed
/// waits in the buffer (`super`, module doc, Device loss), and while the buffer is parked both
/// wait for its resume (`super`, module doc, A recording waits). A feed a thread does not take
/// is dropped, which the writer sees as that stream's end.
pub(crate) fn start(live: &mut Live, feeds: Feeds) {
    let Feeds { video, audio } = feeds;
    if live.parked.is_some() {
        live.feed = Some(video);
        live.audio_feeds = audio;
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
    let audio = std::mem::take(&mut live.audio_feeds);
    if !audio.is_empty() {
        send_audio(live, audio);
    }
}

/// Ends the feeds that waited for a resume whose tries are spent (`super`, module doc, A
/// recording waits): the writer finishes the file it has, cut as [`Cut::CaptureLost`].
pub(super) fn cut_waiting(live: &mut Live) {
    if let Some(video) = live.feed.take() {
        video.cut(Cut::CaptureLost);
    }
    live.audio_feeds.clear();
}

/// Hands a recording's video feed to the running video thread.
pub(super) fn send(live: &mut Live, video: FeedProducer) {
    #[cfg(test)]
    if let Some(took) = live.threadless.as_mut() {
        took.video = Some(video);
        return;
    }
    let running = live.video.as_ref();
    if !running.is_some_and(|stage| stage.send(EncoderCommand::StartFeed(video))) {
        tracing::error!("no video thread runs that takes the recording's feed");
    }
}

/// Hands a recording's audio feeds to the running audio thread. A buffer without audio tracks has
/// none; the feeds simply end.
fn send_audio(live: &mut Live, audio: AudioFeeds) {
    #[cfg(test)]
    if let Some(took) = live.threadless.as_mut() {
        took.audio = audio;
        return;
    }
    let _audio_taken =
        live.audio.as_ref().is_some_and(|a| a.command(AudioCommand::StartFeed(audio)));
}

/// Tells both threads that the recording ends behind what they were handed so far
/// (`crate::ring::order`); feeds that wait in the buffer drop here.
pub(crate) fn stop(live: &mut Live) {
    if live.parked.is_some() {
        live.feed = None;
        live.audio_feeds.clear();
        return;
    }
    #[cfg(test)]
    if let Some(took) = live.threadless.as_mut() {
        *took = threadless::Took::default();
        live.feed = None;
        return;
    }
    if live.feed.take().is_none() {
        let running = live.video.as_ref();
        if !running.is_some_and(|stage| stage.send(EncoderCommand::StopFeed)) {
            tracing::error!("the video thread is gone with the recording's feed");
        }
    }
    let _audio_taken = live.audio.as_ref().is_some_and(|a| a.command(AudioCommand::StopFeed));
}

/// The recording's pictures ended at `at`: each sound track ends its feed there
/// (`crate::audio`, Boundaries).
pub(crate) fn end_sound(live: &Live, at: Timestamp) {
    let _audio_taken = live.audio.as_ref().is_some_and(|a| a.command(AudioCommand::EndFeed(at)));
}
