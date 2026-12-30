//! The open of a stream on AMF's decoder and the component that decodes it (`super` module doc).
//!
//! - **The open** ([`choose`]) asks in order: the runtime loads (bsp-sdk's loader), a D3D11
//!   device on the adapter the process decodes on, a context on it, the codec's decoder
//!   component and its caps; then the caps take the stream ([`Caps::refusal`]) and the component
//!   is set up and initialised. Each step goes through [`Probe`], so the tests drive every no
//!   without a GPU; the first no ends the open, logged, as its `DecodeError`.
//! - **The setup**: each frame keeps its own sample's pts (`AMF_TS_DECODE`), the output is meant
//!   for the CPU (`SurfaceCpu`), and the reorder mode is the stream's ([`Mode`]). The pts and the
//!   reorder mode are required; `SurfaceCpu` is a hint (`VideoDecoderUVD.h`) that runtimes before
//!   AMF 1.4.30 do not know, so their `AMF_NOT_FOUND` for it is passed over: the frame
//!   is moved to host memory all the same.
//! - **A frame** is moved to host memory (`Convert(AMF_MEMORY_HOST)`) and copied into planes
//!   (`super::picture`) as it is taken, and its surface goes back to the decoder at once.

use bsp_gpu::{Adapter, AdapterChoice, GpuDevice};
use bsp_media::codec::av1::Chroma;
use bsp_media::{Frame, VideoConfig};
use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, FullChroma};
use bsp_model::time::{Clock, QpcClock, Timestamp};
use bsp_sdk::RuntimeError;
use bsp_sdk::amf::amf_sys::{
    AMF_CODEC_NOT_SUPPORTED, AMF_EOF, AMF_NOT_SUPPORTED, AMF_OK, AMF_REPEAT, AMF_SURFACE_NV12,
    AMF_SURFACE_P010, AmfResult, AmfVariant,
};
use bsp_sdk::amf::library::AmfLibrary;
use bsp_sdk::amf::status::named;
use windows::core::PCWSTR;

use super::objects::{DecodeComponent, DecodeContext, Input, Picture};
use super::picture::{Shape, host_picture};
use super::session::{Engine, Pause, Polled};
use super::sys::{
    AMF_ACCEL_HARDWARE, AMF_DECODER_NOT_PRESENT, AMF_INVALID_RESOLUTION, AMF_NOT_FOUND,
    AMF_SURFACE_AYUV, AMF_SURFACE_FORMAT_NOT_SUPPORTED, AMF_SURFACE_Y410, AMF_TIMESTAMP_MODE,
    AMF_TS_DECODE, AMF_VIDEO_DECODER_HW_AV1, AMF_VIDEO_DECODER_HW_H265_HEVC,
    AMF_VIDEO_DECODER_MODE_LOW_LATENCY, AMF_VIDEO_DECODER_MODE_REGULAR,
    AMF_VIDEO_DECODER_REORDER_MODE, AMF_VIDEO_DECODER_SURFACE_CPU, AMF_VIDEO_DECODER_UVD_H264_AVC,
};
use super::{Caps, failed};
use crate::error::{DecodeError, Refusal, RuntimeState};
use crate::gpu::Gpu;
use crate::platform::nvdec::Stream;

/// How long the decoder holds frames back (`AMF_VIDEO_DECODER_REORDER_MODE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Out at once: a stream that never shows a frame before an earlier-decoded one. AV1 shows
    /// its frames in decode order (a later frame is shown by a frame header of its own).
    LowLatency,
    /// Held as the stream's parameter sets ask: HEVC and H.264 may reorder (B-frames), and the
    /// configuration does not say whether a track does, so every one is decoded so. Measured on
    /// a Radeon iGPU: an NVENC fixture without B-frames comes out 5 sends late in HEVC, 3
    /// in H.264, the rest at the drain; AV1 holds none, and decoded no faster in this mode.
    Regular,
}

impl Mode {
    pub(super) const fn of(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::Av1 => Self::LowLatency,
            VideoCodec::Hevc | VideoCodec::H264 => Self::Regular,
        }
    }

    const fn value(self) -> i64 {
        match self {
            Self::LowLatency => AMF_VIDEO_DECODER_MODE_LOW_LATENCY,
            Self::Regular => AMF_VIDEO_DECODER_MODE_REGULAR,
        }
    }
}

