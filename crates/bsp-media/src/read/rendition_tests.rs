//! Renditions (modules `sidx`, `rendition`, [`Mp4File::join`]): a walk follows the segment index
//! with one read per fragment and none of an `mdat`; a torn or hostile index ends as the walk's
//! rules say; a probe of the head names what plays and why the rest does not; two renditions
//! join into one clip whose tracks read from their own files.

use std::fs;
use std::path::Path;

use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::TimeSpan;

use crate::codec::PictureInfo;
use crate::codec::av1::Chroma;
use crate::error::MediaError;
use crate::read::rendition::picture_refusal;
use crate::read::sidx::FRAGMENT_HEAD;
use crate::read::{
    ByteSource, CountingSource, Half, Layout, Mp4File, Refusal, Rendition, write_rendition,
};
use crate::test_support::{FRAMES, TempDir, moof_offsets, top_level_boxes, write_clip};

fn rendition(dir: &TempDir, half: Half, cycles: usize) -> Vec<u8> {
    let path = dir.join(&format!("{half:?}-{cycles}.mp4"));
    write_rendition(&path, half, cycles).unwrap();
    fs::read(path).unwrap()
}

fn open(bytes: &[u8], tag: &str) -> Mp4File {
    Mp4File::from_source(Box::new(CountingSource::new(bytes.to_vec(), tag))).unwrap()
}

/// The bytes before the first fragment: what a platform calls the init and index ranges.
fn head(bytes: &[u8]) -> &[u8] {
    &bytes[..moof_offsets(bytes)[0]]
}

#[test]
fn a_walk_follows_the_index_with_one_read_per_fragment_and_none_of_an_mdat() {
    let dir = TempDir::new("rendition-walk");
    // Six seconds: 180 frames, and 283 AAC packets (281 and the two the writer adds for the
    // priming and the last packet's tail).
    for (half, samples) in [(Half::Video, FRAMES * 2), (Half::Audio, 283)] {
        let bytes = rendition(&dir, half, 2);
        assert_eq!(top_level_boxes(&bytes)[..3], ["ftyp", "moov", "sidx"], "{half:?}");
        assert!(!top_level_boxes(&bytes).contains(&"mfra".to_owned()));
        let moofs: Vec<u64> =
            moof_offsets(&bytes).iter().map(|&at| u64::try_from(at).unwrap()).collect();
        let source = CountingSource::new(bytes.clone(), "etag");
        let log = source.log();
        let layout = Layout::walk(&source).unwrap();
        let reads = log.reads();
        // ftyp's header, moov's header and body, sidx's header and body, then one read at each
        // fragment's start that holds its moof.
        let fragments: Vec<_> = reads.iter().filter(|read| moofs.contains(&read.start)).collect();
        assert_eq!(fragments.len(), moofs.len(), "{half:?}: {reads:?}");
        assert_eq!(reads.len(), 5 + moofs.len(), "{half:?}: {reads:?}");
        assert!(fragments.iter().all(|read| read.end - read.start <= FRAGMENT_HEAD));
        let file = Mp4File::from_layout(Box::new(source), &layout).unwrap();
        let track = file.track(0).unwrap();
        assert_eq!(track.samples.len(), samples, "{half:?}");
        assert!(file.is_fragmented() && !file.truncated());
        // Every sample lies inside the fragment the walk read its moof from.
        assert!(track.samples.iter().all(|sample| sample.offset > moofs[0]));
        let mut last = Vec::new();
        file.read_sample(0, samples - 1, &mut last).unwrap();
        let at = usize::try_from(track.samples[samples - 1].offset).unwrap();
        assert_eq!(last, bytes[at..at + last.len()], "{half:?}");
    }
}

#[test]
fn a_torn_rendition_keeps_its_whole_fragments_and_a_hostile_index_ends_in_an_error() {
    let dir = TempDir::new("rendition-torn");
    let bytes = rendition(&dir, Half::Video, 1);
    let moofs = moof_offsets(&bytes);
    let cut = open(&bytes[..moofs[2] + 100], "cut");
    assert!(cut.truncated());
    assert_eq!(cut.samples(0).len(), 60, "two whole GOPs of 30");

    // The index of three references: its header, 32 bytes of fields, 12 bytes a reference.
    let sidx = head(&bytes).len() - (8 + 32 + 3 * 12);
    assert_eq!(&bytes[sidx + 4..sidx + 8], b"sidx");
    let patched = |at: usize, value: &[u8]| {
        let mut hostile = bytes.clone();
        hostile[at..at + value.len()].copy_from_slice(value);
        Mp4File::from_source(Box::new(CountingSource::new(hostile, "hostile")))
    };
    // The first reference points at another index.
    let first_reference = sidx + 8 + 32;
    let nested = (0x8000_0000_u32 | u32::try_from(moofs[1] - moofs[0]).unwrap()).to_be_bytes();
    assert!(matches!(patched(first_reference, &nested), Err(MediaError::Unsupported(_))));
    // A subsegment that starts in the middle of a fragment's sample bytes.
    let short = 1000_u32.to_be_bytes();
    assert!(patched(first_reference, &short).is_err());
    // A reference count past the box's end.
    assert!(matches!(patched(sidx + 8 + 30, &[0xFF, 0xFF]), Err(MediaError::Truncated(_))));
}

