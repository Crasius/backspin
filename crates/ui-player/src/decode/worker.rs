//! The decode thread's loop: open and describe the clip, decode the poster, then in turn take the
//! UI's commands, look after the sound and decode one video sample, and park when nothing is left.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError};

use bsp_decode::Gpu;
use bsp_media::Mp4File;
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Clock;
use bsp_model::units::FrameRate;

use super::sound::{SoundPart, mix_slots};
use super::video::{Sink, VideoPart};
use super::{ClipSource, Command, OUTPUTS, Opened, Output, Progress, Role, Sound, Wake};
use crate::share::Share;
use crate::state::{ByteTimes, ClipInfo, FailReason, TrackInfo};

pub(super) struct Start {
    pub clip: ClipSource,
    pub sound: Sound,
    /// The GPU to decode on; `None` for the process's (`bsp_decode::open`).
    pub gpu: Option<Gpu>,
    /// When it may have a decoder.
    pub share: Share,
    pub clock: Arc<dyn Clock>,
    pub wake: Wake,
}

/// Whether the UI waits for `output` (module doc of `decode`, Waking): not for a played frame,
/// which the UI's timer draws when it is due, but for every output under `test-support`.
fn awaited(output: &Output) -> bool {
    cfg!(feature = "test-support")
        || !matches!(output, Output::Frame(frame) if frame.role != Role::Shown)
}

/// The thread's side of the output channel: holds back what does not fit (module doc of
/// `decode`).
pub(super) struct Outbox {
    sender: SyncSender<Output>,
    /// Outputs that did not fit, in order; at most what one step routes.
    held: VecDeque<Output>,
    wake: Wake,
    /// The UI dropped the player.
    closed: bool,
}

impl Outbox {
    pub(super) fn new(sender: SyncSender<Output>, wake: Wake) -> Self {
        Self { sender, held: VecDeque::with_capacity(OUTPUTS), wake, closed: false }
    }

    pub(super) fn push(&mut self, output: Output) {
        if !self.held.is_empty() {
            self.held.push_back(output);
            return;
        }
        let awaited = awaited(&output);
        match self.sender.try_send(output) {
            Ok(()) if awaited => (self.wake)(),
            Ok(()) => {}
            Err(TrySendError::Full(output)) => {
                self.held.push_back(output);
                (self.wake)();
            }
            Err(TrySendError::Disconnected(_)) => self.closed = true,
        }
    }

    /// Sends what was held back, as far as it fits. Each wakes the UI: a play's first frame may be
    /// among them, and [`Self::wake`] came before it was sent.
    fn flush(&mut self) {
        while let Some(output) = self.held.pop_front() {
            match self.sender.try_send(output) {
                Ok(()) => (self.wake)(),
                Err(TrySendError::Full(output)) => {
                    self.held.push_front(output);
                    return;
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.closed = true;
                    self.held.clear();
                    return;
                }
            }
        }
    }

    fn blocked(&self) -> bool {
        !self.held.is_empty()
    }

    /// Wakes the UI for what it waits for and `push` does not wake for: a play's first frame, a sound
    /// that leads the clock no longer.
    pub(super) fn wake(&self) {
        (self.wake)();
    }
}

struct Worker {
    file: Mp4File,
    video: VideoPart,
    sound: Option<SoundPart>,
    inbox: Receiver<Command>,
}

pub(super) fn run(
    start: Start,
    inbox: Receiver<Command>,
    outputs: SyncSender<Output>,
    progress: &Progress,
) {
    let mut outbox = Outbox::new(outputs, Arc::clone(&start.wake));
    match Worker::open(start, inbox) {
        Ok((mut worker, opened)) => {
            outbox.push(Output::Opened(Box::new(opened)));
            // The poster: the first presented frame, with its neighbours for stepping.
            let first = *worker.video.index().presented().start();
            worker.video.show(0, first, true);
            worker.file.will_read(worker.video.track(), worker.video.next_sample());
            // The sound's start too: a clip of two files fetches it while the poster shows, so
            // the first play does not wait for it (`bsp_media::ByteSource::will_read`).
            if let Some(sound) = &worker.sound {
                sound.will_start(&worker.file);
            }
            worker.work(&mut outbox, progress);
        }
        Err(reason) => outbox.push(Output::Failed(reason)),
    }
}

