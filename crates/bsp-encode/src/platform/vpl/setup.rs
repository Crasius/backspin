//! A oneVPL session on our D3D11 device and what it can do: the session and the capability
//! query.
//!
//! - **Session.** `MFXInitialize` with `AccelerationMode` = D3D11 and `VendorImplID` = the
//!   adapter's index in `EnumAdapters1` (the dispatcher's low-latency rule), then
//!   `MFXVideoCORE_SetHandle(MFX_HANDLE_D3D11_DEVICE)`. `MFXInitialize` refusing is
//!   `DriverTooOld`; there is no version floor of our own, and `MFXQueryVersion` names the
//!   runtime's API version in the log. [`Runtime`] closes the session on drop.
//! - **Capability query.** `MFXVideoENCODE_Query` per codec at 1280 x 720: NV12 (then 8-bit), P010
//!   with Main 10 (then 10-bit; never for H.264, our own rule as NVENC's), `mfxExtEncoderROI`
//!   asked with 256 for the number of regions the codec takes (not for AV1: the headers name only
//!   H.264 and HEVC), each a 16 x 16 block of its own inside the picture: H.264's `Query` refuses
//!   a rectangle whose right edge is not past its left, so all-zero ones never offered
//!   H.264's regions. The largest size is the largest of 1920 x 1080, 2560 x 1440, 3840 x 2160 and
//!   7680 x 4320 that `Query` accepts (our own ladder). 4:4:4 is not offered in this wave.
//!   A query counts as accepted when it answers no error and keeps the codec and the format.

use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, EncoderBackend, FullChroma, NativeRuntime};
use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::units::{Bitrate, FrameRate, FrameSize};
use bsp_sdk::vpl::library::{Api, VplLibrary};
use bsp_sdk::vpl::status::named;
use bsp_sdk::vpl::vpl_sys::{
    InitializationParam, MFX_ACCEL_MODE_VIA_D3D11, MFX_ERR_NONE, MFX_HANDLE_D3D11_DEVICE, RoiRect,
    Session, Status, Version,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::core::Interface;

use super::params::Params;
use crate::config::{DEFAULT_QUEUE_DEPTH, EncoderConfig, InputFormat};
use crate::error::EncodeError;

/// The size of every capability query (module doc).
const PROBE: FrameSize = FrameSize::new(1280, 720);
/// The sizes the largest size is found among, largest last (module doc; our own ladder).
const LADDER: [FrameSize; 4] = [
    FrameSize::new(1920, 1080),
    FrameSize::new(2560, 1440),
    FrameSize::new(3840, 2160),
    FrameSize::new(7680, 4320),
];
/// The regions a query asks for (module doc).
const ASKED_REGIONS: usize = 256;

/// An initialised oneVPL session on our device, closed on drop, and the library it came from.
pub(super) struct Runtime {
    session: Session,
    pub(super) version: Version,
    library: VplLibrary,
}

impl Runtime {
    /// Opens a session on `device`, the adapter with DXGI index `index` (module doc, Session).
    pub(super) fn start(
        library: VplLibrary,
        device: &ID3D11Device,
        index: u32,
    ) -> Result<Self, EncodeError> {
        let param = InitializationParam {
            acceleration_mode: MFX_ACCEL_MODE_VIA_D3D11,
            reserved: [0; 3],
            num_ext_param: 0,
            ext_param: std::ptr::null_mut(),
            vendor_impl_id: index,
            reserved2: [0; 3],
        };
        let mut session: Session = std::ptr::null_mut();
        // SAFETY: the parameter is a plain value and the out pointer a valid local.
        let status = unsafe { (library.api.initialize)(param, &raw mut session) };
        if status != MFX_ERR_NONE || session.is_null() {
            return Err(EncodeError::DriverTooOld {
                backend: EncoderBackend::Vpl,
                detail: format!(
                    "the Intel driver's oneVPL runtime did not start ({})",
                    named(status)
                ),
            });
        }
        let mut runtime = Self { session, version: Version::default(), library };
        let mut version = Version::default();
        // SAFETY: a live session and a valid out pointer.
        let status = unsafe { (runtime.api().query_version)(runtime.session, &raw mut version) };
        if status == MFX_ERR_NONE {
            runtime.version = version;
        }
        // SAFETY: a live session and our live device; the runtime adds its own reference.
        let status = unsafe {
            (runtime.api().set_handle)(runtime.session, MFX_HANDLE_D3D11_DEVICE, device.as_raw())
        };
        check(status, "MFXVideoCORE_SetHandle", "the D3D11 device")?;
        Ok(runtime)
    }

    pub(super) fn api(&self) -> &Api {
        &self.library.api
    }

    pub(super) fn session(&self) -> Session {
        self.session
    }

    /// Whether the encoder takes `config`, asked with `regions` regions when that is above zero
    /// (module doc, the last sentence), and how many regions the answer names.
    pub(super) fn accepts(&self, config: &EncoderConfig, regions: usize) -> (bool, usize) {
        let mut asked = Params::of(config);
        let mut answer = Params::of(config);
        if regions > 0 {
            asked.with_regions(&probe_regions(), regions);
            answer.with_regions(&[], 0);
        }
        // SAFETY: a live session; both parameter sets and their buffers are boxed and live.
        let status = unsafe {
            (self.api().query)(self.session, &raw mut asked.video, &raw mut answer.video)
        };
        let kept = answer.video.mfx.codec_id == asked.video.mfx.codec_id
            && answer.video.mfx.frame_info.fourcc == asked.video.mfx.frame_info.fourcc;
        (status >= MFX_ERR_NONE && kept, usize::from(answer.roi.num_roi))
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: the session was initialised and is closed only here; it closes its encoder.
        let status = unsafe { (self.library.api.close)(self.session) };
        if status != MFX_ERR_NONE {
            tracing::warn!("MFXClose failed: {}", named(status));
        }
    }
}

/// What one codec's encoder takes (module doc, Capability query).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Capabilities {
    pub(super) support: CodecSupport,
    pub(super) max_size: FrameSize,
    /// The most regions a frame carries; 0 when the codec takes none.
    pub(super) regions: usize,
}

