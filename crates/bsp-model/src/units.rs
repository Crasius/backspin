//! Units as types (RS-DO-04): frame rates, bitrates, byte sizes, and the rational time bases of
//! containers with the one conversion from QPC time into them.

use std::fmt;

use bsp_i18n::language;
use serde::{Deserialize, Serialize};

use crate::time::{HNS_PER_SEC, TimeSpan};

/// Frames per second as a ratio (`144/1`, `60000/1001`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub const fn new(num: u32, den: u32) -> Self {
        Self { num, den }
    }

    pub const fn fps(fps: u32) -> Self {
        Self { num: fps, den: 1 }
    }

    /// The duration of one frame in 100 ns units, rounded to the nearest unit; zero when the
    /// rate is invalid.
    pub fn frame_duration(self) -> TimeSpan {
        if self.num == 0 || self.den == 0 {
            return TimeSpan::ZERO;
        }
        let num = i64::from(self.den) * HNS_PER_SEC;
        let den = i64::from(self.num);
        TimeSpan::from_hns((num + den / 2) / den)
    }

    /// Frame rate rounded to whole frames per second, for display.
    pub const fn rounded(self) -> u32 {
        match self.num.saturating_add(self.den / 2).checked_div(self.den) {
            Some(fps) => fps,
            None => 0,
        }
    }

    /// The container time base of one tick per frame.
    pub const fn as_time_base(self) -> TimeBase {
        TimeBase { num: self.den, den: self.num }
    }
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::fps(144)
    }
}

/// A frame or texture size in pixels: the captured picture, a pool texture, the encoder input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrameSize {
    pub width: u32,
    pub height: u32,
}

impl FrameSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Both sides even, as 4:2:0 chroma (NV12, P010) needs.
    pub const fn is_even(self) -> bool {
        self.width.is_multiple_of(2) && self.height.is_multiple_of(2)
    }
}

impl fmt::Display for FrameSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// The pixel format of captured frames: the WGC frame pool's format and the format of the GPU
/// textures the frames are copied into, so the two always agree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CaptureFormat {
    /// `B8G8R8A8_UNORM`, for an SDR display.
    #[default]
    Bgra8,
    /// `R16G16B16A16_FLOAT` (scRGB, linear), for an HDR display, with the display's levels the
    /// GPU passes tone-map it to SDR by (`bsp-gpu` module `tone`).
    Rgba16Float(HdrLevels),
}

/// The light levels of an HDR display, as Windows reports them when a capture starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HdrLevels {
    /// Windows' SDR white level in nits (Settings, Display, HDR, "SDR content brightness"): where
    /// the desktop's white sits, and the white of the SDR clip.
    pub sdr_white_nits: u16,
    /// The display's peak luminance in nits, as its driver reports it.
    pub peak_nits: u16,
}

/// Bits per second.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Bitrate(u32);

impl Bitrate {
    pub const fn from_bps(bps: u32) -> Self {
        Self(bps)
    }

    pub const fn from_kbps(kbps: u32) -> Self {
        Self(kbps.saturating_mul(1000))
    }

    pub const fn from_mbps(mbps: u32) -> Self {
        Self(mbps.saturating_mul(1_000_000))
    }

    pub const fn as_bps(self) -> u32 {
        self.0
    }

    /// The bytes this rate produces over `span` (zero for a negative span).
    pub fn bytes_over(self, span: TimeSpan) -> ByteSize {
        let hns = u128::try_from(span.as_hns()).unwrap_or(0);
        let bytes = u128::from(self.0) * hns / (8 * 10_000_000);
        ByteSize(u64::try_from(bytes).unwrap_or(u64::MAX))
    }
}

/// `100 Mbps`, `160 kbps`, the unit held to its number by a non-breaking space, so a wrapped
/// line never starts with a unit.
impl fmt::Display for Bitrate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 >= 1_000_000 {
            write!(f, "{}\u{a0}Mbps", self.0 / 1_000_000)
        } else {
            write!(f, "{}\u{a0}kbps", self.0 / 1000)
        }
    }
}

/// A size in bytes.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ByteSize(u64);

impl ByteSize {
    pub const ZERO: Self = Self(0);

    pub const fn from_bytes(bytes: u64) -> Self {
        Self(bytes)
    }

    pub const fn from_mib(mib: u64) -> Self {
        Self(mib.saturating_mul(1 << 20))
    }

    pub const fn from_gib(gib: u64) -> Self {
        Self(gib.saturating_mul(1 << 30))
    }