impl Worker {
    fn open(start: Start, inbox: Receiver<Command>) -> Result<(Self, Opened), FailReason> {
        let file = start.clip.open().map_err(|error| FailReason::of(&error))?;
        let video = VideoPart::open(&file, start.gpu, start.share)?;
        let sound = (start.sound != Sound::Off).then(|| {
            SoundPart::new(&file, start.sound, Arc::clone(&start.clock), std::thread::current())
        });
        let sound = sound.flatten();
        let clip = describe(&file, &video);
        let opened = Opened { clip, audio: sound.as_ref().map(SoundPart::shared) };
        Ok((Self { file, video, sound, inbox }, opened))
    }

    fn work(&mut self, outbox: &mut Outbox, progress: &Progress) {
        loop {
            if !self.absorb(progress) {
                return;
            }
            outbox.flush();
            if outbox.closed {
                return;
            }
            // A play's first picture before the sound's refill (`video`, The first frame of a
            // play).
            let sound = self.sound.as_mut().filter(|_| !self.video.starting());
            if sound.is_some_and(|sound| sound.service(&self.file)) {
                outbox.wake();
            }
            let worked = !outbox.blocked()
                && self.video.step(&self.file, &mut Sink { outbox: &mut *outbox, progress });
            if self.video.take_card_gone() {
                outbox.push(Output::CardGone);
            }
            let lost = self.video.lost().or_else(|| self.sound.as_ref().and_then(SoundPart::lost));
            if let Some(reason) = lost {
                // The clip's bytes are gone (`video`, Errors): the thread ends with the clip.
                outbox.push(Output::Failed(reason));
                while outbox.blocked() && !self.is_left() {
                    // The UI unparks after it took outputs, and when it drops the player.
                    std::thread::park();
                    outbox.flush();
                }
                return;
            }
            if !worked {
                // The UI, the output and the stream's error handler unpark (module doc of
                // `decode`, Waking).
                std::thread::park();
            }
        }
    }

    /// Whether the UI dropped the player, whose commands go before it unparks the thread for that. What it still
    /// asked of a clip that is lost is for nobody.
    fn is_left(&self) -> bool {
        self.inbox.try_iter().for_each(drop);
        matches!(self.inbox.try_recv(), Err(TryRecvError::Disconnected))
    }