#[test]
fn a_probe_of_the_head_names_what_plays_and_why_the_rest_does_not() {
    let dir = TempDir::new("rendition-probe");
    let video = rendition(&dir, Half::Video, 1);
    let audio = rendition(&dir, Half::Audio, 1);
    assert_eq!(
        Rendition::probe(head(&video)),
        Ok(Rendition::Video { codec: VideoCodec::Av1, width: 320, height: 180, timescale: 90_000 })
    );
    assert_eq!(
        Rendition::probe(head(&audio)),
        Ok(Rendition::Audio { sample_rate: 48_000, channels: 2 })
    );
    // A VP9 rendition in MP4: the sample entry's code names it.
    let mut vp9 = head(&video).to_vec();
    let entry = vp9.windows(4).rposition(|code| code == b"av01").unwrap();
    vp9[entry..entry + 4].copy_from_slice(b"vp09");
    assert_eq!(Rendition::probe(&vp9), Err(Refusal::Codec(*b"vp09")));
    assert_eq!(Rendition::probe(&[0x1A, 0x45, 0xDF, 0xA3, 0, 0, 0, 0]), Err(Refusal::WebM));
    assert_eq!(Rendition::probe(b"<html>not a video</html>"), Err(Refusal::NotMp4));
    assert!(matches!(Rendition::probe(&head(&video)[..200]), Err(Refusal::Damaged(_))));
    // A clip with its sound is no rendition.
    let clip = dir.join("clip.mp4");
    write_clip(&clip, &[AudioTrackKind::Game], None);
    assert_eq!(Rendition::probe(&fs::read(&clip).unwrap()), Err(Refusal::Tracks(2)));
    // HDR and chroma other than 4:2:0.
    let info = PictureInfo {
        width: 3840,
        height: 2160,
        bit_depth: 10,
        chroma: Chroma::Yuv420,
        color: None,
        full_range: false,
    };
    assert_eq!(picture_refusal(&info), Some(Refusal::BitDepth(10)));
    let full = PictureInfo { bit_depth: 8, chroma: Chroma::Yuv444, ..info };
    assert_eq!(picture_refusal(&full), Some(Refusal::Chroma));
    assert_eq!(picture_refusal(&PictureInfo { bit_depth: 8, ..info }), None);
    assert!(Refusal::Codec(*b"vp09").to_string().contains("vp09"));
}

#[test]
fn two_renditions_join_into_one_clip_whose_tracks_read_from_their_own_files() {
    let dir = TempDir::new("rendition-join");
    let video = rendition(&dir, Half::Video, 2);
    let audio = rendition(&dir, Half::Audio, 2);
    for video_first in [true, false] {
        let (v, a) = (open(&video, "video"), open(&audio, "audio"));
        let (v_samples, a_samples) = (v.samples(0).to_vec(), a.samples(0).to_vec());
        let joined = if video_first { v.join(a) } else { a.join(v) }.unwrap();
        let (vi, ai) = if video_first { (0, 1) } else { (1, 0) };
        assert_eq!(joined.video_track(), Some(vi));
        assert_eq!(joined.audio_tracks().collect::<Vec<_>>(), [ai]);
        assert_eq!(joined.file_size(), u64::try_from(video.len() + audio.len()).unwrap());
        // Each track's samples come from its own file's bytes.
        let mut buf = Vec::new();
        for (track, samples, bytes) in [(vi, &v_samples, &video), (ai, &a_samples, &audio)] {
            for index in [0, samples.len() / 2, samples.len() - 1] {
                joined.read_sample(track, index, &mut buf).unwrap();
                let sample = samples[index];
                let at = usize::try_from(sample.offset).unwrap();
                let end = at + usize::try_from(sample.size).unwrap();
                assert_eq!(buf, bytes[at..end], "{track} {index}");
            }
        }
        // The two share a timeline: six seconds of picture and of sound.
        let off = (joined.duration().as_hns() - TimeSpan::from_secs(6).as_hns()).abs();
        assert!(off < TimeSpan::from_millis(50).as_hns(), "{:?}", joined.duration());
        let picture = joined.track(vi).unwrap().presented_duration();
        assert_eq!(picture, TimeSpan::from_secs(6));
    }
    let twice = open(&video, "one").join(open(&video, "two"));
    assert!(matches!(twice, Err(MediaError::InvalidInput(_))));
    let thrice = open(&video, "v").join(open(&audio, "a")).unwrap().join(open(&audio, "b"));
    assert!(matches!(thrice, Err(MediaError::InvalidInput(_))));
}

/// The fixture's path stays apart from the renditions' (they share the temp folder).
#[test]
fn a_rendition_is_written_beside_no_leftover() {
    let dir = TempDir::new("rendition-files");
    let path = dir.join("v.mp4");
    write_rendition(&path, Half::Video, 1).unwrap();
    let names: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [Path::new("v.mp4").as_os_str()]);
    assert!(CountingSource::new(fs::read(&path).unwrap(), "x").len() > 0);
}
