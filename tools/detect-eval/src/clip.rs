//! Decoding recorded clips with the ffmpeg CLI (rule `detect`, DT-11; rule `execution`, Media
//! tools): the GPU's video decoder only, cropped to the profile's regions at the clip's native
//! resolution, sampled at the detector rate and streamed as `rgb24` frames from a pipe, never
//! collected whole. The child runs in a kill-on-close job with a deadline (`crate::platform`).
//!
//! Hardware only: `-hwaccel` alone lets ffmpeg decode on the CPU whenever the hardware
//! path cannot take a stream (a codec or chroma format the GPU lacks, a failed decoder setup),
//! silently. So the decoder keeps its frames in GPU memory (`-hwaccel_output_format`) and the
//! filter graph starts with `hwdownload`, which takes only hardware frames: a frame the CPU
//! decoded cannot enter the graph, ffmpeg fails ("Impossible to convert between the formats")
//! and [`FrameStream::finish`] reports the refusal. [`gpu_decode`] picks the path from the
//! stream's codec and pixel format before ffmpeg starts and refuses what no path takes: D3D11
//! video decoding (any vendor) for 4:2:0 H.264, HEVC, AV1 and VP9, NVDEC (`cuda`) for HEVC 4:4:4,
//! which only NVENC records and D3D11 does not decode here. A refused
//! clip still runs from the mask cache, which decodes nothing: THE FINALS' lossless `gbrp`
//! copies are evaluated that way.
//!
//! The crop is the smallest box around the regions' pixel boxes from `RegionSpec::pixel_box` on
//! the clip's size ([`union_box`]); the evaluation reduces each region over its own pixel box
//! inside it, which gives the cells the live GPU pass computes on the whole frame. The frame is
//! converted to `rgb24` before the crop ([`filter`]): ffmpeg's crop rounds offsets and sizes down
//! to even numbers on a chroma-subsampled frame, so a box of odd height came out one row short
//! and every frame after the first was read from the wrong bytes.

use std::io::{ErrorKind, Read};
use std::path::Path;
use std::process::{ChildStdout, Command, Stdio};
use std::time::Duration;

use bsp_model::detect::RegionSpec;

use crate::platform::Guarded;

/// Generous: the resource guard may pause the evaluation for minutes while a game runs, and
/// ffmpeg waits for the evaluation to read its frames. A 25-minute public video at 1440p read by
/// a debug build with seven classes and five regions took about 45 minutes, and a 30-minute
/// deadline killed the decode of ten such videos at once.
const DECODE_DEADLINE: Duration = Duration::from_hours(3);
const PROBE_DEADLINE: Duration = Duration::from_secs(60);

/// What the evaluation needs to know about a clip.
#[derive(Clone, Debug)]
pub struct ClipInfo {
    pub width: u32,
    pub height: u32,
    pub duration_s: f64,
    /// How the GPU decodes its video stream, or why no GPU path here does. A refused clip still
    /// runs from the mask cache, which needs no decode.
    pub decode: Result<GpuDecode, String>,
}

/// A hardware decode path for ffmpeg (module doc, Hardware only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuDecode {
    /// `-hwaccel`.
    pub hwaccel: &'static str,
    /// `-hwaccel_output_format`: the frames stay in GPU memory.
    pub frames: &'static str,
    /// The pixel format `hwdownload` copies the frames down in, the decoder's surface format.
    pub download: &'static str,
    /// `-extra_hw_frames`, surfaces beyond the decoder's own references; `None` leaves the
    /// decoder's pool as it is.
    pub extra_frames: Option<&'static str>,
}

/// D3D11 video decoding of a 4:2:0 stream, 8 bit, on any vendor's GPU.
///
/// D3D11's surface pool is sized for the decoder's own references: VP9 on four threads ran out of
/// it ("Static surface pool size exceeded") and dropped frames; 24 more
/// surfaces cover the threads and the filter graph.
const D3D11_8BIT: GpuDecode =
    GpuDecode { hwaccel: "d3d11va", frames: "d3d11", download: "nv12", extra_frames: Some("24") };
/// D3D11 video decoding of a 4:2:0 stream, 10 bit.
const D3D11_10BIT: GpuDecode =
    GpuDecode { hwaccel: "d3d11va", frames: "d3d11", download: "p010", extra_frames: Some("24") };
/// NVDEC for HEVC 4:4:4 at 8 bit, the only 4:4:4 the recorder makes. Its pool takes no 24
/// extra surfaces: the decoder is then refused (`cuvidCreateDecoder`: invalid argument) on the
/// recorder's own 1440p clips.
const NVDEC_444: GpuDecode =
    GpuDecode { hwaccel: "cuda", frames: "cuda", download: "yuv444p", extra_frames: None };

