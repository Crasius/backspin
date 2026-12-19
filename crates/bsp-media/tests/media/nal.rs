//! HEVC and H.264 through the container, on the streams NVENC wrote
//! (`tests/fixtures/README.md`): a clip keeps its samples and its sample entry, probe names the
//! codec, a trim cuts at a keyframe, a 4:4:4 clip reads and trims like any other, and (ignored)
//! `ffprobe` decodes the file. bsp-decode decodes them on the GPU.

use std::process::Command;

use bsp_media::codec::av1::Chroma;
use bsp_media::codec::nal;
use bsp_media::test_support::{
    FPS, NAL_FRAMES, TempDir, frames, full_chroma_fixture, nal_fixture, write_full_chroma_clip,
    write_nal_clip,
};
use bsp_media::{Frame, Mp4File, Plane, probe, trim};
use bsp_model::clip::VideoCodec;
use bsp_model::units::FrameRate;

const CODECS: [VideoCodec; 2] = [VideoCodec::Hevc, VideoCodec::H264];

#[test]
fn a_clip_keeps_the_samples_and_the_sample_entry_of_its_codec() {
    let dir = TempDir::new("nal-clip");
    for codec in CODECS {
        let fx = nal_fixture(codec);
        let path = dir.join(&format!("{codec:?}.mp4"));
        let summary = write_nal_clip(&path, codec);
        assert_eq!(summary.duration, frames(i64::try_from(NAL_FRAMES).unwrap()), "{codec:?}");

        let bytes = std::fs::read(&path).unwrap();
        let (entry, record): (&[u8], &[u8]) = match codec {
            VideoCodec::Hevc => (b"hvc1", b"hvcC"),
            _ => (b"avc1", b"avcC"),
        };
        for code in [entry, record] {
            assert!(bytes.windows(4).any(|w| w == code), "{codec:?}: no {code:?} box");
        }

        let file = Mp4File::open(&path).unwrap();
        let index = file.video_track().unwrap();
        let track = file.track(index).unwrap();
        assert_eq!(track.spec, fx.video, "{codec:?}: the spec reads back");
        let spec = track.spec.as_video().unwrap();
        assert_eq!((spec.width, spec.height), (320, 180), "{codec:?}: cropped to the picture");
        assert_eq!(spec.config.codec(), codec);
        assert_eq!(spec.config.decoder_header(), fx.header, "{codec:?}: the parameter sets");
        assert_eq!(track.samples.len(), NAL_FRAMES);
        let keys: Vec<usize> = (0..NAL_FRAMES).filter(|i| track.samples[*i].keyframe).collect();
        assert_eq!(keys, [0, 30], "{codec:?}");
        let mut buf = Vec::new();
        for (i, expected) in fx.samples().iter().enumerate() {
            file.read_sample(index, i, &mut buf).unwrap();
            assert_eq!(&buf, expected, "{codec:?} sample {i}");
            // A stored sample holds slices only: the sets live in the sample entry.
            let units = nal::sample_units(&buf).map(Result::unwrap).count();
            assert_eq!(units, 1, "{codec:?} sample {i}: one slice, no parameter sets");
        }

        let probed = probe(&path).unwrap();
        let video = probed.video.unwrap();
        assert_eq!((video.codec, video.width, video.height), (codec, 320, 180));
        assert_eq!((video.frame_rate, video.hdr), (FrameRate::fps(FPS), false));
        assert_eq!(probed.frames, NAL_FRAMES);
    }
}

#[test]
fn a_trim_cuts_both_codecs_at_a_keyframe() {
    let dir = TempDir::new("nal-trim");
    for codec in CODECS {
        let fx = nal_fixture(codec);
        let path = dir.join(&format!("{codec:?}.mp4"));
        write_nal_clip(&path, codec);

        // The cut is lossless: from the keyframe before the in point, samples untouched.
        let cut = dir.join(&format!("{codec:?}-cut.mp4"));
        let report = trim(&path, &cut, frames(32), frames(35), &[true]).unwrap();
        assert_eq!((report.duration, report.frames), (frames(4), 4), "{codec:?}");
        let file = Mp4File::open(&cut).unwrap();
        let index = file.video_track().unwrap();
        let track = file.track(index).unwrap();
        assert_eq!(track.spec, fx.video, "{codec:?}: the cut keeps codec and parameter sets");
        assert!(track.samples[0].keyframe);
        let mut buf = Vec::new();
        file.read_sample(index, 0, &mut buf).unwrap();
        assert_eq!(buf, fx.samples()[30], "{codec:?}: the cut starts at keyframe 30");
    }
}

