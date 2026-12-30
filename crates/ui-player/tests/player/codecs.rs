//! Every codec the recorder writes in the player, on bsp-decode's pattern backend: AV1, HEVC and
//! H.264 in 4:2:0 and HEVC in 4:4:4 open, seek, step and play, each frame the pattern of its own
//! sample, and so do clips in shapes that other programs write; a clip the GPU refuses fails once with
//! that refusal and stays failed, and nothing decodes it in its place.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsp_decode::test_support::{gone_for, refusing};
use bsp_decode::{DecodeError, Refusal};
use bsp_media::test_support::{
    NAL_FRAMES, TempDir, frames, write_clip, write_full_chroma_clip, write_nal_clip,
};
use bsp_model::clip::VideoCodec;
use bsp_model::time::TimeSpan;
use ui_player::test_support::pattern_samples;
use ui_player::{FailReason, PlayerState};

use crate::support::Rig;

/// A fixture clip of each codec the recorder writes, and whether it is 4:4:4.
pub fn write_each(dir: &TempDir) -> Vec<(String, std::path::PathBuf, bool)> {
    let av1 = dir.join("av1.mp4");
    write_clip(&av1, &[], None);
    let mut clips = vec![("AV1".to_owned(), av1, false)];
    for codec in [VideoCodec::Hevc, VideoCodec::H264] {
        let path = dir.join(&format!("{codec:?}.mp4"));
        write_nal_clip(&path, codec);
        clips.push((format!("{codec:?}"), path, false));
    }
    let full = dir.join("hevc444.mp4");
    write_full_chroma_clip(&full);
    clips.push(("HEVC 4:4:4".to_owned(), full, true));
    clips
}

/// Clips in shapes that other programs write (`bsp-decode/tests/fixtures/README.md`, The foreign clips):
/// pictures stored in another order than they are shown in, also across a keyframe, cropped on all four
/// sides, and with film grain.
pub const FOREIGN: [&str; 4] = ["h264-b", "hevc-open", "h264-crop", "av1-grain"];

pub fn foreign(name: &str) -> PathBuf {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let folder = Path::new(&tested).join("../bsp-decode/tests/fixtures/foreign");
    folder.join(name).with_extension("mp4")
}

/// The walk of a foreign clip, which has 24 frames and its second keyframe at 12.
pub fn walk_foreign(rig: &mut Rig, shows: &dyn Fn(&Rig, usize)) {
    shows(rig, 0);
    assert_eq!(rig.player().state(), PlayerState::Ready);
    rig.player().seek(frames(15) + TimeSpan::from_millis(10));
    rig.settle_on(15);
    shows(rig, 15);
    for target in (8..15).rev() {
        rig.player().step(-1);
        rig.settle_on(target);
        shows(rig, target);
    }
    rig.play();
    for n in 9..24 {
        rig.clock.advance(frames(n) - frames(n - 1));
        let index = usize::try_from(n).unwrap();
        rig.settle_on(index);
        shows(rig, index);
    }
}

/// Seeks into the second GOP, steps back across its keyframe and plays across it, each frame
/// checked with `shows`.
pub fn walk(rig: &mut Rig, shows: &dyn Fn(&Rig, usize)) {
    shows(rig, 0);
    assert_eq!(rig.player().state(), PlayerState::Ready);
    let clip = rig.player().clip().unwrap();
    assert_eq!((clip.width, clip.height), (320, 180));
    // Into the second GOP: it decodes from its keyframe, after the decoder header.
    rig.player().seek(frames(33) + TimeSpan::from_millis(10));
    rig.settle_on(33);
    shows(rig, 33);
    for target in (27..33).rev() {
        rig.player().step(-1);
        rig.settle_on(target);
        shows(rig, target);
    }
    rig.player().seek(frames(20));
    rig.settle_on(20);
    shows(rig, 20);
    rig.play();
    for n in 21..=35 {
        rig.clock.advance(frames(n) - frames(n - 1));
        let index = usize::try_from(n).unwrap();
        rig.settle_on(index);
        shows(rig, index);
    }
}

#[test]
fn every_codec_seeks_steps_and_plays_with_each_frame_its_own_sample() {
    let dir = TempDir::new("codecs-pattern");
    for (name, path, full) in write_each(&dir) {
        let mut rig = Rig::open(&path);
        let shows = |rig: &Rig, index: usize| {
            let expected = pattern_samples(320, 180, 8, full, index).hash();
            assert_eq!(rig.last_upload(), (index, expected), "{name} frame {index}");
        };
        walk(&mut rig, &shows);
        assert!(!rig.painted.lock().unwrap().in_video_memory, "{name}");
        assert!(rig.player().duration() >= frames(i64::try_from(NAL_FRAMES).unwrap()));
    }
}

#[test]
fn a_clip_of_another_program_seeks_steps_and_plays_in_the_order_it_shows() {
    for name in FOREIGN {
        let mut rig = Rig::open(&foreign(name));
        let clip = rig.player().clip().unwrap();
        let size = [clip.width, clip.height].map(|side| usize::try_from(side).unwrap());
        let shows = |rig: &Rig, index: usize| {
            let expected = pattern_samples(size[0], size[1], 8, false, index).hash();
            assert_eq!(rig.last_upload(), (index, expected), "{name} frame {index}");
        };
        walk_foreign(&mut rig, &shows);
    }
}

/// Opens `path` on a GPU that refuses with `error`: the clip fails once with that refusal and
/// stays failed, without a picture.
fn fails_once(path: &Path, error: DecodeError) {
    let mut rig = Rig::with_gpu(egui::vec2(320.0, 180.0), refusing(error));
    rig.player().open(path);
    rig.settle("the failure", |player| matches!(player.state(), PlayerState::Failed(_)));
    let failed = PlayerState::Failed(FailReason::Video(error));
    assert_eq!(rig.player().state(), failed, "{error:?}");
    rig.harness.run_steps(8);
    assert_eq!(rig.player().state(), failed, "{error:?}: it stays failed");
    assert!(rig.player().shown().is_none(), "{error:?}: no picture from anywhere else");
    assert_eq!(rig.painted.lock().unwrap().uploads, [], "{error:?}");
    rig.player().close();
}

/// The driver is updated while a clip opens: the card is gone for a moment, and no clip is at fault.
#[test]
fn a_clip_whose_card_is_gone_for_a_moment_shows_once_it_is_back() {
    static OPENS: AtomicUsize = AtomicUsize::new(3);
    let dir = TempDir::new("codecs-gone");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let mut rig = Rig::with_gpu(egui::vec2(320.0, 180.0), gone_for(&OPENS));
    rig.player().open(&path);
    // Its open, its first picture and the first try find no card; each frame is a second later.
    let clock = Arc::clone(&rig.clock);
    rig.settle("the first picture", |player| {
        clock.advance(TimeSpan::from_secs(1));
        player.shown().is_some()
    });
    rig.assert_shows(0);
    assert_eq!(OPENS.load(Ordering::Relaxed), 0);
}

#[test]
fn a_clip_the_gpu_refuses_fails_once_with_the_refusal() {
    let dir = TempDir::new("codecs-refused");
    let path = dir.join("hevc444.mp4");
    write_full_chroma_clip(&path);
    let full_chroma = DecodeError::Refused {
        codec: VideoCodec::Hevc,
        full_chroma: true,
        bit_depth: 8,
        why: Refusal::FullChroma,
    };
    let refusals = [
        full_chroma,
        DecodeError::Driver { version: 1 },
        DecodeError::Failed { call: "CreateVideoDecoder", code: 999 },
    ];
    for error in refusals {
        fails_once(&path, error);
    }
}