/// The hardware path for a stream of `codec` in `pix_fmt` (ffprobe's names), or the refusal of
/// a stream no GPU path here decodes. Whether this GPU takes the stream ffmpeg finds out; a
/// stream it does not take fails there (module doc).
pub fn gpu_decode(codec: &str, pix_fmt: &str) -> Result<GpuDecode, String> {
    match (codec, pix_fmt) {
        // VP9: the public videos of the datasets (Deadlock's at 1440p), decoded by D3D11
        // on an RTX 5090.
        ("h264" | "hevc" | "av1" | "vp9", "yuv420p" | "yuvj420p" | "nv12") => Ok(D3D11_8BIT),
        ("hevc" | "av1", "yuv420p10le" | "p010le") => Ok(D3D11_10BIT),
        ("hevc", "yuv444p" | "yuvj444p") => Ok(NVDEC_444),
        _ => Err(format!(
            "{codec} in {pix_fmt}: no GPU decoder takes this stream, and detect-eval decodes on \
             the GPU only"
        )),
    }
}

/// The size, duration and decode path of a clip's first video stream (`ffprobe`).
pub fn probe(clip: &Path) -> Result<ClipInfo, String> {
    let mut command = Command::new("ffprobe");
    command
        .args(["-v", "error", "-select_streams", "v:0"])
        .args(["-show_entries", "stream=codec_name,pix_fmt,width,height:format=duration"])
        .args(["-of", "json"])
        .arg(clip)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = Guarded::spawn(&mut command, PROBE_DEADLINE)
        .map_err(|e| format!("ffprobe {}: {e}", clip.display()))?;
    let mut text = String::new();
    if let Some(out) = child.child().stdout.as_mut() {
        out.read_to_string(&mut text).map_err(|e| format!("ffprobe output: {e}"))?;
    }
    if !child.finish().map_err(|e| e.to_string())? {
        return Err(format!("ffprobe failed on {}", clip.display()));
    }
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("ffprobe json: {e}"))?;
    let stream = json.get("streams").and_then(|s| s.get(0));
    let dimension = |key: &str| {
        stream
            .and_then(|s| s.get(key))
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("ffprobe: no {key} for {}", clip.display()))
    };
    let duration_s = json
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(serde_json::Value::as_str)
        .and_then(|d| d.parse::<f64>().ok())
        .ok_or_else(|| format!("ffprobe: no duration for {}", clip.display()))?;
    let name = |key: &str| {
        stream
            .and_then(|s| s.get(key))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("ffprobe: no {key} for {}", clip.display()))
    };
    let decode = gpu_decode(name("codec_name")?, name("pix_fmt")?)
        .map_err(|e| format!("{}: {e}", clip.display()));
    Ok(ClipInfo { width: dimension("width")?, height: dimension("height")?, duration_s, decode })
}

/// The region's pixel box `(x, y, w, h)` in a clip of `info`'s size.
pub fn crop_box(region: &RegionSpec, info: &ClipInfo) -> (u32, u32, u32, u32) {
    let (x0, y0, x1, y1) = region.pixel_box(info.width, info.height);
    (x0, y0, x1 - x0, y1 - y0)
}

/// The smallest box `(x, y, w, h)` around every region's pixel box in a clip of `info`'s size.
pub fn union_box(regions: &[RegionSpec], info: &ClipInfo) -> (u32, u32, u32, u32) {
    let boxes = regions.iter().map(|r| r.pixel_box(info.width, info.height));
    let (x0, y0, x1, y1) = boxes
        .fold((u32::MAX, u32::MAX, 0, 0), |(a, b, c, d), (x0, y0, x1, y1)| {
            (a.min(x0), b.min(y0), c.max(x1), d.max(y1))
        });
    if x0 > x1 || y0 > y1 {
        return (0, 0, 0, 0);
    }
    (x0, y0, x1 - x0, y1 - y0)
}

/// What the decode does to the picture: samples at `fps` and crops to `crop` `(x, y, w, h)`
/// exactly. It names the masks' cache (`crate::eval`); the download from the GPU in between
/// ([`graph`]) leaves the pixels as the decoder made them.
pub fn filter(fps: u32, crop: (u32, u32, u32, u32)) -> String {
    format!("fps={fps},{}", exact_crop(crop))
}

/// The ffmpeg filter graph: samples at `fps` on the GPU's frames, downloads only those, which
/// refuses a frame the CPU decoded (module doc, Hardware only), then crops exactly.
fn graph(fps: u32, crop: (u32, u32, u32, u32), decode: GpuDecode) -> String {
    format!("fps={fps},hwdownload,format={},{}", decode.download, exact_crop(crop))
}

