//! The codecs of a file as the `codecs` parameter of its MIME type names them (RFC 6381), which
//! is how a web page asks the browser whether it plays the file before it loads it:
//! `av01.0.13M.08, mp4a.40.2`.
//!
//! - **H.264** (`avc1.PPCCLL`): the three bytes after the version in `avcC`, in hexadecimal.
//! - **HEVC** (`hvc1.…`, ISO/IEC 14496-15 Annex E): the profile space and profile, the
//!   compatibility flags in reverse bit order, the tier and level, then the constraint bytes
//!   without the zeros at their end.
//! - **AV1** (`av01.P.LLT.DD`, the AV1 binding, Codecs Parameter String): profile, level, tier
//!   and bit depth. The six optional fields go along together, and only when one of them is not
//!   the default the short form stands for: another chroma layout, other colours than BT.709 or
//!   the full range. A stream that names no colours keeps the short form.
//! - **AAC** (`mp4a.40.N`): N is the audio object type.

use std::fmt::Write as _;

use super::VideoConfig;
use super::av1::{Av1Config, Chroma};
use crate::read::Mp4File;
use crate::track::TrackSpec;
use bsp_model::clip::VideoCodec;

/// The codecs of the tracks of `file`, the video's first, each named once (module doc); `None`
/// for a file with a configuration too short to name.
pub fn codecs_of(file: &Mp4File) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    for track in file.tracks() {
        let name = match &track.spec {
            TrackSpec::Video(video) => name_of(&video.config)?,
            TrackSpec::Audio(audio) => format!("mp4a.40.{}", audio.config.object_type),
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    (!names.is_empty()).then(|| names.join(", "))
}

/// The name of a video stream (module doc).
pub(super) fn name_of(config: &VideoConfig) -> Option<String> {
    match config {
        VideoConfig::Av1(config) => Some(av1(config)),
        VideoConfig::Nal(config) if config.codec() == VideoCodec::H264 => h264(config.record()),
        VideoConfig::Nal(config) => hevc(config.record()),
    }
}

fn av1(config: &Av1Config) -> String {
    let info = config.info();
    let tier = if info.tier == 0 { 'M' } else { 'H' };
    let mut name = format!("av01.{}.{:02}{tier}.{:02}", info.profile, info.level, info.bit_depth);
    let mono = u8::from(info.chroma == Chroma::Mono);
    let chroma = match info.chroma {
        Chroma::Mono | Chroma::Yuv420 => 110 + u16::from(info.chroma_sample_position),
        Chroma::Yuv422 => 100,
        Chroma::Yuv444 => 0,
    };
    let (primaries, transfer, matrix) =
        info.color.map_or((1, 1, 1), |color| (color.primaries, color.transfer, color.matrix));
    let full_range = u8::from(info.full_range);
    let is_default =
        (mono, chroma, full_range) == (0, 110, 0) && (primaries, transfer, matrix) == (1, 1, 1);
    if !is_default {
        // Writing into a String does not fail.
        let _written = write!(
            name,
            ".{mono}.{chroma:03}.{primaries:02}.{transfer:02}.{matrix:02}.{full_range}"
        );
    }
    name
}

/// From the body of `avcC`.
fn h264(record: &[u8]) -> Option<String> {
    let [profile, constraints, level] = record.get(1..4)?.try_into().ok()?;
    Some(format!("avc1.{profile:02X}{constraints:02X}{level:02X}"))
}

/// From the body of `hvcC`.
fn hevc(record: &[u8]) -> Option<String> {
    let general: [u8; 12] = record.get(1..13)?.try_into().ok()?;
    let [first, c0, c1, c2, c3, constraints @ .., level] = general;
    let space = match first >> 6 {
        0 => "",
        1 => "A",
        2 => "B",
        _ => "C",
    };
    let tier = if first & 0x20 == 0 { 'L' } else { 'H' };
    let compatible = u32::from_be_bytes([c0, c1, c2, c3]).reverse_bits();
    let mut name = format!("hvc1.{space}{}.{compatible:X}.{tier}{level}", first & 0x1F);
    let used = constraints.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
    for byte in constraints.iter().take(used) {
        let _written = write!(name, ".{byte:X}");
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h264_is_named_by_the_three_bytes_after_the_version() {
        assert_eq!(h264(&[1, 0x64, 0x00, 0x28, 0xFF]).as_deref(), Some("avc1.640028"));
        assert_eq!(h264(&[1, 0x64]), None, "a record cut short");
    }

    #[test]
    fn hevc_is_named_with_reversed_flags_and_without_trailing_zeros() {
        // Main at level 3.1, progressive and frame only, the standard's own example.
        let main = [1, 0x01, 0x60, 0, 0, 0, 0xB0, 0, 0, 0, 0, 0, 93];
        assert_eq!(hevc(&main).as_deref(), Some("hvc1.1.6.L93.B0"));
        // Main 10 in the high tier, a zero between two constraint bytes.
        let high = [1, 0x22, 0x20, 0, 0, 0, 0x90, 0, 0x08, 0, 0, 0, 150];
        assert_eq!(hevc(&high).as_deref(), Some("hvc1.2.4.H150.90.0.8"));
        assert_eq!(hevc(&main[..12]), None, "a record cut short");
    }
}
