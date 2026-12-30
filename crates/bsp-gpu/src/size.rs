//! Frame sizes and the scaling math of the conversion pass.
//!
//! - [`output_size`] turns the captured content size and the output resolution setting into the
//!   NV12 size: even on both axes (4:2:0 chroma covers 2x2 pixels), aspect kept, never larger
//!   than the content. Upscaling would spend bitrate on pixels that carry nothing, so a target
//!   height at or above the content's height records natively.
//! - [`ScalePlan`] says how the shader samples the source for one output size: an axis whose
//!   output is the source floored to even is a crop of the last odd column or row, read 1:1; any
//!   other axis is a scale with bilinear taps spread over each output pixel's footprint, one tap
//!   per two source pixels (a tap averages a 2x2 neighbourhood), at most [`MAX_TAPS`] per axis.
//!   Beyond a 16:1 downscale the filter undersamples; no setting asks for that.
//! - **Another shape** gets bars. An output keeps its size while the game's window may take any, so
//!   the picture is made as large as fits, in its own shape and in the middle, and the rest is
//!   black. A picture whose bars would take less than a part in [`THIN`] of a side fills it
//!   instead: rounding, and an encoder that codes widths in steps of 8 (`bsp_encode::width_step`),
//!   take a few pixels from every window, and 1.6 % more in one direction are not seen.

use bsp_model::settings::OutputResolution;
use bsp_model::units::FrameSize;

use crate::error::GpuError;

/// The largest texture side D3D11 allows (`D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION`).
pub const MAX_DIMENSION: u32 = 16_384;

/// Bilinear taps per axis at most; enough for an 16:1 downscale.
pub const MAX_TAPS: u32 = 8;

/// Bars take at least a part in this many of an output's side (module doc, Another shape); our own
/// number.
const THIN: u32 = 64;

/// `size` when both sides lie in `1..=MAX_DIMENSION`.
pub(crate) fn checked(size: FrameSize) -> Result<FrameSize, GpuError> {
    let valid =
        (1..=MAX_DIMENSION).contains(&size.width) && (1..=MAX_DIMENSION).contains(&size.height);
    if valid {
        Ok(size)
    } else {
        Err(GpuError::InvalidSize { size, why: "sides must lie in 1 to 16384" })
    }
}

/// Both sides of `size` floored to even; fails below 2x2.
fn floored_to_even(size: FrameSize) -> Result<FrameSize, GpuError> {
    let even = FrameSize::new(size.width & !1, size.height & !1);
    if even.width < 2 || even.height < 2 {
        return Err(GpuError::InvalidSize { size, why: "NV12 needs at least 2x2" });
    }
    Ok(even)
}

/// The NV12 output size for captured content of `content` pixels (module doc).
pub fn output_size(content: FrameSize, setting: OutputResolution) -> Result<FrameSize, GpuError> {
    let native = floored_to_even(checked(content)?)?;
    let OutputResolution::Height(height) = setting else { return Ok(native) };
    let target = height & !1;
    if target < 2 {
        return Err(GpuError::InvalidSize {
            size: FrameSize::new(0, height),
            why: "the target height must be at least 2",
        });
    }
    if target >= native.height {
        return Ok(native);
    }
    // The width that keeps the aspect, rounded to the nearest even number:
    // 2 * round(w * t / (2 * h)) = 2 * floor((w * t + h) / (2 * h)).
    let (w, h, t) = (u64::from(content.width), u64::from(content.height), u64::from(target));
    let width = u32::try_from(2 * ((w * t + h) / (2 * h))).unwrap_or(native.width).max(2);
    Ok(FrameSize::new(width, target))
}

/// How the conversion samples the source for one output size (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScalePlan {
    pub src: FrameSize,
    pub dst: FrameSize,
    /// The part of `dst` that shows the source, and where it begins there, all even; around it lie
    /// black bars (module doc, Another shape).
    pub picture: FrameSize,
    pub at: [u32; 2],
    /// Source pixels per output pixel, per axis; exactly 1 on a 1:1 or cropped axis.
    pub scale: [f32; 2],
    /// Bilinear taps per output pixel, per axis.
    pub taps: [u32; 2],
    direct: bool,
}

