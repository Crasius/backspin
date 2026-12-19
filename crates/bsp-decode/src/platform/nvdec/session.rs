//! NVDEC behind the decode seam: the open of a stream on the adapter's CUDA device, each no as
//! its `DecodeError`, and the session the seam's `Decoder` drives.
//!
//! - **The open** ([`choose`]) asks in order: the driver loads, the decoder's caps take the
//!   stream, the decoder is made. Each step goes through the [`Probe`] seam, so the tests drive
//!   every no without a GPU; the first no ends the open, logged, with its refusal.
//! - **The device** of an adapter is named once per LUID ([`device`]) and kept: the open of the
//!   next stream asks DXGI and CUDA nothing again.
//! - **One sample per send.** NVDEC's parser reads HEVC and H.264 as an Annex B byte stream, so
//!   the send turns the sample into one in place (`bsp_media::codec::nal`). A sample's frame is
//!   out when its send returns (no display delay), so the drain only empties what the sends left.

use std::sync::{Mutex, PoisonError};

use bsp_gpu::{Adapter, AdapterChoice};
use bsp_media::VideoConfig;
use bsp_media::codec::av1::Chroma;
use bsp_media::codec::nal;
use bsp_model::clip::VideoCodec;
use bsp_model::control::{EncodeSupport, FullChroma};
use windows::core::Interface;

use super::context::{ContextError, device_of};
use super::cuda_sys::CuDevice;
use super::cuvid_sys::CUDA_VIDEO_CHROMA_FORMAT_444;
use super::{
    Caps, Context, CudaError, LoadError, NvDecoder, NvdecGpu, OpenError, Stream, cuvid_codec,
    decoder_caps, full_chroma_depths,
};
use crate::decoder::{Decoded, Session};
use crate::error::{DecodeError, RuntimeState};
use crate::gpu::{Backend, Gpu};

/// What the open asks of the GPU (module doc, The open).
pub(crate) trait Probe {
    type Decoder;
    /// Loads the driver and reads the decoder's caps for `stream`.
    fn caps(&mut self, stream: &Stream) -> Result<Caps, OpenError>;
    /// Makes the decoder; `config` holds the stream's decoder header.
    fn open(&mut self, stream: &Stream, config: &[u8]) -> Result<Self::Decoder, OpenError>;
}

/// [`NvdecGpu`] with the pool size of the stream.
struct Real {
    gpu: NvdecGpu,
    frames: usize,
}

impl Probe for Real {
    type Decoder = NvDecoder;

    fn caps(&mut self, stream: &Stream) -> Result<Caps, OpenError> {
        self.gpu.caps(stream)
    }

    fn open(&mut self, stream: &Stream, config: &[u8]) -> Result<NvDecoder, OpenError> {
        self.gpu.open(stream, config, self.frames)
    }
}

/// A failed CUDA or NVDEC call as the seam's error.
pub(crate) fn failed(error: CudaError) -> DecodeError {
    DecodeError::Failed { backend: Backend::Nvdec, call: error.call, code: i64::from(error.code) }
}

fn load_error(error: LoadError) -> DecodeError {
    DecodeError::Runtime(match error {
        LoadError::Missing(_) => RuntimeState::Missing,
        LoadError::EntryPoint(name) => RuntimeState::TooOld(name),
        LoadError::Init(code) => RuntimeState::Init(i64::from(code)),
    })
}

fn open_error(error: OpenError) -> DecodeError {
    match error {
        OpenError::Load(error) => load_error(error),
        OpenError::Cuda(error) => failed(error),
    }
}

/// The decoder of `stream` from `probe`, or why the GPU does not decode it (module doc).
pub(crate) fn choose<P: Probe>(
    probe: &mut P,
    stream: &Stream,
    config: &[u8],
) -> Result<P::Decoder, DecodeError> {
    let caps = probe.caps(stream).map_err(|error| {
        tracing::warn!(%error, ?stream, "decode: NVDEC did not answer for the video");
        open_error(error)
    })?;
    if let Some(why) = caps.refusal(stream) {
        tracing::info!(?why, ?stream, ?caps, "decode: NVDEC does not take the video");
        let Stream { codec, full_chroma, bit_depth, .. } = *stream;
        return Err(DecodeError::Refused { codec, full_chroma, bit_depth, why });
    }
    probe.open(stream, config).map_err(|error| {
        tracing::warn!(%error, ?stream, "decode: NVDEC failed to open the video");
        open_error(error)
    })
}