/// The decoder component of `codec` (`VideoDecoderUVD.h`).
const fn component_id(codec: VideoCodec) -> PCWSTR {
    match codec {
        VideoCodec::Av1 => AMF_VIDEO_DECODER_HW_AV1,
        VideoCodec::Hevc => AMF_VIDEO_DECODER_HW_H265_HEVC,
        VideoCodec::H264 => AMF_VIDEO_DECODER_UVD_H264_AVC,
    }
}

/// The surface format a stream decodes into; a 4:4:4 stream asks for a 4:4:4 one.
pub(super) const fn output_format(stream: &Stream) -> i32 {
    match (stream.full_chroma, stream.bit_depth > 8) {
        (false, false) => AMF_SURFACE_NV12,
        (false, true) => AMF_SURFACE_P010,
        (true, false) => AMF_SURFACE_AYUV,
        (true, true) => AMF_SURFACE_Y410,
    }
}

/// A step of the open that did not work out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// Ends the open as it is.
    Error(DecodeError),
    /// A runtime call answered `status`: a refusal or a failure, by the status.
    Call(&'static str, AmfResult),
}

/// What the open asks of the GPU (module doc, The open).
pub(super) trait Probe {
    type Engine;
    /// Loads the runtime, makes the device, the context and the codec's component, and reads its
    /// caps.
    fn caps(&mut self, stream: &Stream) -> Result<Caps, Stop>;
    /// Sets the component up for `stream` and initialises it.
    fn init(&mut self, stream: &Stream, mode: Mode) -> Result<Self::Engine, Stop>;
}

/// The decoder of `stream` from `probe`, or why the GPU does not decode it (module doc).
pub(super) fn choose<P: Probe>(probe: &mut P, stream: &Stream) -> Result<P::Engine, DecodeError> {
    let caps = probe.caps(stream).map_err(|stop| stopped(stop, stream, "did not answer"))?;
    if let Some(why) = caps.refusal(stream, output_format(stream)) {
        tracing::info!(?why, ?stream, ?caps, "decode: AMF does not take the video");
        return Err(refused(stream, why));
    }
    let mode = Mode::of(stream.codec);
    let engine = probe.init(stream, mode).map_err(|stop| stopped(stop, stream, "did not open"))?;
    tracing::info!(?stream, ?mode, ?caps, "decode: AMF decodes the video");
    Ok(engine)
}

fn refused(stream: &Stream, why: Refusal) -> DecodeError {
    let Stream { codec, full_chroma, bit_depth, .. } = *stream;
    DecodeError::Refused { codec, full_chroma, bit_depth, why }
}

/// A stop of the open as its error: a status that says the decoder does not take the stream is
/// a refusal, any other a failure.
fn stopped(stop: Stop, stream: &Stream, what: &str) -> DecodeError {
    let error = match stop {
        Stop::Error(error) => error,
        Stop::Call(_, AMF_INVALID_RESOLUTION) => refused(stream, Refusal::Size),
        Stop::Call(
            _,
            AMF_NOT_SUPPORTED
            | AMF_CODEC_NOT_SUPPORTED
            | AMF_DECODER_NOT_PRESENT
            | AMF_SURFACE_FORMAT_NOT_SUPPORTED,
        ) => refused(stream, Caps::beyond(stream)),
        Stop::Call(call, status) => failed(call, status),
    };
    match stop {
        Stop::Call(call, status) => {
            tracing::warn!(call, status = %named(status), %error, ?stream, "decode: AMF {what}");
        }
        Stop::Error(_) => tracing::warn!(%error, ?stream, "decode: AMF {what}"),
    }
    error
}

/// A runtime that did not load as the seam's state.
fn runtime_error(error: &RuntimeError) -> DecodeError {
    DecodeError::Runtime(match error {
        RuntimeError::Missing { .. } | RuntimeError::Win32 { .. } => RuntimeState::Missing,
        RuntimeError::EntryPointMissing { name } => RuntimeState::TooOld(name),
        RuntimeError::TooOld { .. } => RuntimeState::TooOld("AMF 1.5.3 (AMFInit)"),
        RuntimeError::Call { status, .. } => RuntimeState::Init(status.code),
    })
}