/// The crop to `(x, y, w, h)` exactly: `rgb24` first, which has no subsampling to round to
/// (module doc).
fn exact_crop((x, y, width, height): (u32, u32, u32, u32)) -> String {
    format!("format=rgb24,crop={width}:{height}:{x}:{y}")
}

/// One cropped `rgb24` frame.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// The region of the frame at `time_s`, at the clip's resolution.
pub fn frame_at(clip: &Path, region: &RegionSpec, time_s: f64) -> Result<Frame, String> {
    let info = probe(clip)?;
    let span = (time_s, Some(0.2));
    let mut stream =
        FrameStream::open(clip, info.decode.clone()?, span, 10, crop_box(region, &info))?;
    let mut rgb = vec![0; stream.frame_len()];
    let got = stream.next_into(&mut rgb)?;
    // Drain the rest, so ffmpeg ends on its own instead of on a closed pipe.
    let mut rest = vec![0; stream.frame_len()];
    while stream.next_into(&mut rest)? {}
    let (width, height) = (stream.width, stream.height);
    stream.finish()?;
    if !got {
        return Err(format!("{}: no frame at {time_s:.1} s", clip.display()));
    }
    Ok(Frame { width, height, rgb })
}

/// Cropped `rgb24` frames of a clip, read one at a time.
pub struct FrameStream {
    child: Guarded,
    stdout: ChildStdout,
    pub width: u32,
    pub height: u32,
}

impl FrameStream {
    /// Frames decoded by `decode` from `start_s` for `duration_s` seconds (to the end when
    /// `None`) at `fps`, cropped to `crop` `(x, y, w, h)`.
    pub fn open(
        clip: &Path,
        decode: GpuDecode,
        (start_s, duration_s): (f64, Option<f64>),
        fps: u32,
        crop: (u32, u32, u32, u32),
    ) -> Result<Self, String> {
        let (_, _, width, height) = crop;
        let mut command = Command::new("ffmpeg");
        command.args(["-nostdin", "-v", "error", "-threads", "4"]);
        command.args(["-hwaccel", decode.hwaccel, "-hwaccel_output_format", decode.frames]);
        if let Some(extra) = decode.extra_frames {
            command.args(["-extra_hw_frames", extra]);
        }
        command.args(["-ss", &format!("{start_s:.3}")]).arg("-i").arg(clip);
        if let Some(duration) = duration_s {
            command.args(["-t", &format!("{duration:.3}")]);
        }
        command
            .args(["-vf", &graph(fps, crop, decode)])
            .args(["-an", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = Guarded::spawn(&mut command, DECODE_DEADLINE)
            .map_err(|e| format!("ffmpeg {}: {e}", clip.display()))?;
        let stdout = child.child().stdout.take().ok_or("ffmpeg without stdout")?;
        Ok(Self { child, stdout, width, height })
    }

    /// Bytes per frame.
    pub fn frame_len(&self) -> usize {
        usize::try_from(u64::from(self.width) * u64::from(self.height) * 3).unwrap_or(0)
    }

    /// Reads the next frame into `frame` (`frame_len` bytes); false at the end of the stream.
    pub fn next_into(&mut self, frame: &mut [u8]) -> Result<bool, String> {
        match self.stdout.read_exact(frame) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(false),
            Err(e) => Err(format!("reading frames: {e}")),
        }
    }

    /// Waits for ffmpeg and checks its exit status. A stream the GPU did not decode ends here:
    /// ffmpeg refused it rather than decode it on the CPU (module doc, Hardware only).
    pub fn finish(self) -> Result<(), String> {
        drop(self.stdout);
        if self.child.finish().map_err(|e| e.to_string())? {
            Ok(())
        } else {
            Err("ffmpeg failed (its log above): the GPU did not decode the stream, and no \
                 software decoder takes over"
                .to_owned())
        }
    }
}

/// Synthetic clips for the tests that run ffmpeg.
#[cfg(test)]
pub mod fixture {
    use std::path::Path;
    use std::process::{Command, Stdio};

    use crate::platform::Guarded;

    /// Writes the `lavfi` `source` to `clip` as H.264, with a GPU's encoder when one takes it
    /// (NVENC wants at least 145 x 49 or so; keep the source at 256 x 144), else with x264. The
    /// decode under test then runs on the GPU, whatever made the stream.
    pub fn h264(source: &str, clip: &Path) {
        let written = ["h264_nvenc", "h264_amf", "libx264"]
            .into_iter()
            .any(|encoder| write(source, &["-c:v", encoder, "-pix_fmt", "yuv420p"], clip));
        assert!(written, "ffmpeg wrote the synthetic H.264 clip");
    }

