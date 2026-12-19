//! The colour mode of a capture target's display (`session` module doc, Colour): read at
//! each start, rebuild and resume of a session and when `crate::display` says the display's
//! colour or the window's monitor changed, never per frame and never on a timer.
//!
//! - **HDR or SDR.** The display is the monitor the window is on (its nearest one) or the monitor
//!   captured. Its DXGI output's colour space (`IDXGIOutput6::GetDesc1`) is
//!   `DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020` while Windows runs it in HDR ("advanced
//!   colour") \[docs: `DXGI_OUTPUT_DESC1`\]. A fresh factory each time, as an older one keeps the
//!   outputs it enumerated \[docs: `IDXGIFactory1::IsCurrent`\].
//! - **Levels.** The peak is the output's `MaxLuminance` in nits; the SDR white level comes from
//!   `DisplayConfigGetDeviceInfo` with `DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL` for the
//!   display path whose source has the output's GDI device name, as a multiplier of 80 nits times
//!   1000 \[docs: `DISPLAYCONFIG_SDR_WHITE_LEVEL`\].
//! - **Fallbacks.** A display whose output is not found reads as SDR, as the capture was before
//!   (BGRA8, Windows' own conversion). A white level that cannot be read is 80 nits, the scRGB
//!   reference white; a peak that is unknown or below the white is the white, which leaves the
//!   tone map a plain clip above white \[untested\].

use std::ffi::c_void;

use bsp_model::units::{CaptureFormat, HdrLevels};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LUID};
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput6,
};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::core::Interface;

use super::desktop::window_of;
use crate::session::CaptureTarget;

/// The scRGB reference white: 1.0 is 80 nits \[docs: `DISPLAYCONFIG_SDR_WHITE_LEVEL`\].
const REFERENCE_WHITE_NITS: u16 = 80;

/// The capture format for `target` now: FP16 with the display's levels on an HDR display, BGRA8
/// otherwise (module doc).
pub(crate) fn capture_format(target: CaptureTarget) -> CaptureFormat {
    let monitor = match target {
        // SAFETY: a plain query; a stale window handle yields the nearest monitor or null.
        CaptureTarget::Window(hwnd) => unsafe {
            MonitorFromWindow(window_of(hwnd), MONITOR_DEFAULTTONEAREST)
        },
        CaptureTarget::Monitor(monitor) => HMONITOR(monitor as *mut c_void),
    };
    let Some(output) = output_of(monitor) else { return CaptureFormat::Bgra8 };
    if output.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
        return CaptureFormat::Bgra8;
    }
    CaptureFormat::Rgba16Float(levels(sdr_white_level(&output.DeviceName), output.MaxLuminance))
}

/// The levels from the raw SDR white level (a multiplier of 80 nits times 1000) and the peak in
/// nits, with the module doc's fallbacks.
pub(crate) fn levels(white_level: Option<u32>, max_luminance: f32) -> HdrLevels {
    let white = white_level
        .map(|raw| u64::from(raw) * u64::from(REFERENCE_WHITE_NITS) / 1000)
        .and_then(|nits| u16::try_from(nits).ok())
        .filter(|&nits| nits > 0)
        .unwrap_or(REFERENCE_WHITE_NITS);
    let peak = if max_luminance.is_finite() && max_luminance >= f32::from(white) {
        // Within u16 by the clamp; nits are whole numbers to the tone map.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let nits = max_luminance.round().min(f32::from(u16::MAX)) as u16;
        nits
    } else {
        white
    };
    HdrLevels { sdr_white_nits: white, peak_nits: peak }
}

/// The DXGI output description of `monitor`, from any adapter; `None` when none drives it or a
/// call fails.
fn output_of(monitor: HMONITOR) -> Option<DXGI_OUTPUT_DESC1> {
    if monitor.is_invalid() {
        return None;
    }
    // SAFETY: no preconditions; the factory is released when it drops.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    for adapter_index in 0_u32.. {
        // SAFETY: an index past the last adapter returns DXGI_ERROR_NOT_FOUND.
        let adapter = unsafe { factory.EnumAdapters1(adapter_index) }.ok()?;
        for output_index in 0_u32.. {
            // SAFETY: an index past the last output returns DXGI_ERROR_NOT_FOUND.
            let Ok(output) = (unsafe { adapter.EnumOutputs(output_index) }) else { break };
            let Ok(output) = output.cast::<IDXGIOutput6>() else { continue };
            // SAFETY: a valid output; the call fills a plain struct.
            let Ok(desc) = (unsafe { output.GetDesc1() }) else { continue };
            if desc.Monitor == monitor {
                return Some(desc);
            }
        }
    }
    None
}

