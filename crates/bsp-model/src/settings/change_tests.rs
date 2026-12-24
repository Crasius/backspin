//! The change classes: what a change of each field does to the running game, and that only the
//! game's effective settings count.

use super::*;
use crate::clip::VideoCodec;
use crate::game::GameId;
use crate::settings::{
    BufferStorage, CaptureSource, OutputResolution, RateControl, RecordingSettings, SharpRegion,
    SharpRegions,
};
use crate::time::TimeSpan;
use crate::units::Bitrate;

type Edit = fn(&mut Settings);

#[test]
fn each_field_has_the_class_of_what_the_pipeline_built_from_it() {
    use ChangeClass::{Live, NextUse, Restart};
    let cases: [(GameField, Edit, ChangeClass); 22] = [
        // The window thread's gate takes them with the next status refresh.
        (GameField::Input, |s| s.recording.input = false, Live),
        (GameField::InputKeys, |s| s.recording.input_keys.clear(), Live),
        // Read when a session starts.
        (GameField::InputDepth, |s| s.recording.input_depth = false, NextUse),
        (GameField::ClipLength, |s| s.recording.clip_length = TimeSpan::from_secs(30), NextUse),
        (
            GameField::ShortClipLength,
            |s| s.recording.short_clip_length = TimeSpan::from_secs(10),
            NextUse,
        ),
        (GameField::BufferWithGame, |s| s.recording.buffer_with_game = false, NextUse),
        (
            GameField::RateControl,
            |s| s.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(80)),
            Live,
        ),
        // The switch between a bitrate and constant quality.
        (GameField::RateControl, |s| s.recording.rate_control = RateControl::Quality(28), Live),
        (GameField::ReplayBuffer, |s| s.recording.replay_buffer = TimeSpan::from_secs(300), Live),
        (GameField::Cursor, |s| s.recording.cursor = true, Live),
        (
            GameField::SharpRegions,
            |s| s.recording.sharp_regions = SharpRegions::from_slice(&[SharpRegion::CENTRE]),
            Live,
        ),
        (GameField::Codec, |s| s.recording.codec = VideoCodec::Hevc, Restart),
        (GameField::FrameRate, |s| s.recording.frame_rate = 60, Restart),
        (
            GameField::Resolution,
            |s| s.recording.resolution = OutputResolution::Height(1080),
            Restart,
        ),
        // The default is the SSD.
        (GameField::BufferStorage, |s| s.recording.buffer_storage = BufferStorage::Memory, Restart),
        (GameField::Hdr, |s| s.recording.hdr = true, Restart),
        (GameField::FullChroma, |s| s.recording.full_chroma = true, Restart),
        (GameField::Capture, |s| s.recording.capture = CaptureSource::Monitor, Restart),
        (GameField::SystemAudio, |s| s.audio.system = true, Restart),
        (GameField::Microphone, |s| s.audio.microphone = true, Restart),
        (GameField::AudioBitrate, |s| s.audio.bitrate = Bitrate::from_kbps(128), Restart),
        // Its track is off before and after: nothing records from the device.
        (
            GameField::MicrophoneDevice,
            |s| s.audio.microphone_device = Some("usb".to_owned()),
            NextUse,
        ),
    ];
    let old = Settings::default();
    for (field, edit, class) in cases {
        let mut new = old.clone();
        edit(&mut new);
        assert_eq!(field.change(&old, &new), Some(class), "{field:?}");
        assert_eq!(change_class(&old, &new), Some(class), "{field:?} alone");
        let others = GameField::ALL.iter().filter(|other| **other != field);
        let changed: Vec<_> = others.filter(|other| other.change(&old, &new).is_some()).collect();
        assert!(changed.is_empty(), "{field:?} also changed {changed:?}");
    }
    let covered: std::collections::BTreeSet<GameField> = cases.iter().map(|c| c.0).collect();
    assert_eq!(covered.len(), GameField::ALL.len(), "a case for every field");
}

#[test]
fn a_microphone_device_restarts_only_while_its_track_records() {
    let mut old = Settings::default();
    old.audio.microphone = true;
    let mut new = old.clone();
    new.audio.microphone_device = Some("usb".to_owned());
    assert_eq!(GameField::MicrophoneDevice.change(&old, &new), Some(ChangeClass::Restart));
    // Turned on together with its device: the track's own change restarts anyway.
    let off = Settings::default();
    assert_eq!(GameField::MicrophoneDevice.change(&off, &new), Some(ChangeClass::Restart));
    assert_eq!(change_class(&off, &new), Some(ChangeClass::Restart));
}

#[test]
fn several_changes_have_the_class_of_the_largest_and_another_gpu_restarts() {
    let old = Settings::default();
    assert_eq!(change_class(&old, &old), None);
    let mut new = old.clone();
    new.recording.clip_length = TimeSpan::from_secs(30);
    new.recording.cursor = true;
    assert_eq!(change_class(&old, &new), Some(ChangeClass::Live));
    new.recording.frame_rate = 60;
    assert_eq!(change_class(&old, &new), Some(ChangeClass::Restart));

    let mut gpu = old.clone();
    gpu.general.gpu = Some(7.into());
    assert_eq!(change_class(&old, &gpu), Some(ChangeClass::Restart));
    // What no pipeline was built from is no change of this kind.
    let mut other = old.clone();
    other.auto_clips.verdict_labels = !old.auto_clips.verdict_labels;
    other.general.clip_sound = !old.general.clip_sound;
    assert_eq!(change_class(&old, &other), None);
    assert!(ChangeClass::NextUse < ChangeClass::Live && ChangeClass::Live < ChangeClass::Restart);
}

/// The classes compare what one game runs on: a change it does not follow, and a change to
/// another game's own values, change nothing for it.
#[test]
fn only_the_effective_settings_of_the_game_count() {
    let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
    let mut old = Settings::default();
    let own = RecordingSettings { frame_rate: 240, ..old.recording };
    old.per_game.set(&cs2, GameField::FrameRate, &Settings { recording: own, ..old.clone() });

    // All games go to 60 fps: THE FINALS restarts, CS2 keeps its own 240.
    let mut new = old.clone();
    new.recording.frame_rate = 60;
    let class = |game: &GameId| change_class(&old.for_game(game), &new.for_game(game));
    assert_eq!(class(&finals), Some(ChangeClass::Restart));
    assert_eq!(class(&cs2), None);

    // CS2's own bitrate changes: live for CS2, nothing for THE FINALS.
    let mut new = old.clone();
    let rate = RateControl::Bitrate(Bitrate::from_mbps(50));
    new.per_game.add(&cs2).recording.rate_control = Some(rate);
    let class = |game: &GameId| change_class(&old.for_game(game), &new.for_game(game));
    assert_eq!(class(&cs2), Some(ChangeClass::Live));
    assert_eq!(class(&finals), None);
}