    /// Takes every command that arrived; `false` once the UI dropped the player.
    fn absorb(&mut self, progress: &Progress) -> bool {
        loop {
            match self.inbox.try_recv() {
                Ok(Command::Show { generation, target, exact }) => {
                    self.video.show(generation, target, exact);
                    self.file.will_read(self.video.track(), self.video.next_sample());
                }
                Ok(Command::Play { generation, from, sound }) => {
                    progress.restart();
                    if let Some(from) = from {
                        self.video.play(generation, from);
                        // Named before the sound's, so a clip of two files fetches both at once
                        // (`bsp_media::ByteSource::will_read`).
                        self.file.will_read(self.video.track(), self.video.next_sample());
                    }
                    if let (Some(part), Some(sound)) = (&mut self.sound, sound) {
                        part.play(&self.file, sound.at, sound.epoch);
                    }
                }
                Ok(Command::Pause) => self.video.pause(),
                Ok(Command::Rest) => self.video.rest(),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }
}

/// The clip as the UI sees it.
fn describe(file: &Mp4File, video: &VideoPart) -> ClipInfo {
    let spec = file.track(video.track()).and_then(|track| track.spec.as_video());
    let kind_of = |track: usize| {
        file.track(track).and_then(|track| track.spec.as_audio()).map(|spec| spec.kind)
    };
    let tracks = mix_slots(file)
        .1
        .into_iter()
        .map(|(track, slot)| TrackInfo {
            kind: kind_of(track).unwrap_or(AudioTrackKind::Game),
            slot,
        })
        .collect();
    // Of a clip of two files the video's file alone would be right; a share of both is near.
    let samples = file.samples(video.track());
    let keyframes = video
        .index()
        .keyframe_times()
        .filter_map(|(index, at)| Some((samples.get(index)?.offset, at)));
    let byte_times = ByteTimes::new(keyframes, file.file_size(), file.duration());
    ClipInfo {
        byte_times,
        duration: file.duration(),
        width: spec.map_or(0, |spec| spec.width),
        height: spec.map_or(0, |spec| spec.height),
        frame_rate: spec.map_or(FrameRate::fps(60), |spec| spec.frame_rate),
        truncated: file.truncated(),
        tracks,
        index: Arc::clone(video.index()),
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    use bsp_media::read::CountingSource;
    use bsp_media::test_support::{TempDir, write_clip};
    use bsp_media::{ByteSource, SourceIdentity};
    use bsp_model::time::{ManualClock, Timestamp, WallTime};

    use super::*;
    use crate::decode::DecodeThread;
    use crate::share::OneDecoder;

    /// A clip whose byte `lost` does not read.
    struct Torn {
        whole: CountingSource,
        lost: u64,
        has_failed: Arc<AtomicBool>,
        /// Hears that the thread that read it is over.
        ended: mpsc::Sender<()>,
    }

    impl Drop for Torn {
        fn drop(&mut self) {
            self.ended.send(()).unwrap();
        }
    }

    impl ByteSource for Torn {
        fn len(&self) -> u64 {
            self.whole.len()
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let is_in = |at: u64| usize::try_from(at).is_ok_and(|at| at < buf.len());
            if self.lost.checked_sub(offset).is_some_and(is_in) {
                self.has_failed.store(true, Ordering::SeqCst);
                return Err(io::ErrorKind::Other.into());
            }
            self.whole.read_at(offset, buf)
        }

        fn identity(&self) -> &SourceIdentity {
            self.whole.identity()
        }

        fn path(&self) -> &Path {
            self.whole.path()
        }
    }

    /// Regression: the thread of a clip that was lost waited for good to say so, when its player closed at that
    /// moment: it looked only whether its words fit, and was woken before they had nowhere to go. It kept its
    /// decoder, and no other clip got one.
    #[test]
    fn a_player_that_closes_ends_a_thread_that_still_has_to_say_its_clip_is_lost() {
        let dir = TempDir::new("lost-and-closed");
        let path = dir.join("clip.mp4");
        write_clip(&path, &[], None);
        let file = Mp4File::open(&path).unwrap();
        // The clip and three pictures fill the channel, which nobody empties here.
        let lost = file.samples(file.video_track().unwrap())[3].offset;
        let has_failed = Arc::new(AtomicBool::new(false));
        let (ended, has_ended) = mpsc::channel();
        let whole = CountingSource::new(std::fs::read(&path).unwrap(), "torn");
        let source = Box::new(Torn { whole, lost, has_failed: Arc::clone(&has_failed), ended });
        let (says, said) = mpsc::channel();
        let wake: Wake = Arc::new(move || {
            if has_failed.load(Ordering::SeqCst) {
                says.send(()).unwrap();
            }
        });
        let share = OneDecoder::default().share().for_clip(Arc::clone(&wake));
        share.takes();
        let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let clip = ClipSource::Bytes { source, layout: None };
        let gpu = Some(bsp_decode::test_support::pattern());
        let clock = Arc::new(clock);
        let mut thread = DecodeThread::spawn(clip, Sound::Off, (gpu, share), clock, wake).unwrap();
        said.recv().unwrap();

        // Halfway through closing it: what it says could still be heard.
        drop(thread.commands.take());
        thread.unpark();
        has_ended.recv().unwrap();
    }
}
