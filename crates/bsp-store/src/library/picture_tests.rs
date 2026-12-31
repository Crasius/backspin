use std::fs;

use bsp_model::clip::{ClipKind, ClipMarker};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use super::*;
use crate::library::{rename, scan};
use crate::scratch::{Scratch, entry, marker, sidecar, write_clip};

fn kill_at(secs: i64) -> ClipMarker {
    marker("kill", secs)
}

fn grey(width: u32, height: u32) -> Vec<u8> {
    vec![128; usize::try_from(width * height * 4).unwrap()]
}

#[test]
fn the_moment_is_the_first_event_else_a_third_in() {
    let mut clip = sidecar(1, "cs2", ClipKind::Auto, 0);
    clip.duration = TimeSpan::from_secs(45);
    clip.markers = vec![kill_at(30), kill_at(60)];
    assert_eq!(moment(&clip), Moment { at: TimeSpan::from_secs(30), earliest: TimeSpan::ZERO });
    clip.markers = vec![kill_at(60)];
    assert_eq!(moment(&clip).at, TimeSpan::from_secs(15), "an event after the end is none");
    clip.markers.clear();
    assert_eq!(moment(&clip).at, TimeSpan::from_secs(15));
}

/// The tag is data in every stored picture, not a brand: changing it orphans every picture a
/// library holds (the rebrand did, `rusty-clips picture 1`). A new layout takes the next number.
#[test]
fn the_stamp_tag_is_the_fixed_version_one_literal() {
    let stamp = Stamp {
        moment: Moment { at: TimeSpan::from_secs(7), earliest: TimeSpan::ZERO },
        video_bytes: 4_096,
    };
    assert_eq!(stamp.comment(), "backspin picture 1 at=70000000 earliest=0 bytes=4096");
}

#[test]
fn a_stored_picture_carries_its_stamp() {
    let stamp = Stamp {
        moment: Moment { at: TimeSpan::from_millis(12_345), earliest: TimeSpan::from_secs(2) },
        video_bytes: 98_765_432_100,
    };
    let jpeg = encode(160, 90, &grey(160, 90), stamp).unwrap();
    assert_eq!(stamp_of(&jpeg), Some(stamp));
    let plain = crate::platform::encode_jpeg(16, 9, &grey(16, 9), 0.8).unwrap();
    assert_eq!(stamp_of(&plain), None, "a JPEG of another program");
    assert_eq!(stamp_of(b"\xFF\xD8\xFF\xFE\x00"), None, "a damaged one");
    assert_eq!(stamp_of(b""), None);
}

#[test]
fn a_picture_is_written_atomically_and_read_back_only_while_its_stamp_holds() {
    let scratch = Scratch::new("picture-write");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 0), b"video");
    let clip = scan(&Catalogue::of(&paths)).entries.into_iter().next().unwrap();
    let stamp = Stamp::of(&clip);
    assert_eq!(read_stored(&clip.video_path, stamp), None, "none yet");
    let jpeg = encode(32, 18, &grey(32, 18), stamp).unwrap();
    let path = write_picture(&Catalogue::of(&paths), clip.id, &clip.video_path, &jpeg).unwrap();
    assert_eq!(path, clip.video_path.with_extension("jpg"));
    let names: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["a.jpg", "a.json", "a.mp4"], "no temp file stays");
    assert!(read_stored(&clip.video_path, stamp).is_some());
    let mut marked = clip.clone();
    marked.sidecar.markers = vec![kill_at(0)];
    assert_eq!(read_stored(&clip.video_path, Stamp::of(&marked)), None, "another moment");
    let rewritten = Stamp::of(&entry(clip.sidecar.clone(), ByteSize::from_bytes(6)));
    assert_eq!(read_stored(&clip.video_path, rewritten), None, "a rewritten video");
}

/// Regression: a picture was made of a clip while the user renamed it and another one took its name, or
/// while its video was cut, and lay beside the wrong video then.
#[test]
fn a_picture_is_written_only_for_the_clip_it_was_made_of() {
    let scratch = Scratch::new("picture-whose");
    let paths = scratch.paths();
    write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 0), b"video");
    let library = Catalogue::of(&paths);
    let clip = scan(&library).entries.remove(0);
    let jpeg = encode(32, 18, &grey(32, 18), Stamp::of(&clip)).unwrap();
    let renamed = rename(&library, &clip, "b").unwrap();
    // As long as the one before, and with the same moment.
    let taker = Sidecar { id: ClipId::from_u128(2), ..clip.sidecar.clone() };
    fs::write(&clip.video_path, b"other").unwrap();
    fs::write(&clip.sidecar_path, serde_json::to_vec(&taker).unwrap()).unwrap();
    write_picture(&library, clip.id, &clip.video_path, &jpeg).unwrap_err();
    assert!(!picture_path(&clip.video_path).exists(), "it is another clip's name now");
    fs::write(&renamed.video_path, b"a cut one").unwrap();
    write_picture(&library, clip.id, &renamed.video_path, &jpeg).unwrap_err();
    assert!(!picture_path(&renamed.video_path).exists(), "it is of the video before");
}