/// The adapter's CUDA device, by LUID; the last one is kept (module doc, The device).
fn device(gpu: &Gpu) -> Result<CuDevice, DecodeError> {
    static NAMED: Mutex<Option<(u64, CuDevice)>> = Mutex::new(None);
    let mut named = NAMED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((luid, device)) = *named
        && luid == gpu.luid()
    {
        return Ok(device);
    }
    let adapter = Adapter::find(AdapterChoice::Luid(gpu.luid())).map_err(|error| {
        tracing::warn!(%error, gpu = gpu.name(), "decode: the adapter went away");
        DecodeError::NoAdapter
    })?;
    let device = device_of(adapter.dxgi().as_raw()).map_err(|error| match error {
        ContextError::Load(error) => load_error(error),
        ContextError::Cuda(error) => failed(error),
    })?;
    tracing::info!(gpu = gpu.name(), device, "decode: NVDEC decodes on the adapter's CUDA device");
    *named = Some((gpu.luid(), device));
    Ok(device)
}

/// The stream of `config` as NVDEC asks for it.
fn stream_of(config: &VideoConfig) -> Stream {
    let info = config.info();
    Stream {
        codec: config.codec(),
        width: info.width,
        height: info.height,
        bit_depth: info.bit_depth,
        full_chroma: matches!(info.chroma, Chroma::Yuv444),
    }
}

/// One stream on NVDEC (module doc).
pub(crate) struct NvdecSession {
    decoder: NvDecoder,
    codec: VideoCodec,
}

impl NvdecSession {
    pub(crate) fn open(
        gpu: &Gpu,
        config: &VideoConfig,
        frames: usize,
    ) -> Result<Self, DecodeError> {
        let stream = stream_of(config);
        let mut real = Real { gpu: NvdecGpu::new(device(gpu)?), frames };
        let decoder = choose(&mut real, &stream, config.decoder_header())?;
        Ok(Self { decoder, codec: stream.codec })
    }
}

impl Session for NvdecSession {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError> {
        self.decoder.prime(header).map_err(failed)
    }

    fn send(&mut self, sample: &mut [u8], pts: i64) -> Result<(), DecodeError> {
        if self.codec != VideoCodec::Av1 {
            nal::to_annex_b(sample).map_err(|error| {
                tracing::warn!(%error, "decode: a sample's NAL lengths do not add up");
                DecodeError::Failed {
                    backend: Backend::Nvdec,
                    call: "the sample's NAL units",
                    code: 0,
                }
            })?;
        }
        self.decoder.send(sample, pts).map_err(failed)
    }

    fn receive(&mut self) -> Result<Option<Decoded>, DecodeError> {
        Ok(self.decoder.receive().map(|(pts, frame)| Decoded::Video { pts, frame }))
    }

    fn drain(&mut self) -> Result<Option<Decoded>, DecodeError> {
        self.receive()
    }

    fn flush(&mut self) -> Result<(), DecodeError> {
        self.decoder.flush().map_err(failed)
    }
}

