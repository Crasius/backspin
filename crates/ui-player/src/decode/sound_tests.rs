//! Whether the output's stream runs, in the orders two threads can come to: the test stands in for
//! the decode thread and for the UI, and the null output takes the mix when the test says so.

use std::sync::{Arc, mpsc};

use bsp_media::Mp4File;
use bsp_media::test_support::{TempDir, write_clip};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp, WallTime};

use super::SoundPart;
use crate::audio::device::OutputStream;
use crate::audio::shared::{Device, Shared};
use crate::decode::{Sound, Wake};

struct Rig {
    part: SoundPart,
    shared: Arc<Shared>,
    file: Mp4File,
    clock: Arc<ManualClock>,
    wake: Wake,
    _dir: TempDir,
}

impl Rig {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let path = dir.join("clip.mp4");
        write_clip(&path, &[AudioTrackKind::Game], None);
        let file = Mp4File::open(&path).unwrap();
        let clock =
            Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
        let thread = std::thread::current();
        let of_the_part = Arc::clone(&clock) as Arc<dyn Clock>;
        let part = SoundPart::new(&file, Sound::Null, of_the_part, thread.clone()).unwrap();
        let shared = part.shared();
        Self { part, shared, file, clock, wake: Arc::new(move || thread.unpark()), _dir: dir }
    }

    fn play(&mut self, epoch: u64) {
        self.part.play(&self.file, TimeSpan::ZERO, epoch);
        assert!(self.runs(), "a play's output runs");
        while !self.shared.is_acked(epoch) {
            std::thread::park();
        }
        self.part.service(&self.file);
    }

    /// The output hands out the next 20 ms; the frames of sound among them.
    fn hear(&mut self) -> u64 {
        // One that stands would hand out nothing, however long the test waited.
        assert!(self.runs(), "the output runs");
        self.clock.advance(TimeSpan::from_millis(20));
        self.shared.null_look(&self.wake);
        loop {
            match self.shared.reading() {
                Some(reading) if reading.stamp == self.clock.now() => return reading.buffer,
                _ => std::thread::park(),
            }
        }
    }

    fn runs(&self) -> bool {
        self.shared.device() == Device::Live
            && matches!(&self.part.stream, Some(OutputStream::Null(null)) if !null.is_resting())
    }
}

/// Regression: a seek that waits for its picture holds the sound, and the stream was stopped for a
/// pause that nobody had asked for. Nothing started it again, and the clock that follows the sound
/// stood still for good.
#[test]
fn a_play_that_waits_for_its_picture_keeps_the_output_running() {
    let mut rig = Rig::new("held-sound");
    // The UI seeks and holds (`player::transport`), and the thread starts the sound.
    rig.shared.hold();
    rig.play(1);
    // The video's frame takes long: the output hands out silence, and the thread looks after the
    // sound before the UI has seen the frame.
    assert_eq!((rig.hear(), rig.hear()), (0, 0));
    rig.part.service(&rig.file);
    assert!(rig.runs(), "nobody paused");
    // The UI takes the frame and lets the clock follow the sound.
    rig.shared.play(1);
    assert_eq!(rig.hear(), 960, "it sounds without another word to the thread");
}

/// Nobody sees a long clip play, so nothing asks the player to look before its end: it hears when the
/// sound leads its clock no longer.
#[test]
fn the_player_hears_once_that_the_sound_ended_or_lost_its_device() {
    let mut rig = Rig::new("sound-over");
    rig.shared.play(1);
    rig.play(1);
    let mut told = 0;
    while rig.shared.reading().is_none_or(|reading| !reading.drained) {
        assert_eq!(told, 0, "it still sounds");
        rig.hear();
        told += u32::from(rig.part.service(&rig.file));
    }
    assert_eq!(told, 1, "it played out");
    assert!(!rig.part.service(&rig.file), "told already");

    rig.shared.play(2);
    rig.play(2);
    assert_eq!(rig.hear(), 960);
    assert!(!rig.part.service(&rig.file));
    rig.shared.set_device(Device::Failed);
    assert!(rig.part.service(&rig.file), "no device takes it");
    assert!(!rig.part.service(&rig.file), "told already");
}

/// Regression: whoever moves the clock waits for the sound of a play, and heard of it only with the next
/// moment, which it would not have let come.
#[test]
fn the_player_hears_of_a_segment_that_is_taken_on_while_the_clock_stands() {
    let mut rig = Rig::new("told-of-a-segment");
    let (tell, told) = mpsc::channel();
    let (shared, unpark) = (Arc::downgrade(&rig.shared), Arc::clone(&rig.wake));
    rig.wake = Arc::new(move || {
        let reading = shared.upgrade().and_then(|shared| shared.reading());
        let _test_ended = tell.send(reading.map(|reading| (reading.epoch, reading.stamp)));
        unpark();
    });
    rig.shared.play(1);
    rig.play(1);
    rig.hear();
    rig.shared.play(2);
    rig.play(2);
    // The output's thread ends with it, and has told all it had to.
    drop(rig.part);
    assert!(told.try_iter().any(|said| said == Some((2, rig.clock.now()))));
}

#[test]
fn a_pause_that_faded_out_stops_the_output_and_a_device_that_went_meanwhile_is_replaced() {
    let mut rig = Rig::new("rested-sound");
    rig.shared.play(1);
    rig.play(1);
    assert_eq!(rig.hear(), 960);
    rig.shared.pause();
    assert_eq!(rig.hear(), 240, "the fade");
    rig.part.service(&rig.file);
    assert!(rig.runs(), "it may still sound");
    assert_eq!(rig.hear(), 0);
    rig.part.service(&rig.file);
    assert!(!rig.runs(), "silent and paused");
    rig.shared.play(2);
    rig.play(2);
    assert_eq!(rig.hear(), 960, "the same stream goes on");

    // Paused again, and the device goes while the stream stands: nothing tells the thread.
    rig.shared.pause();
    assert_eq!((rig.hear(), rig.hear()), (240, 0));
    rig.part.service(&rig.file);
    let Some(OutputStream::Null(null)) = &mut rig.part.stream else { panic!("no output") };
    null.gone = true;
    rig.shared.play(3);
    rig.play(3);
    assert_eq!(rig.hear(), 960, "another stream plays");
}