/// A 4:4:4 clip reads, probes and trims like any other.
#[test]
fn a_full_chroma_clip_reads_probes_and_trims() {
    let dir = TempDir::new("nal-full-chroma");
    let fx = full_chroma_fixture();
    let path = dir.join("clip.mp4");
    write_full_chroma_clip(&path);
    let config = &fx.video.as_video().unwrap().config;
    assert_eq!(config.info().chroma, Chroma::Yuv444);
    assert_eq!((config.info().width, config.info().height), (320, 180));
    let probed = probe(&path).unwrap();
    assert_eq!((probed.video.unwrap().codec, probed.frames), (VideoCodec::Hevc, NAL_FRAMES));
    // The cut copies the samples: a trim of a 4:4:4 clip decodes nothing.
    let cut = dir.join("cut.mp4");
    let report = trim(&path, &cut, frames(32), frames(35), &[true]).unwrap();
    assert_eq!((report.duration, report.frames), (frames(4), 4));
    let file = Mp4File::open(&cut).unwrap();
    let index = file.video_track().unwrap();
    let track = file.track(index).unwrap();
    assert_eq!(track.spec, fx.video, "the cut keeps the 4:4:4 parameter sets");
    let mut buf = Vec::new();
    file.read_sample(index, 0, &mut buf).unwrap();
    assert_eq!(buf, fx.samples()[30], "the cut starts at keyframe 30");
}

/// The planes a hardware decoder hands over for a 4:4:4 still read back as they went in, and a
/// buffer of another length is no picture.
#[test]
fn a_full_chroma_frame_holds_three_planes_of_the_picture_s_size() {
    let (width, height) = (6, 4);
    let data: Vec<u8> = (0..u8::try_from(width * height * 3).unwrap()).collect();
    let frame = Frame::full_chroma(width, height, 8, 7, data.clone()).unwrap();
    assert_eq!((frame.chroma(), frame.pts(), frame.bit_depth()), (Chroma::Yuv444, 7, 8));
    for (plane, at) in [(Plane::Y, 0), (Plane::U, 1), (Plane::V, 2)] {
        let read = frame.plane(plane).unwrap();
        assert_eq!((read.width, read.height, read.stride), (width, height, width));
        assert_eq!(read.data, &data[at * width * height..(at + 1) * width * height]);
    }
    assert!(Frame::full_chroma(width, height, 8, 0, data[1..].to_vec()).is_none());
    assert!(Frame::full_chroma(width, height, 10, 0, data).is_none(), "two bytes a sample");
}

#[test]
#[ignore = "needs ffprobe on PATH"]
#[expect(
    clippy::disallowed_methods,
    reason = "the test driver owns the thread and waits for ffprobe"
)]
fn ffprobe_decodes_the_clips_of_both_codecs() {
    let dir = TempDir::new("nal-ffprobe");
    for (codec, name, tag) in
        [(VideoCodec::Hevc, "hevc", "hvc1"), (VideoCodec::H264, "h264", "avc1")]
    {
        let path = dir.join(&format!("{name}.mp4"));
        write_nal_clip(&path, codec);
        let output = Command::new("ffprobe")
            .args(["-v", "error", "-count_frames", "-select_streams", "v:0", "-show_entries"])
            .arg("stream=codec_name,codec_tag_string,width,height,nb_read_frames,pix_fmt")
            .args(["-of", "csv=p=0"])
            .arg(&path)
            .output()
            .expect("ffprobe on PATH");
        let report = String::from_utf8_lossy(&output.stdout);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && errors.trim().is_empty(), "{name}: {errors}");
        let expected = format!("{name},{tag},320,180,yuv420p,{NAL_FRAMES}");
        assert_eq!(report.trim(), expected, "{name}");
        println!("{name}: ffprobe reads {}", report.trim());
    }
}