impl ScalePlan {
    /// The plan from `src` to `dst`; `dst` must be even (NV12).
    pub fn new(src: FrameSize, dst: FrameSize) -> Result<Self, GpuError> {
        let src = checked(src)?;
        let dst = checked(dst)?;
        if !dst.is_even() {
            return Err(GpuError::InvalidSize { size: dst, why: "NV12 output must be even" });
        }
        let picture = fitted(src, dst);
        let before = |whole: u32, part: u32| ((whole - part) / 2) & !1;
        let at = [before(dst.width, picture.width), before(dst.height, picture.height)];
        let (scale_x, taps_x) = axis(src.width, picture.width)?;
        let (scale_y, taps_y) = axis(src.height, picture.height)?;
        let direct = one_to_one(src.width, picture.width) && one_to_one(src.height, picture.height);
        Ok(Self {
            src,
            dst,
            picture,
            at,
            scale: [scale_x, scale_y],
            taps: [taps_x, taps_y],
            direct,
        })
    }

    /// Both axes read the source 1:1, so the shader loads texels instead of filtering.
    pub fn is_direct(&self) -> bool {
        self.direct
    }
}

/// The largest even part of `dst` in the shape of `src`; the whole of a side that lacks less than a
/// part in [`THIN`] of it (module doc, Another shape).
fn fitted(src: FrameSize, dst: FrameSize) -> FrameSize {
    // The side of `dst` that goes with its other side `whole` in the shape `part` to `of`.
    let side = |whole: u32, part: u32, of: u32, most: u32| {
        let exact = u64::from(whole) * u64::from(part) / u64::from(of);
        let side = u32::try_from(exact).unwrap_or(most).clamp(2, most) & !1;
        if most - side < most.div_ceil(THIN) { most } else { side }
    };
    FrameSize::new(
        side(dst.height, src.width, src.height, dst.width),
        side(dst.width, src.height, src.width, dst.height),
    )
}

/// The output side equals the source side, or is the odd source side floored to even (a crop).
fn one_to_one(src: u32, dst: u32) -> bool {
    dst == src || (dst + 1 == src && !src.is_multiple_of(2))
}