/// The stream of `config` as the open asks for it.
pub(super) fn stream_of(config: &VideoConfig) -> Stream {
    let info = config.info();
    Stream {
        codec: config.codec(),
        width: info.width,
        height: info.height,
        bit_depth: info.bit_depth,
        full_chroma: matches!(info.chroma, Chroma::Yuv444),
    }
}

/// The runtime, a device on the adapter and a context on it: what every component needs.
struct Base {
    context: DecodeContext,
    _device: GpuDevice,
    library: AmfLibrary,
}

impl Base {
    fn on(gpu: &Gpu) -> Result<Self, Stop> {
        let library = AmfLibrary::load().map_err(|error| {
            tracing::warn!(%error, "decode: AMF's runtime did not load");
            Stop::Error(runtime_error(&error))
        })?;
        let adapter = Adapter::find(AdapterChoice::Luid(gpu.luid())).map_err(|error| {
            tracing::warn!(%error, gpu = gpu.name(), "decode: the adapter went away");
            Stop::Error(DecodeError::NoAdapter)
        })?;
        let device = GpuDevice::on(&adapter).map_err(|error| {
            tracing::warn!(%error, gpu = gpu.name(), "decode: no D3D11 device for AMF");
            Stop::Error(failed("D3D11CreateDevice", 0))
        })?;
        let context = DecodeContext::on(&library, device.device())
            .map_err(|(call, status)| Stop::Call(call, status))?;
        tracing::debug!(version = %library.version, gpu = gpu.name(), "decode: AMF context");
        Ok(Self { context, _device: device, library })
    }

    fn component(&self, codec: VideoCodec) -> Result<DecodeComponent, Stop> {
        self.context
            .component(&self.library, component_id(codec))
            .map_err(|status| Stop::Call("AMFFactory::CreateComponent", status))
    }
}

/// The caps of `component` (module doc of `super`, Caps).
fn caps_of(component: &DecodeComponent) -> Result<Caps, Stop> {
    let caps = component.caps().map_err(|status| Stop::Call("AMFComponent::GetCaps", status))?;
    let input = caps.input().map_err(|status| Stop::Call("AMFCaps::GetInputCaps", status))?;
    let output = caps.output().map_err(|status| Stop::Call("AMFCaps::GetOutputCaps", status))?;
    let (width, height) = input.sizes();
    Ok(Caps {
        hardware: caps.acceleration() == AMF_ACCEL_HARDWARE,
        width,
        height,
        outputs: output.formats(),
    })
}

/// The real GPU behind the open (module doc).
struct Real<'a> {
    gpu: &'a Gpu,
    made: Option<(DecodeComponent, Base)>,
}

impl Probe for Real<'_> {
    type Engine = Runtime;

    fn caps(&mut self, stream: &Stream) -> Result<Caps, Stop> {
        let base = Base::on(self.gpu)?;
        let component = base.component(stream.codec)?;
        let caps = caps_of(&component)?;
        self.made = Some((component, base));
        Ok(caps)
    }

    fn init(&mut self, stream: &Stream, mode: Mode) -> Result<Runtime, Stop> {
        let (component, base) =
            self.made.take().ok_or(Stop::Error(failed("AMFComponent::Init", AMF_NOT_SUPPORTED)))?;
        let set = |name, value, call| component.set(name, value).map_err(|s| Stop::Call(call, s));
        set(AMF_TIMESTAMP_MODE, AmfVariant::int(AMF_TS_DECODE), "TimestampMode")?;
        set(AMF_VIDEO_DECODER_REORDER_MODE, AmfVariant::int(mode.value()), "ReorderMode")?;
        hint(
            component.set(AMF_VIDEO_DECODER_SURFACE_CPU, AmfVariant::boolean(true)),
            "SurfaceCpu",
        )?;
        let size = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        let status = component.init(output_format(stream), size(stream.width), size(stream.height));
        if status != AMF_OK {
            return Err(Stop::Call("AMFComponent::Init", status));
        }
        let shape = Shape {
            width: usize::try_from(stream.width).unwrap_or(0),
            height: usize::try_from(stream.height).unwrap_or(0),
            bit_depth: stream.bit_depth,
        };
        Ok(Runtime { component, last: None, shape, base })
    }
}