/// The raw SDR white level of the display whose source is the GDI device `device` (`\\.\DISPLAYn`),
/// or `None` when no active path has it or a call fails.
fn sdr_white_level(device: &[u16; 32]) -> Option<u32> {
    let paths = active_paths()?;
    let path = paths.iter().find(|path| {
        source_name(path.sourceInfo.adapterId, path.sourceInfo.id)
            .is_some_and(|name| same_name(&name, device))
    })?;
    let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
        header: header::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(
            DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
            path.targetInfo.adapterId,
            path.targetInfo.id,
        ),
        SDRWhiteLevel: 0,
    };
    // SAFETY: the packet starts with its header, whose size is the packet's.
    let read = unsafe { DisplayConfigGetDeviceInfo(&raw mut white.header) };
    (read == 0).then_some(white.SDRWhiteLevel)
}

/// The active display paths. A display added between the size query and the query makes the
/// buffers too small (`ERROR_INSUFFICIENT_BUFFER` \[docs: `QueryDisplayConfig`\]), so the pair
/// runs once more with new sizes before it gives up.
fn active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    for _try in 0..2 {
        let (mut path_count, mut mode_count) = (0_u32, 0_u32);
        // SAFETY: both out pointers are valid locals.
        let sized = unsafe {
            GetDisplayConfigBufferSizes(
                QDC_ONLY_ACTIVE_PATHS,
                &raw mut path_count,
                &raw mut mode_count,
            )
        };
        if sized != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); usize::try_from(path_count).ok()?];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); usize::try_from(mode_count).ok()?];
        // SAFETY: the arrays hold the counts passed, which the call may lower; no topology id is
        // asked for with these flags.
        let queried = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &raw mut path_count,
                paths.as_mut_ptr(),
                &raw mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        if queried == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if queried != ERROR_SUCCESS {
            return None;
        }
        paths.truncate(usize::try_from(path_count).ok()?);
        return Some(paths);
    }
    None
}

/// The GDI device name of the display source `id` on `adapter`.
fn source_name(adapter: LUID, id: u32) -> Option<[u16; 32]> {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            adapter,
            id,
        ),
        viewGdiDeviceName: [0; 32],
    };
    // SAFETY: the packet starts with its header, whose size is the packet's.
    let read = unsafe { DisplayConfigGetDeviceInfo(&raw mut name.header) };
    (read == 0).then_some(name.viewGdiDeviceName)
}

fn header<T>(
    kind: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_TYPE,
    adapter: LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: u32::try_from(size_of::<T>()).unwrap_or(0),
        adapterId: adapter,
        id,
    }
}

/// Whether two NUL-terminated UTF-16 names are equal.
fn same_name(a: &[u16; 32], b: &[u16; 32]) -> bool {
    let end = |name: &[u16; 32]| name.iter().position(|&c| c == 0).unwrap_or(name.len());
    a.get(..end(a)) == b.get(..end(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_take_windows_white_level_and_the_peak_with_fallbacks() {
        // (case, raw white level, peak, expected white, expected peak)
        let cases = [
            ("reference white", Some(1000), 1000.0, 80, 1000),
            ("200 nits on a 600-nit display", Some(2500), 599.6, 200, 600),
            ("no white level", None, 1000.0, 80, 1000),
            ("a white level of zero", Some(0), 1000.0, 80, 1000),
            ("no peak", Some(2500), 0.0, 200, 200),
            ("a peak below the white", Some(5000), 300.0, 400, 400),
            ("a broken peak", Some(1000), f32::NAN, 80, 80),
        ];
        for (case, raw, peak, white, want_peak) in cases {
            let got = levels(raw, peak);
            assert_eq!(got, HdrLevels { sdr_white_nits: white, peak_nits: want_peak }, "{case}");
        }
    }

    /// Prints what Windows reports for each monitor: whether a capture there is HDR, and its
    /// levels.
    #[test]
    #[ignore = "display: reads the monitors' colour mode; prints it"]
    fn prints_the_capture_format_of_every_monitor() {
        use windows::Win32::Foundation::{LPARAM, RECT};
        use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC};
        use windows::core::BOOL;

        unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
            // SAFETY: `out` is the address of the vector below, alive for the enumeration.
            let found = unsafe { &mut *(out.0 as *mut Vec<isize>) };
            found.push(m.0 as isize);
            BOOL(1)
        }
        let mut found: Vec<isize> = Vec::new();
        // SAFETY: the callback only pushes into the vector whose address it gets.
        let listed =
            unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut found as isize)) };
        assert!(listed.as_bool());
        for monitor in found {
            let format = capture_format(CaptureTarget::Monitor(monitor));
            let output = output_of(HMONITOR(monitor as *mut c_void));
            let space = output.map(|desc| (desc.ColorSpace, desc.MaxLuminance));
            let white = output.and_then(|desc| sdr_white_level(&desc.DeviceName));
            println!(
                "monitor {monitor:#x}: {format:?}, output {space:?}, raw white level {white:?}"
            );
        }
    }
}