    pub const fn as_bytes(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

/// `1.4 GB`, `820 MB`, `12 KB`: decimal units with one decimal above 1 GB, as Explorer shows,
/// the unit held to its number by a non-breaking space and the decimal sign the language's.
impl fmt::Display for ByteSize {
    #[expect(clippy::cast_precision_loss, reason = "display value with one decimal")]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = self.0 as f64;
        if self.0 >= 1_000_000_000 {
            let tenths = format!("{:.1}", b / 1e9);
            write!(
                f,
                "{}\u{a0}GB",
                tenths.replace('.', language().decimal.encode_utf8(&mut [0; 4]))
            )
        } else if self.0 >= 1_000_000 {
            write!(f, "{:.0}\u{a0}MB", b / 1e6)
        } else if self.0 >= 1000 {
            write!(f, "{:.0}\u{a0}KB", b / 1e3)
        } else {
            write!(f, "{}\u{a0}B", self.0)
        }
    }
}

/// A container time base: one tick lasts `num / den` seconds (MP4 track timescale `1/90000`,
/// audio `1/48000`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeBase {
    pub num: u32,
    pub den: u32,
}

impl TimeBase {
    pub const fn new(num: u32, den: u32) -> Self {
        Self { num, den }
    }

    /// The span as ticks of this base, rounded to the nearest tick. `None` when the base is
    /// invalid or the result does not fit.
    pub fn ticks_of(self, span: TimeSpan) -> Option<i64> {
        if self.num == 0 || self.den == 0 {
            return None;
        }
        let num = i128::from(span.as_hns()) * i128::from(self.den);
        let den = i128::from(HNS_PER_SEC) * i128::from(self.num);
        let half = if num < 0 { -den / 2 } else { den / 2 };
        i64::try_from((num + half) / den).ok()
    }

    /// Ticks of this base as a span, rounded to the nearest 100 ns. `None` when the base is
    /// invalid or the result does not fit.
    pub fn span_of(self, ticks: i64) -> Option<TimeSpan> {
        if self.num == 0 || self.den == 0 {
            return None;
        }
        let num = i128::from(ticks) * i128::from(self.num) * i128::from(HNS_PER_SEC);
        let den = i128::from(self.den);
        let half = if num < 0 { -den / 2 } else { den / 2 };
        i64::try_from((num + half) / den).ok().map(TimeSpan::from_hns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_duration_rounds_to_nearest_hns() {
        assert_eq!(FrameRate::fps(144).frame_duration().as_hns(), 69_444);
        assert_eq!(FrameRate::new(60_000, 1001).frame_duration().as_hns(), 166_833);
        assert_eq!(FrameRate::new(0, 1).frame_duration(), TimeSpan::ZERO);
    }

    #[test]
    fn time_base_round_trips_an_hour_of_frames_exactly() {
        // 144 fps in a 1/90000 base: frame n sits at n * 625 ticks, also after an hour.
        let tb = TimeBase::new(1, 90_000);
        let frame = FrameRate::fps(144).frame_duration();
        let n = 144 * 3600;
        let exact = TimeSpan::from_hns(i64::from(n) * 10_000_000 / 144);
        assert_eq!(tb.ticks_of(exact), Some(i64::from(n) * 625));
        assert_eq!(tb.ticks_of(frame), Some(625));
        assert_eq!(tb.span_of(625), Some(TimeSpan::from_hns(69_444)));
        assert_eq!(TimeBase::new(1, 0).ticks_of(frame), None);
    }

    #[test]
    fn bitrate_bytes_over_span() {
        // 100 Mbps for two minutes is 1.5 GB.
        let bytes = Bitrate::from_mbps(100).bytes_over(TimeSpan::from_secs(120));
        assert_eq!(bytes.as_bytes(), 1_500_000_000);
        assert_eq!(Bitrate::from_mbps(1).bytes_over(TimeSpan::from_secs(-1)), ByteSize::ZERO);
    }

    #[test]
    fn sizes_display_like_explorer() {
        assert_eq!(ByteSize::from_bytes(1_440_000_000).to_string(), "1.4\u{a0}GB");
        assert_eq!(ByteSize::from_bytes(820_400_000).to_string(), "820\u{a0}MB");
        assert_eq!(ByteSize::from_bytes(12_300).to_string(), "12\u{a0}KB");
        assert_eq!(ByteSize::from_bytes(999).to_string(), "999\u{a0}B");
        bsp_i18n::set_language(bsp_i18n::Language::of_tag("de").unwrap());
        assert_eq!(ByteSize::from_bytes(1_440_000_000).to_string(), "1,4\u{a0}GB");
        bsp_i18n::set_language(&bsp_i18n::LANGUAGES[0]);
    }

    #[test]
    fn bitrates_keep_their_unit_on_the_line_of_their_number() {
        assert_eq!(Bitrate::from_mbps(100).to_string(), "100\u{a0}Mbps");
        assert_eq!(Bitrate::from_kbps(160).to_string(), "160\u{a0}kbps");
    }
}