    /// Writes the `lavfi` `source` to `clip` with the encoder arguments `codec`; false when
    /// ffmpeg failed.
    pub fn write(source: &str, codec: &[&str], clip: &Path) -> bool {
        let mut command = Command::new("ffmpeg");
        command.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source]);
        command.args(codec).arg(clip).stdin(Stdio::null());
        Guarded::spawn(&mut command, super::PROBE_DEADLINE)
            .and_then(Guarded::finish)
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_stream_gets_its_gpu_path_and_the_rest_is_refused() {
        assert_eq!(gpu_decode("h264", "yuv420p"), Ok(D3D11_8BIT));
        assert_eq!(gpu_decode("vp9", "yuv420p"), Ok(D3D11_8BIT));
        assert_eq!(gpu_decode("hevc", "yuv420p10le"), Ok(D3D11_10BIT));
        assert_eq!(gpu_decode("hevc", "yuv444p"), Ok(NVDEC_444));
        // NVDEC refuses the recorder's 4:4:4 clips with extra surfaces (regression).
        assert_eq!(NVDEC_444.extra_frames, None);
        for (codec, pix_fmt) in [("ffv1", "yuv420p"), ("h264", "yuv444p"), ("hevc", "gbrp")] {
            let refused = gpu_decode(codec, pix_fmt).unwrap_err();
            assert!(refused.contains("GPU only"), "{codec} {pix_fmt}: {refused}");
        }
    }

    #[test]
    fn the_graph_downloads_from_the_gpu_before_the_exact_crop() {
        assert_eq!(
            graph(10, (3, 1, 7, 5), D3D11_8BIT),
            "fps=10,hwdownload,format=nv12,format=rgb24,crop=7:5:3:1"
        );
    }

    #[test]
    #[ignore = "tool: ffmpeg"]
    fn a_box_of_odd_offset_and_size_is_cropped_exactly_frame_after_frame() {
        // Regression: the crop on the decoder's yuv420 frame rounded (3, 1, 7, 5) to (2, 0, 6,
        // 4), so 105-byte reads of 72-byte frames returned 3 frames of shifted bytes, not 5.
        let dir = std::env::temp_dir().join(format!("detect-eval-crop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("box.mkv");
        let source = "color=c=black:size=256x144:rate=10:duration=0.5,\
                      drawbox=x=3:y=1:w=7:h=5:color=red:t=fill,format=yuv420p";
        fixture::h264(source, &clip);
        let info = probe(&clip).unwrap();
        assert_eq!(info.decode, Ok(D3D11_8BIT));
        let mut stream =
            FrameStream::open(&clip, info.decode.unwrap(), (0.0, None), 10, (3, 1, 7, 5)).unwrap();
        let mut frame = vec![0; stream.frame_len()];
        let mut frames = 0;
        while stream.next_into(&mut frame).unwrap() {
            frames += 1;
            // Pixel (3, 2), the middle of the box, away from the subsampled chroma at its edges.
            let [r, g, b] = [frame[51], frame[52], frame[53]];
            assert!(r > 150 && g < 90 && b < 90, "frame {frames}: {r}, {g}, {b}");
        }
        stream.finish().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((frame.len(), frames), (7 * 5 * 3, 5));
    }

    #[test]
    #[ignore = "tool: ffmpeg"]
    fn a_stream_the_gpu_cannot_decode_is_refused_not_decoded_on_the_cpu() {
        // Without the download from GPU memory, `-hwaccel d3d11va` decoded this FFV1 clip on
        // the CPU and returned its frames, which the hardware-only rule forbids.
        let dir = std::env::temp_dir().join(format!("detect-eval-refuse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("ffv1.mkv");
        let source = "color=c=red:size=256x144:rate=10:duration=0.5,format=yuv420p";
        assert!(fixture::write(source, &["-c:v", "ffv1"], &clip), "ffmpeg wrote the FFV1 clip");
        let probed = probe(&clip).and_then(|info| info.decode);
        // Forced onto the D3D11 path anyway, ffmpeg itself refuses the frames its fallback made.
        let mut stream =
            FrameStream::open(&clip, D3D11_8BIT, (0.0, None), 10, (0, 0, 8, 8)).unwrap();
        let mut frame = vec![0; stream.frame_len()];
        let decoded = stream.next_into(&mut frame).unwrap();
        let finished = stream.finish();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(probed.unwrap_err().contains("ffv1 in yuv420p"));
        assert!(!decoded, "no frame came out");
        assert!(finished.unwrap_err().contains("no software decoder"));
    }
}