fn axis(src: u32, dst: u32) -> Result<(f32, u32), GpuError> {
    if one_to_one(src, dst) {
        return Ok((1.0, 1));
    }
    let as_f32 = |v: u32| {
        u16::try_from(v).map(f32::from).map_err(|_| GpuError::InvalidSize {
            size: FrameSize::new(src, dst),
            why: "sides must lie in 1 to 16384",
        })
    };
    let scale = as_f32(src)? / as_f32(dst)?;
    // ceil(src / (2 * dst)): one tap per two source pixels of the footprint.
    let taps = src.div_ceil(2 * dst).clamp(1, MAX_TAPS);
    Ok((scale, taps))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u32, height: u32) -> FrameSize {
        FrameSize::new(width, height)
    }

    #[test]
    fn output_size_keeps_aspect_rounds_to_even_and_never_upscales() {
        let cases = [
            (size(2560, 1440), OutputResolution::Native, size(2560, 1440)),
            (size(1919, 1079), OutputResolution::Native, size(1918, 1078)),
            (size(2560, 1440), OutputResolution::Height(1080), size(1920, 1080)),
            (size(3440, 1440), OutputResolution::Height(1080), size(2580, 1080)),
            (size(1920, 1080), OutputResolution::Height(720), size(1280, 720)),
            (size(1366, 768), OutputResolution::Height(721), size(1280, 720)),
            (size(2560, 1440), OutputResolution::Height(2160), size(2560, 1440)),
            (size(1919, 1079), OutputResolution::Height(1079), size(1918, 1078)),
        ];
        for (content, setting, expected) in cases {
            assert_eq!(output_size(content, setting).unwrap(), expected, "{content} {setting:?}");
        }
    }

    #[test]
    fn output_size_refuses_frames_without_a_2x2_block() {
        for (content, setting) in [
            (size(1, 1080), OutputResolution::Native),
            (size(0, 0), OutputResolution::Native),
            (size(20_000, 1080), OutputResolution::Native),
            (size(1920, 1080), OutputResolution::Height(1)),
        ] {
            assert!(output_size(content, setting).is_err(), "{content} {setting:?}");
        }
    }

    #[test]
    fn scale_plan_reads_native_and_cropped_axes_one_to_one() {
        let native = ScalePlan::new(size(2560, 1440), size(2560, 1440)).unwrap();
        assert!(native.is_direct());
        let cropped = ScalePlan::new(size(1919, 1079), size(1918, 1078)).unwrap();
        assert!(cropped.is_direct());
        // An even source one pixel larger is a real (if tiny) scale, not a crop.
        let shrunk = ScalePlan::new(size(1920, 1080), size(1918, 1080)).unwrap();
        assert!(!shrunk.is_direct());
        assert_eq!(shrunk.scale[1].to_bits(), 1.0_f32.to_bits());
    }

    fn scaled(src: FrameSize, dst: FrameSize) -> ([f32; 2], [u32; 2]) {
        let plan = ScalePlan::new(src, dst).unwrap();
        (plan.scale, plan.taps)
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
    }

    #[test]
    fn scale_plan_spreads_one_tap_per_two_source_pixels() {
        let cases = [
            (size(2560, 1440), size(1920, 1080), [4.0 / 3.0; 2], [1, 1]),
            (size(1280, 720), size(640, 360), [2.0; 2], [1, 1]),
            (size(3840, 2160), size(1280, 720), [3.0; 2], [2, 2]),
            (size(16_384, 16_384), size(2, 2), [8192.0; 2], [MAX_TAPS; 2]),
            (size(640, 360), size(1280, 720), [0.5; 2], [1, 1]),
        ];
        for (src, dst, scale, taps) in cases {
            let (got_scale, got_taps) = scaled(src, dst);
            assert!(close(got_scale, scale) && got_taps == taps, "{src} -> {dst}");
        }
    }

    #[test]
    fn scale_plan_refuses_an_odd_output() {
        assert!(ScalePlan::new(size(1920, 1080), size(1279, 720)).is_err());
    }

    /// Regression: a window that changed its shape in a session was drawn over the whole output,
    /// squeezed or stretched.
    #[test]
    fn a_picture_of_another_shape_keeps_it_between_bars() {
        let whole = [0, 0];
        // (source, output, the picture there, where it begins)
        let cases = [
            (size(1280, 720), size(1920, 1080), size(1920, 1080), whole),
            // A title bar less: read 1:1, 32 lines of bars above and below.
            (size(1920, 1017), size(1920, 1080), size(1920, 1016), [0, 32]),
            (size(1280, 1024), size(1920, 1080), size(1350, 1080), [284, 0]),
            (size(1080, 1920), size(1920, 1080), size(606, 1080), [656, 0]),
            (size(3440, 1440), size(2560, 1440), size(2560, 1070), [0, 184]),
            // Taller than the output and as wide.
            (size(1920, 1200), size(1920, 1080), size(1728, 1080), [96, 0]),
            // Steps of 8 in the width, an odd side, and one of a single pixel.
            (size(1366, 768), size(1360, 768), size(1360, 768), whole),
            (size(1920, 1079), size(1920, 1078), size(1920, 1078), whole),
            (size(16_384, 1), size(1280, 720), size(1280, 2), [0, 358]),
        ];
        for (src, dst, picture, at) in cases {
            let plan = ScalePlan::new(src, dst).unwrap();
            assert_eq!((plan.picture, plan.at), (picture, at), "{src} in {dst}");
        }
        let cut = ScalePlan::new(size(1920, 1017), size(1920, 1080)).unwrap();
        assert!(cut.is_direct(), "no pixel of it is mixed with another");
    }
}
