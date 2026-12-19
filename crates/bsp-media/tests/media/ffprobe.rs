//! Our files as `ffprobe` (on PATH) sees them: it decodes every frame of a written clip, a
//! trimmed clip, a recording and two recordings cut by a crash, and must find the streams,
//! durations and frame counts our reader reports. Ignored: they need the tool (rule `testing`).

use std::fs;
use std::path::Path;
use std::process::Command;

use bsp_media::test_support::{
    TempDir, frames, moof_offsets, push_fixture, record, recording_writer, write_clip,
};
use bsp_media::{Durability, trim};
use bsp_model::clip::AudioTrackKind;

/// `ffprobe -of flat` output: `streams.stream.0.codec_name="av1"` lines.
struct Probe(Vec<(String, String)>);

impl Probe {
    fn get(&self, key: &str) -> &str {
        self.0.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v.as_str())
    }

    fn stream(&self, index: usize, field: &str) -> &str {
        self.get(&format!("streams.stream.{index}.{field}"))
    }

    fn seconds(&self, key: &str) -> f64 {
        self.get(key)
            .parse()
            .unwrap_or_else(|_| panic!("{key} is not a number: {:?}", self.get(key)))
    }

    fn streams(&self) -> usize {
        self.0.iter().filter(|(k, _)| k.ends_with(".codec_type")).count()
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test driver owns the thread and waits for ffprobe"
)]
fn ffprobe(path: &Path) -> Probe {
    let entries = "stream=index,codec_name,codec_type,width,height,sample_rate,channels,duration,\
                   nb_read_frames:format=duration";
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-show_entries", entries, "-of", "flat"])
        .arg(path)
        .output()
        .expect("ffprobe on PATH");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "ffprobe failed on {}: {stderr}", path.display());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let pairs = stdout
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.trim_matches('"').to_owned()))
        .collect();
    println!("{}:\n{stdout}{stderr}", path.display());
    Probe(pairs)
}

fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!((actual - expected).abs() < 0.002, "{what}: {actual} s, expected {expected} s");
}

fn assert_video(probe: &Probe, frames: &str) {
    assert_eq!(probe.stream(0, "codec_type"), "video");
    assert_eq!(probe.stream(0, "codec_name"), "av1");
    assert_eq!((probe.stream(0, "width"), probe.stream(0, "height")), ("320", "180"));
    assert_eq!(probe.stream(0, "nb_read_frames"), frames, "decoded frames");
}

fn assert_audio(probe: &Probe) {
    assert_eq!(probe.stream(1, "codec_type"), "audio");
    assert_eq!(probe.stream(1, "codec_name"), "aac");
    assert_eq!((probe.stream(1, "sample_rate"), probe.stream(1, "channels")), ("48000", "2"));
}

#[test]
#[ignore = "tool: ffprobe"]
fn ffprobe_reads_a_clip_and_its_trim_frame_exact() {
    let dir = TempDir::new("ffprobe-clip");
    let (clip, trimmed) = (dir.join("clip.mp4"), dir.join("trim.mp4"));
    write_clip(&clip, &[AudioTrackKind::Game], None);
    let probe = ffprobe(&clip);
    assert_eq!(probe.streams(), 2);
    assert_video(&probe, "90");
    assert_audio(&probe);
    assert_close(probe.seconds("format.duration"), 3.0, "clip");
    assert_close(probe.seconds("streams.stream.0.duration"), 3.0, "clip video");
    assert_close(probe.seconds("streams.stream.1.duration"), 3.0, "clip audio");

    // Frames 40..=70: 41 samples from keyframe 30, 31 presented.
    trim(&clip, &trimmed, frames(40), frames(70), &[true]).unwrap();
    let probe = ffprobe(&trimmed);
    assert_eq!(probe.streams(), 2);
    assert_video(&probe, "31");
    assert_audio(&probe);
    let expected = 31.0 / 30.0;
    assert_close(probe.seconds("format.duration"), expected, "trim");
    assert_close(probe.seconds("streams.stream.0.duration"), expected, "trim video");
    assert_close(probe.seconds("streams.stream.1.duration"), expected, "trim audio");
}

#[test]
#[ignore = "tool: ffprobe"]
fn ffprobe_reads_a_recording_whole_cut_and_unfinished() {
    let dir = TempDir::new("ffprobe-recording");
    let path = dir.join("rec.mp4");
    record(&path);
    let probe = ffprobe(&path);
    assert_eq!(probe.streams(), 2);
    assert_video(&probe, "90");
    assert_audio(&probe);
    assert_close(probe.seconds("streams.stream.0.duration"), 3.0, "recording video");

    // A crash in the middle of the third fragment.
    let bytes = fs::read(&path).unwrap();
    let third = moof_offsets(&bytes)[2];
    let cut = dir.join("cut.mp4");
    fs::write(&cut, &bytes[..third + 4000]).unwrap();
    assert_video(&ffprobe(&cut), "60");

    // A writer that never finished: no mfra, durations still 0.
    let open = dir.join("open.mp4");
    let mut writer = recording_writer(&open, Durability::ProcessCrash);
    push_fixture(&mut writer);
    drop(writer);
    let probe = ffprobe(&open);
    assert_video(&probe, "60");
    assert_audio(&probe);
}
