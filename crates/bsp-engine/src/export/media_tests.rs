//! Media of the input overlay: a part of a local clip with the overlay burnt in by the export's own
//! painter (`super::paint`) and blend (`super::blend`), the pixels "Save with overlay" writes. Not
//! part of the default test run: it reads a local clip, so it is `#[ignore = "local: ..."]` (rule
//! `testing`, RS-TEST-06).
//!
//! - **Only the frames go through `ffmpeg`.** It is a tool for this material, not part of the
//!   app: one `ffmpeg` decodes the part to raw NV12 frames of the clip's size on its stdout,
//!   a second reads the painted frames on its stdin and encodes them. Their arguments are the
//!   job's, so the cut, the cover of a foreign overlay and the output format are the caller's.
//! - **The overlay at each frame's time.** Frame `n` of the decoded part is presented at
//!   `from_ms + n / fps` of the clip's time; the painter draws the track at that time
//!   (`super::source::Input::track_ms`), as the export does for each presented frame.
//! - **Read only.** The clip and its companion are opened for reading; nothing is written
//!   beside them.
//!
//! Run: `BSP_OVERLAY_MEDIA=<job.json> cargo test -p bsp-engine --lib media -- --ignored
//! --nocapture`, the job a [`MediaJob`].

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use bsp_model::clip::InputOverlay;
use bsp_model::time::TimeSpan;
use serde::Deserialize;

use super::blend::Nv12;
use super::paint::Painter;
use super::source::Input;

/// One part to paint (module doc).
#[derive(Deserialize)]
struct MediaJob {
    /// The clip's video; its companion lies beside it.
    source: PathBuf,
    /// The overlay as the clip shows it.
    overlay: InputOverlay,
    /// Where the part starts in the clip's time, and its frames at `fps`.
    from_ms: i64,
    frames: u32,
    fps: u32,
    /// The clip's picture size, which the decoder's frames keep.
    width: usize,
    height: usize,
    /// The decoder's arguments: raw NV12 frames of the clip's size on `pipe:1`.
    decode: Vec<String>,
    /// The encoder's arguments: raw NV12 frames of the clip's size from `pipe:0`.
    encode: Vec<String>,
}

/// A hundred nanoseconds in a second, the unit of [`TimeSpan::from_hns`].
const HNS_PER_SECOND: i64 = 10_000_000;

#[test]
#[ignore = "local: reads the clip the job in BSP_OVERLAY_MEDIA names, ffmpeg on PATH"]
fn overlay_media() {
    let path = PathBuf::from(std::env::var_os("BSP_OVERLAY_MEDIA").expect("BSP_OVERLAY_MEDIA"));
    let job: MediaJob = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let from = TimeSpan::from_millis(job.from_ms);
    let fps = i64::from(job.fps);
    let to = from + TimeSpan::from_hns(i64::from(job.frames) * HNS_PER_SECOND / fps);
    let mut input = Input::open(&job.source, (from, to)).unwrap();
    let frame = [job.width, job.height].map(|side| u32::try_from(side).unwrap());
    let mut painter = Painter::new(&job.overlay, &input.overview, frame).unwrap();
    assert!(!painter.is_empty(), "the overlay shows nothing on this clip");

    let mut decoder = Command::new("ffmpeg")
        .args(&job.decode)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("ffmpeg on PATH");
    let mut encoder =
        Command::new("ffmpeg").args(&job.encode).stdin(Stdio::piped()).spawn().unwrap();
    let mut frames_in = decoder.stdout.take().unwrap();
    let mut frames_out = encoder.stdin.take().unwrap();
    let mut picture = Nv12::new(job.width, job.height, false);
    let mut frames_done = 0;
    for number in 0..job.frames {
        let (luma, chroma) = picture.planes_mut();
        if frames_in.read_exact(luma).and_then(|()| frames_in.read_exact(chroma)).is_err() {
            break;
        }
        let at = from + TimeSpan::from_hns(i64::from(number) * HNS_PER_SECOND / fps);
        let at_ms = input.track_ms(at);
        painter.paint(input.track_at(at_ms).unwrap(), at_ms, &mut picture);
        frames_out.write_all(picture.luma()).unwrap();
        frames_out.write_all(picture.chroma()).unwrap();
        frames_done += 1;
    }
    drop((frames_in, frames_out));
    assert!(decoder.wait().unwrap().success() || frames_done == job.frames, "the decoder failed");
    assert!(encoder.wait().unwrap().success(), "the encoder failed");
    println!("{}: {frames_done} frames, {} canvases drawn", path.display(), painter.rasters());
    assert_eq!(frames_done, job.frames, "the decoder gave fewer frames than the part has");
}