/// The answer to setting a hint (module doc, The setup): a runtime that does not know the
/// property (`AMF_NOT_FOUND`, AMF before 1.4.30 for `SurfaceCpu`) decodes without it; any other
/// refusal stops the open.
fn hint(set: Result<(), AmfResult>, call: &'static str) -> Result<(), Stop> {
    match set {
        Ok(()) => Ok(()),
        Err(AMF_NOT_FOUND) => {
            tracing::debug!(call, "decode: AMF does not know the hint; decoding without it");
            Ok(())
        }
        Err(status) => Err(Stop::Call(call, status)),
    }
}

/// The open of `config`'s stream on `gpu` (module doc).
pub(super) fn open(gpu: &Gpu, config: &VideoConfig) -> Result<(Runtime, VideoCodec), DecodeError> {
    let stream = stream_of(config);
    let runtime = choose(&mut Real { gpu, made: None }, &stream)?;
    Ok((runtime, stream.codec))
}

/// One initialised decoder component (module doc). Its fields drop in order: the component
/// before the buffer it may hold, the context, the device and last the runtime.
pub(crate) struct Runtime {
    component: DecodeComponent,
    /// The buffer of the last submit, which an `AMF_REPEAT` asks to go on with.
    last: Option<Input>,
    shape: Shape,
    base: Base,
}

// SAFETY: the AMF objects are used by one thread at a time (the session's owner); AMF's
// components and contexts are free-threaded (the decode guide, 2.3: output "can be done either
// from the same thread or from another thread"), and the D3D11 device is multithread-protected
// (`GpuDevice::on`).
#[expect(unsafe_code, reason = "the AMF objects' raw pointers move with their one owner")]
unsafe impl Send for Runtime {}

impl Engine for Runtime {
    type Picture = Picture;

    fn submit(&mut self, input: Option<(&[u8], i64)>) -> Result<AmfResult, DecodeError> {
        if let Some((bytes, pts)) = input {
            let buffer = self
                .base
                .context
                .input(bytes, pts)
                .map_err(|status| failed("AMFContext::AllocBuffer", status))?;
            let status = self.component.submit(Some(&buffer));
            self.last = Some(buffer);
            return Ok(status);
        }
        Ok(self.component.submit(None))
    }

    fn query(&mut self) -> Result<Polled<Self::Picture>, DecodeError> {
        let (status, output) = self.component.query();
        let output = match answer(status, output)? {
            Polled::Frame(output) => output,
            Polled::NotYet => return Ok(Polled::NotYet),
            Polled::End => return Ok(Polled::End),
        };
        let picture = output.picture().map_err(|s| failed("AMFData::QueryInterface", s))?;
        Ok(Polled::Frame(picture))
    }

    fn pts(picture: &Self::Picture) -> i64 {
        picture.pts()
    }

    fn read(&mut self, picture: Self::Picture) -> Result<Frame, DecodeError> {
        picture.to_host().map_err(|s| failed("AMFSurface::Convert", s))?;
        let planes = picture.planes();
        let host =
            planes.as_deref().and_then(|planes| host_picture(planes, self.shape, picture.pts()));
        let Some(frame) = host.and_then(crate::host::HostPicture::into_frame) else {
            tracing::warn!(
                format = picture.format(),
                memory = picture.memory(),
                shape = ?self.shape,
                "decode: AMF's picture does not hold the stream's planes"
            );
            return Err(failed("the picture's planes", 0));
        };
        Ok(frame)
    }

    fn drain(&mut self) -> AmfResult {
        self.component.drain()
    }

    fn now(&self) -> Timestamp {
        QpcClock.now()
    }