/// What NVDEC on `gpu` plays in 4:4:4, per codec, and the device's name: `cuvidGetDecoderCaps`
/// for each codec at 8 and 10 bits. It retains the CUDA context for the questions and
/// lets it go like a closed stream does.
pub(crate) fn full_chroma(gpu: &Gpu) -> Result<(String, FullChroma), DecodeError> {
    let context = Context::retain(device(gpu)?).map_err(|error| match error {
        ContextError::Load(error) => load_error(error),
        ContextError::Cuda(error) => failed(error),
    })?;
    let of = |codec: VideoCodec| -> Result<_, DecodeError> {
        let caps = |bit_depth| {
            decoder_caps(&context, cuvid_codec(codec), CUDA_VIDEO_CHROMA_FORMAT_444, bit_depth)
                .map_err(open_error)
        };
        let (eight, ten) = (caps(8)?, caps(10)?);
        tracing::info!(?codec, ?eight, ?ten, "decode: NVDEC's 4:4:4 caps");
        Ok(full_chroma_depths(&eight, &ten))
    };
    let [av1, hevc, h264] = EncodeSupport::PREFERENCE;
    let support = FullChroma { av1: of(av1)?, hevc: of(hevc)?, h264: of(h264)? };
    Ok((context.name().map_err(failed)?, support))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Refusal;

    const STREAM: Stream = Stream {
        codec: VideoCodec::Hevc,
        width: 2560,
        height: 1440,
        bit_depth: 8,
        full_chroma: false,
    };
    const CAPS: Caps =
        Caps { supported: true, min: (48, 16), max: (8192, 8192), max_blocks: 262_144, formats: 1 };
    const CUDA: CudaError = CudaError { call: "cuvidCreateDecoder", code: 999 };

    /// A GPU that answers as told and counts the decoders it made.
    struct FakeGpu {
        caps: Result<Caps, OpenError>,
        open: Result<(), OpenError>,
        made: usize,
    }

    impl Probe for FakeGpu {
        type Decoder = ();

        fn caps(&mut self, _stream: &Stream) -> Result<Caps, OpenError> {
            self.caps
        }

        fn open(&mut self, _stream: &Stream, _config: &[u8]) -> Result<(), OpenError> {
            self.made += 1;
            self.open
        }
    }

    fn choice(
        stream: &Stream,
        caps: Result<Caps, OpenError>,
        open: Result<(), OpenError>,
    ) -> (Result<(), DecodeError>, usize) {
        let mut gpu = FakeGpu { caps, open, made: 0 };
        (choose(&mut gpu, stream, &[]), gpu.made)
    }

    #[test]
    fn a_driver_that_does_not_load_asks_for_a_driver_update_and_makes_no_decoder() {
        let cases = [
            (LoadError::Missing("nvcuvid.dll"), RuntimeState::Missing),
            (LoadError::EntryPoint("cuD3D11GetDevice"), RuntimeState::TooOld("cuD3D11GetDevice")),
            (LoadError::Init(100), RuntimeState::Init(100)),
        ];
        for (load, state) in cases {
            let refused = choice(&STREAM, Err(OpenError::Load(load)), Ok(()));
            assert_eq!(refused, (Err(DecodeError::Runtime(state)), 0));
            assert_eq!(
                DecodeError::Runtime(state).sentence(),
                "Update the graphics driver to play clips."
            );
        }
    }

    #[test]
    fn caps_that_refuse_the_stream_name_what_the_card_lacks_without_making_a_decoder() {
        let refused = |stream: &Stream, why| {
            let Stream { codec, full_chroma, bit_depth, .. } = *stream;
            Err(DecodeError::Refused { codec, full_chroma, bit_depth, why })
        };
        let av1 = Stream { codec: VideoCodec::Av1, ..STREAM };
        let unsupported = Ok(Caps { supported: false, ..CAPS });
        assert_eq!(choice(&av1, unsupported, Ok(())), (refused(&av1, Refusal::Codec), 0));
        let full = Stream { full_chroma: true, ..STREAM };
        assert_eq!(choice(&full, Ok(CAPS), Ok(())), (refused(&full, Refusal::FullChroma), 0));
        let small = Ok(Caps { max: (1920, 1080), ..CAPS });
        assert_eq!(choice(&STREAM, small, Ok(())), (refused(&STREAM, Refusal::Size), 0));
        let asked = CudaError { call: "cuvidGetDecoderCaps", code: 1 };
        let failed_caps = Err(OpenError::Cuda(asked));
        assert_eq!(choice(&STREAM, failed_caps, Ok(())), (Err(failed(asked)), 0));
    }

    #[test]
    fn a_decoder_that_fails_to_make_fails_the_open_and_one_that_is_made_decodes() {
        let made = choice(&STREAM, Ok(CAPS), Err(OpenError::Cuda(CUDA)));
        assert_eq!(made, (Err(failed(CUDA)), 1));
        assert_eq!(failed(CUDA).sentence(), "The graphics card's decoder failed.");
        assert_eq!(choice(&STREAM, Ok(CAPS), Ok(())), (Ok(()), 1));
    }
}