/// The rectangles the region query asks with (module doc): 16 x 16 blocks in rows across
/// [`PROBE`], one QP step sharper.
fn probe_regions() -> [RoiRect; ASKED_REGIONS] {
    let across = PROBE.width / 16;
    std::array::from_fn(|index| {
        let index = u32::try_from(index).unwrap_or(0);
        let (left, top) = (index % across * 16, index / across * 16);
        RoiRect { left, top, right: left + 16, bottom: top + 16, delta_qp: -1, reserved2: [0; 7] }
    })
}

/// The configuration a capability query asks with.
fn probe_config(codec: VideoCodec, size: FrameSize) -> EncoderConfig {
    EncoderConfig {
        codec,
        width: size.width,
        height: size.height,
        frame_rate: FrameRate::fps(60),
        rate_control: RateControl::Bitrate(Bitrate::from_bps(20_000_000)),
        format: InputFormat::Nv12,
        queue_depth: DEFAULT_QUEUE_DEPTH,
        regions: SharpRegions::NONE,
        level: None,
        backend: EncoderBackend::Vpl,
    }
}

/// What `codec`'s encoder takes on `runtime` (module doc).
pub(super) fn capabilities(runtime: &Runtime, codec: VideoCodec) -> Capabilities {
    let accepts = |config: EncoderConfig| runtime.accepts(&config, 0).0;
    let none =
        Capabilities { support: CodecSupport::No, max_size: FrameSize::new(0, 0), regions: 0 };
    if !accepts(probe_config(codec, PROBE)) {
        return none;
    }
    let ten_bit = codec != VideoCodec::H264
        && accepts(EncoderConfig { format: InputFormat::P010, ..probe_config(codec, PROBE) });
    let max_size =
        LADDER.into_iter().rev().find(|&size| accepts(probe_config(codec, size))).unwrap_or(PROBE);
    let regions = match codec {
        VideoCodec::Av1 => 0,
        VideoCodec::Hevc | VideoCodec::H264 => {
            match runtime.accepts(&probe_config(codec, PROBE), ASKED_REGIONS) {
                (true, count) => count,
                (false, _) => 0,
            }
        }
    };
    let support = if ten_bit { CodecSupport::TenBit } else { CodecSupport::EightBit };
    Capabilities { support, max_size, regions }
}

/// The codecs the Intel GPU of `device` encodes through oneVPL (module doc): one session, one
/// query set per codec. `index` is the adapter's DXGI index, `device_id` its PCI device id.
pub(in crate::platform) fn support(
    device: &ID3D11Device,
    index: u32,
    device_id: u32,
) -> Result<EncodeSupport, EncodeError> {
    let library =
        VplLibrary::load(device_id).map_err(|e| EncodeError::runtime(EncoderBackend::Vpl, e))?;
    let runtime = Runtime::start(library, device, index)?;
    Ok(support_on(&runtime))
}

/// [`support`] on a started runtime.
pub(super) fn support_on(runtime: &Runtime) -> EncodeSupport {
    let mut answer = EncodeSupport {
        backend: EncoderBackend::Vpl,
        native: NativeRuntime::Used,
        full_chroma: FullChroma::default(),
        regions: false,
        ..EncodeSupport::default()
    };
    for codec in EncodeSupport::PREFERENCE {
        let caps = capabilities(runtime, codec);
        tracing::info!(
            "oneVPL {}.{} {}: {:?}, up to {}x{}, regions {}",
            runtime.version.major,
            runtime.version.minor,
            codec.label(),
            caps.support,
            caps.max_size.width,
            caps.max_size.height,
            caps.regions
        );
        match codec {
            VideoCodec::Av1 => answer.av1 = caps.support,
            VideoCodec::Hevc => answer.hevc = caps.support,
            VideoCodec::H264 => answer.h264 = caps.support,
        }
        answer.regions |= caps.support != CodecSupport::No && caps.regions > 0;
    }
    answer
}

/// A failed runtime call as an error: `call` failed with `status` while working on `what`.
pub(super) fn failed(call: &'static str, status: Status, what: &str) -> EncodeError {
    EncodeError::Backend {
        backend: EncoderBackend::Vpl,
        call,
        status: named(status),
        detail: format!("oneVPL failed on {what}"),
    }
}

/// `Ok` for a status without an error (warnings included), else [`failed`].
pub(super) fn check(status: Status, call: &'static str, what: &str) -> Result<(), EncodeError> {
    if status >= MFX_ERR_NONE { Ok(()) } else { Err(failed(call, status, what)) }
}