    fn pause(&mut self, pause: Pause) {
        match pause {
            Pause::Yield => std::thread::yield_now(),
            Pause::Sleep => {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "AMF's decoder has no blocking query; the session's wait polls it \
                              (module `session`, Waiting)"
                )]
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    fn flush(&mut self) -> AmfResult {
        self.last = None;
        self.component.flush()
    }
}

/// What a `QueryOutput` answer means: a frame comes with `AMF_OK`, and while draining with
/// `AMF_REPEAT` ("more to come"); either status without one is nothing yet; `AMF_EOF` ends the
/// drain (measured on a Radeon iGPU).
fn answer<T>(status: AmfResult, output: Option<T>) -> Result<Polled<T>, DecodeError> {
    match (status, output) {
        (AMF_OK | AMF_REPEAT, Some(output)) => Ok(Polled::Frame(output)),
        (AMF_OK | AMF_REPEAT, None) => Ok(Polled::NotYet),
        (AMF_EOF, _) => Ok(Polled::End),
        (status, _) => Err(failed("AMFComponent::QueryOutput", status)),
    }
}

/// What AMF's decoder on `gpu` plays in 4:4:4, per codec: a codec's component that runs
/// on the video engine and lists a 4:4:4 output format at 8 (`AYUV`) and 10 bits (`Y410`).
pub(super) fn full_chroma(gpu: &Gpu) -> Result<(String, FullChroma), DecodeError> {
    let base = Base::on(gpu).map_err(|stop| match stop {
        Stop::Error(error) => error,
        Stop::Call(call, status) => failed(call, status),
    })?;
    let of = |codec: VideoCodec| {
        let Ok(caps) = base.component(codec).and_then(|component| caps_of(&component)) else {
            return CodecSupport::No;
        };
        tracing::info!(?codec, ?caps, "decode: AMF's caps");
        let plays = |format| caps.hardware && caps.outputs.contains(&format);
        match (plays(AMF_SURFACE_AYUV), plays(AMF_SURFACE_Y410)) {
            (false, _) => CodecSupport::No,
            (true, false) => CodecSupport::EightBit,
            (true, true) => CodecSupport::TenBit,
        }
    };
    let [av1, hevc, h264] = EncodeSupport::PREFERENCE;
    Ok((gpu.name().to_owned(), FullChroma { av1: of(av1), hevc: of(hevc), h264: of(h264) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::Backend;

    const STREAM: Stream = Stream {
        codec: VideoCodec::Hevc,
        width: 2560,
        height: 1440,
        bit_depth: 8,
        full_chroma: false,
    };
    const CAPS: Caps =
        Caps { hardware: true, width: [64, 8192], height: [64, 4352], outputs: Vec::new() };

    fn caps() -> Caps {
        Caps { outputs: vec![AMF_SURFACE_NV12, AMF_SURFACE_P010], ..CAPS }
    }

    /// A GPU that answers as told and counts the components it initialised.
    struct Fake {
        caps: Result<Caps, Stop>,
        init: Result<(), Stop>,
        modes: Vec<Mode>,
    }

    impl Probe for Fake {
        type Engine = ();

        fn caps(&mut self, _stream: &Stream) -> Result<Caps, Stop> {
            self.caps.clone()
        }

        fn init(&mut self, _stream: &Stream, mode: Mode) -> Result<(), Stop> {
            self.modes.push(mode);
            self.init
        }
    }

    fn choice(
        stream: &Stream,
        caps: Result<Caps, Stop>,
        init: Result<(), Stop>,
    ) -> (Result<(), DecodeError>, Vec<Mode>) {
        let mut fake = Fake { caps, init, modes: Vec::new() };
        (choose(&mut fake, stream), fake.modes)
    }

    #[test]
    fn caps_and_component_statuses_that_refuse_the_stream_name_what_the_card_lacks() {
        let refused = |stream: &Stream, why| Err(refused(stream, why));
        let ten = Stream { bit_depth: 10, ..STREAM };
        let full = Stream { full_chroma: true, ..STREAM };
        let large = Stream { width: 8192, height: 8192, ..STREAM };
        let only_nv12 = Ok(Caps { outputs: vec![AMF_SURFACE_NV12], ..CAPS });
        let software = Ok(Caps { hardware: false, ..caps() });
        let cases = [
            (&ten, only_nv12, refused(&ten, Refusal::BitDepth)),
            (&full, Ok(caps()), refused(&full, Refusal::FullChroma)),
            (&large, Ok(caps()), refused(&large, Refusal::Size)),
            (&STREAM, software, refused(&STREAM, Refusal::Codec)),
            (
                &STREAM,
                Err(Stop::Call("AMFFactory::CreateComponent", AMF_NOT_SUPPORTED)),
                refused(&STREAM, Refusal::Codec),
            ),
            (
                &ten,
                Err(Stop::Call("AMFFactory::CreateComponent", AMF_DECODER_NOT_PRESENT)),
                refused(&ten, Refusal::BitDepth),
            ),
            (
                &STREAM,
                Err(Stop::Call("AMFComponent::GetCaps", 1)),
                Err(failed("AMFComponent::GetCaps", 1)),
            ),
        ];
        for (stream, caps, expected) in cases {
            assert_eq!(choice(stream, caps, Ok(())), (expected, vec![]), "{stream:?}");
        }
    }

    #[test]
    fn a_refused_init_is_a_refusal_and_a_failed_one_a_failure() {
        let init = |status| Err(Stop::Call("AMFComponent::Init", status));
        let size = choice(&STREAM, Ok(caps()), init(AMF_INVALID_RESOLUTION));
        assert_eq!(size.0, Err(refused(&STREAM, Refusal::Size)));
        let codec = choice(&STREAM, Ok(caps()), init(AMF_CODEC_NOT_SUPPORTED));
        assert_eq!(codec.0, Err(refused(&STREAM, Refusal::Codec)));
        let fail = choice(&STREAM, Ok(caps()), init(1));
        assert_eq!(
            fail.0,
            Err(DecodeError::Failed { backend: Backend::Amf, call: "AMFComponent::Init", code: 1 })
        );
    }

    /// Regression: AMF before 1.4.30 answers `AMF_NOT_FOUND` for
    /// `SurfaceCpu`, which failed every decode open on an older driver.
    #[test]
    fn an_unknown_surface_cpu_hint_is_passed_over_and_other_refusals_stop_the_open() {
        assert_eq!(hint(Ok(()), "SurfaceCpu"), Ok(()));
        assert_eq!(hint(Err(AMF_NOT_FOUND), "SurfaceCpu"), Ok(()));
        let refused = hint(Err(AMF_NOT_SUPPORTED), "SurfaceCpu");
        assert_eq!(refused, Err(Stop::Call("SurfaceCpu", AMF_NOT_SUPPORTED)));
    }

    #[test]
    fn a_frame_that_comes_with_amf_repeat_while_draining_is_kept() {
        // Regression: the drain's frames came with AMF_REPEAT and were dropped (HEVC lost four).
        let kind = |status, output: Option<u8>| match answer(status, output) {
            Ok(Polled::Frame(_)) => "frame",
            Ok(Polled::NotYet) => "not yet",
            Ok(Polled::End) => "end",
            Err(_) => "failed",
        };
        assert_eq!(kind(AMF_REPEAT, Some(1)), "frame");
        assert_eq!(kind(AMF_OK, Some(1)), "frame");
        assert_eq!(kind(AMF_REPEAT, None), "not yet");
        assert_eq!(kind(AMF_OK, None), "not yet");
        assert_eq!(kind(AMF_EOF, None), "end");
        assert_eq!(answer(1, Some(1)).err(), Some(failed("AMFComponent::QueryOutput", 1)));
    }

    #[test]
    fn av1_decodes_without_holding_frames_and_hevc_and_h264_as_their_stream_reorders() {
        let av1 = Stream { codec: VideoCodec::Av1, ..STREAM };
        assert_eq!(choice(&av1, Ok(caps()), Ok(())), (Ok(()), vec![Mode::LowLatency]));
        for codec in [VideoCodec::Hevc, VideoCodec::H264] {
            let stream = Stream { codec, ..STREAM };
            assert_eq!(choice(&stream, Ok(caps()), Ok(())), (Ok(()), vec![Mode::Regular]));
        }
    }
}
