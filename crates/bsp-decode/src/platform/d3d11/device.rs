//! Windows' decoder interface on one card (`ID3D11VideoDevice`, `ID3D11VideoContext`): which
//! profile takes a stream, the decoder with its array of pictures, and one picture handed to it.
//!
//! - **Asked, not assumed** ([`VideoDevice::offer`]): the card's list of profiles, the output format
//!   of the profile and a configuration that takes whole slices, at the clip's size. The first no
//!   is the refusal the user reads.
//! - **The pictures** are one array (`bsp_gpu::PictureArray`), a slot each (`crate::stream`), as every
//!   driver takes them. Windows gives a shader no view of it, so a frame that is used is copied on
//!   the card.
//! - **One picture** ([`VideoDecoder::decode`]) is one `DecoderBeginFrame`, one
//!   `SubmitDecoderBuffers` with all its buffers and one `DecoderEndFrame`. Nothing waits for the
//!   card and nothing is flushed: a later read of the slot is ordered behind the decode by the
//!   context.
#![expect(unsafe_code, reason = "Windows' decoder interface")]

use std::sync::Arc;

use bsp_gpu::{GpuDevice, PictureArray, PictureFormat, PictureLayout};
use bsp_model::clip::VideoCodec;
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
    D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, D3D11_TEX2D_VDOV,
    D3D11_VDOV_DIMENSION_TEXTURE2D, D3D11_VIDEO_DECODER_BUFFER_BITSTREAM,
    D3D11_VIDEO_DECODER_BUFFER_DESC, D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX,
    D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS, D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL,
    D3D11_VIDEO_DECODER_BUFFER_TYPE, D3D11_VIDEO_DECODER_CONFIG, D3D11_VIDEO_DECODER_DESC,
    D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC, D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC_0,
    ID3D11VideoContext, ID3D11VideoDecoder, ID3D11VideoDecoderOutputView, ID3D11VideoDevice,
};
use windows::core::{GUID, HRESULT, Interface};

use super::dxva::{Av1Tile, Plain, ShortSlice, bytes};
use crate::error::{DecodeError, Refusal};
use crate::gpu::Backend;
use crate::shape::Shape;
use crate::stream::{Matrices, Parameters, Picture};

/// The profiles of HEVC in 4:4:4 (`d3d11.h` of the Windows SDK 10.0.26100.0; the `windows` crate
/// does not hold them yet).
const HEVC_MAIN_444: GUID = GUID::from_u128(0x4008018f_f537_4b36_98cf_61af8a2c1a33);
const HEVC_MAIN10_444: GUID = GUID::from_u128(0x0dabeffa_4458_4602_bc03_0795659d617c);

/// A configuration whose slices come unencrypted (`DXVA_NoEncrypt` in `dxva.h`; the `windows` crate
/// holds it only with Media Foundation).
const NOT_ENCRYPTED: GUID = GUID::from_u128(0x1b81bed0_a0c7_11d3_b984_00c04f2e73c5);

/// The driver has no room for a picture yet (`winerror.h`; the `windows` crate does not hold it).
const E_PENDING: HRESULT = HRESULT(0x8000_000A_u32.cast_signed());
/// The bytes a slice's data ends at a multiple of (the DXVA specifications of H.264 and HEVC).
const CHUNK: usize = 128;
const START_CODE: [u8; 3] = [0, 0, 1];
/// How often a picture is offered again while the driver says it is busy (`E_PENDING`), a step of
/// the scheduler apart. Ours: the driver answers within a frame's decode.
const BUSY_TRIES: u32 = 10_000;

/// A failed call of the decoder interface as the seam's error.
pub(super) fn failed(call: &'static str, error: &windows::core::Error) -> DecodeError {
    DecodeError::Failed { backend: Backend::D3d11, call, code: i64::from(error.code().0) }
}

/// The profile and the picture format `shape` decodes with, if Windows names one.
fn profile_of(shape: &Shape) -> Option<(GUID, PictureFormat)> {
    let plain = if shape.bit_depth > 8 { PictureFormat::P010 } else { PictureFormat::Nv12 };
    Some(match (shape.codec, shape.full_chroma, shape.bit_depth) {
        (VideoCodec::Av1, false, 8 | 10) => (D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, plain),
        (VideoCodec::H264, false, 8) => (D3D11_DECODER_PROFILE_H264_VLD_NOFGT, plain),
        (VideoCodec::Hevc, false, 8) => (D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, plain),
        (VideoCodec::Hevc, false, 10) => (D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, plain),
        (VideoCodec::Hevc, true, 8) => (HEVC_MAIN_444, PictureFormat::Ayuv),
        (VideoCodec::Hevc, true, 10) => (HEVC_MAIN10_444, PictureFormat::Y410),
        _ => return None,
    })
}

/// The size a codec's pictures are stored in: whole blocks of the largest kind.
fn aligned(codec: VideoCodec, (width, height): (u32, u32)) -> FrameSize {
    let block = match codec {
        VideoCodec::H264 => 16,
        // As FFmpeg and Chromium: drivers want 128 also where the blocks are smaller.
        VideoCodec::Hevc | VideoCodec::Av1 => 128,
    };
    FrameSize::new(width.next_multiple_of(block), height.next_multiple_of(block))
}

/// The card's answer for a stream it decodes.
pub(super) struct Offer {
    desc: D3D11_VIDEO_DECODER_DESC,
    config: D3D11_VIDEO_DECODER_CONFIG,
    format: PictureFormat,
    stored: FrameSize,
}

/// The decoder interface of a device.
pub(super) struct VideoDevice<'a> {
    gpu: &'a Arc<GpuDevice>,
    video: ID3D11VideoDevice,
}

impl<'a> VideoDevice<'a> {
    pub(super) fn of(gpu: &'a Arc<GpuDevice>) -> Result<Self, DecodeError> {
        let video = gpu.device().cast().map_err(|e| failed("QueryInterface(VideoDevice)", &e))?;
        Ok(Self { gpu, video })
    }

    /// Whether the card lists `profile`.
    fn has(&self, profile: &GUID) -> bool {
        // SAFETY: a valid video device; the call only reads a count.
        let count = unsafe { self.video.GetVideoDecoderProfileCount() };
        (0..count).any(|at| {
            // SAFETY: `at` is below the count the device named.
            let listed = unsafe { self.video.GetVideoDecoderProfile(at) };
            listed.is_ok_and(|listed| listed == *profile)
        })
    }

    /// How the card decodes `shape`, whose pictures are `coded` large, or which part of it it does
    /// not take (module doc).
    pub(super) fn offer(&self, shape: &Shape, coded: (u32, u32)) -> Result<Offer, Refusal> {
        let part = if shape.full_chroma { Refusal::FullChroma } else { Refusal::BitDepth };
        let Some((profile, format)) = profile_of(shape) else { return Err(part) };
        if !self.has(&profile) {
            return Err(self.missing(shape));
        }
        // SAFETY: the profile is a valid local; the call only reads the device.
        let takes =
            unsafe { self.video.CheckVideoDecoderFormat(&raw const profile, format.dxgi()) };
        if !takes.is_ok_and(windows::core::BOOL::as_bool) {
            return Err(part);
        }
        let stored = aligned(shape.codec, coded);
        let desc = D3D11_VIDEO_DECODER_DESC {
            Guid: profile,
            SampleWidth: coded.0,
            SampleHeight: coded.1,
            OutputFormat: format.dxgi(),
        };
        let config = self.config(&desc, shape.codec).ok_or(Refusal::Size)?;
        Ok(Offer { desc, config, format, stored })
    }

    /// Which part of `shape` a card without its profile does not take: the plain one of the codec
    /// tells the codec from its depth and chroma.
    fn missing(&self, shape: &Shape) -> Refusal {
        let plain = Shape { full_chroma: false, bit_depth: 8, ..*shape };
        match profile_of(&plain) {
            Some((profile, _)) if self.has(&profile) && shape.full_chroma => Refusal::FullChroma,
            Some((profile, _)) if self.has(&profile) => Refusal::BitDepth,
            _ => Refusal::Codec,
        }
    }

    /// The configuration that takes the slices as they stand in the stream, unencrypted; `None`
    /// when the card has none at this size. A driver lists those for protected streams beside it.
    fn config(
        &self,
        desc: &D3D11_VIDEO_DECODER_DESC,
        codec: VideoCodec,
    ) -> Option<D3D11_VIDEO_DECODER_CONFIG> {
        // SAFETY: the desc is a valid reference; the call only reads the device.
        let count = unsafe { self.video.GetVideoDecoderConfigCount(desc) }.ok()?;
        // Short slices: 1, and for H.264 2 (its value 1 asks for the long form).
        let wanted = if codec == VideoCodec::H264 { 2 } else { 1 };
        (0..count).find_map(|at| {
            let mut config = D3D11_VIDEO_DECODER_CONFIG::default();
            // SAFETY: `at` is below the count; the out pointer is a valid local.
            unsafe { self.video.GetVideoDecoderConfig(desc, at, &raw mut config) }.ok()?;
            let is_plain = config.guidConfigBitstreamEncryption == NOT_ENCRYPTED;
            (is_plain && config.ConfigBitstreamRaw == wanted).then_some(config)
        })
    }

    /// The decoder of `offer` with `slots` pictures, or as many as the card asks for at least, of
    /// whose `shown` part `leases` may be out at once.
    pub(super) fn open(
        &self,
        offer: &Offer,
        shown: FrameSize,
        slots: u8,
        leases: usize,
    ) -> Result<VideoDecoder, DecodeError> {
        let Offer { desc, config, format, stored } = *offer;
        // SAFETY: the desc and the configuration are the device's own answers.
        let decoder = unsafe { self.video.CreateVideoDecoder(&raw const desc, &raw const config) }
            .map_err(|e| failed("CreateVideoDecoder", &e))?;
        let least = u8::try_from(config.ConfigMinRenderTargetBuffCount).unwrap_or(u8::MAX);
        let slots = slots.max(least);
        let layout = PictureLayout { format, stored, shown, slots, leases };
        let pictures = PictureArray::new(Arc::clone(self.gpu), layout).map_err(|error| {
            tracing::warn!(%error, "decode: no textures for the pictures");
            empty("the pictures' textures")
        })?;
        let views = (0..slots)
            .map(|slot| self.view(&pictures, desc.Guid, slot))
            .collect::<Result<_, _>>()?;
        let context =
            self.gpu.context().cast().map_err(|e| failed("QueryInterface(VideoContext)", &e))?;
        Ok(VideoDecoder { context, decoder, pictures, views })
    }

    fn view(
        &self,
        pictures: &PictureArray,
        profile: GUID,
        slot: u8,
    ) -> Result<ID3D11VideoDecoderOutputView, DecodeError> {
        let desc = D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC {
            DecodeProfile: profile,
            ViewDimension: D3D11_VDOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VDOV { ArraySlice: u32::from(slot) },
            },
        };
        let mut view = None;
        // SAFETY: a texture of this device with the decoder's binding; the desc names one of its
        // slices; the out pointer is a valid local.
        unsafe {
            self.video.CreateVideoDecoderOutputView(
                pictures.texture(),
                &raw const desc,
                Some(&raw mut view),
            )
        }
        .map_err(|e| failed("CreateVideoDecoderOutputView", &e))?;
        view.ok_or_else(|| empty("CreateVideoDecoderOutputView"))
    }
}

/// A call that succeeded without its object, which its contract rules out.
pub(super) fn empty(call: &'static str) -> DecodeError {
    DecodeError::Failed { backend: Backend::D3d11, call, code: 0 }
}

/// One decoder and its pictures (module doc).
pub(super) struct VideoDecoder {
    context: ID3D11VideoContext,
    decoder: ID3D11VideoDecoder,
    pictures: PictureArray,
    views: Vec<ID3D11VideoDecoderOutputView>,
}

impl VideoDecoder {
    /// The array the pictures lie in, a slot per slice.
    pub(super) fn pictures(&self) -> &PictureArray {
        &self.pictures
    }

    /// Hands `picture`, whose slices lie in `sample`, to the card (module doc, One picture).
    pub(super) fn decode(&self, picture: &Picture, sample: &[u8]) -> Result<(), DecodeError> {
        let view = self.views.get(usize::from(picture.slot)).ok_or_else(|| empty("slot"))?;
        self.begin(view)?;
        let submitted = self.buffers(picture, sample);
        // SAFETY: the decoder of this context, between its begin and end.
        let ended = unsafe { self.context.DecoderEndFrame(&self.decoder) };
        submitted?;
        ended.map_err(|e| failed("DecoderEndFrame", &e))
    }

    fn begin(&self, view: &ID3D11VideoDecoderOutputView) -> Result<(), DecodeError> {
        let mut tries = 0;
        loop {
            // SAFETY: the decoder and a view of its pictures; no content key.
            let begun = unsafe { self.context.DecoderBeginFrame(&self.decoder, view, 0, None) };
            match begun {
                Err(error) if error.code() == E_PENDING && tries < BUSY_TRIES => {
                    tries += 1;
                    std::thread::yield_now();
                }
                other => return other.map_err(|e| failed("DecoderBeginFrame", &e)),
            }
        }
    }

    /// Fills the buffers of `picture` and submits them together.
    fn buffers(&self, picture: &Picture, sample: &[u8]) -> Result<(), DecodeError> {
        let mut descs = [D3D11_VIDEO_DECODER_BUFFER_DESC::default(); 4];
        let mut count = 0;
        let mut add = |kind: D3D11_VIDEO_DECODER_BUFFER_TYPE, size: usize| {
            if let Some(desc) = descs.get_mut(count) {
                desc.BufferType = kind;
                desc.DataSize = u32::try_from(size).unwrap_or(0);
                count += 1;
            }
        };
        let parameters = match &picture.parameters {
            Parameters::Av1(p) => bytes(std::slice::from_ref(p)),
            Parameters::Hevc(p) => bytes(std::slice::from_ref(p)),
            Parameters::HevcRange(p) => bytes(std::slice::from_ref(p)),
            Parameters::H264(p) => bytes(std::slice::from_ref(p)),
        };
        let kind = D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS;
        add(kind, self.write(kind, parameters)?);
        if let Some(matrices) = &picture.matrices {
            let matrices = match matrices {
                Matrices::Hevc(m) => bytes(std::slice::from_ref(m)),
                Matrices::H264(m) => bytes(std::slice::from_ref(m)),
            };
            let kind = D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX;
            add(kind, self.write(kind, matrices)?);
        }
        let is_av1 = matches!(picture.parameters, Parameters::Av1(_));
        let slices = picture
            .slices
            .iter()
            .map(|slice| (sample.get(slice.bytes.clone()).unwrap_or_default(), slice.tile));
        let kind = D3D11_VIDEO_DECODER_BUFFER_BITSTREAM;
        let mut stream = self.map(kind)?;
        let (size, control) = if is_av1 {
            stream.tiles(slices)
        } else {
            stream.slices(slices.map(|(slice, _)| slice))
        }
        .ok_or_else(|| empty("a sample larger than the decoder's buffer"))?;
        drop(stream);
        add(kind, size);
        let kind = D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL;
        add(kind, self.write(kind, &control)?);
        let descs = descs.get(..count).unwrap_or_default();
        // SAFETY: the buffers were released and hold as many bytes as the descs name.
        unsafe { self.context.SubmitDecoderBuffers(&self.decoder, descs) }
            .map_err(|e| failed("SubmitDecoderBuffers", &e))
    }

    /// Copies `data` into the driver's buffer of `kind`; the bytes it holds then.
    fn write(
        &self,
        kind: D3D11_VIDEO_DECODER_BUFFER_TYPE,
        data: &[u8],
    ) -> Result<usize, DecodeError> {
        let mut buffer = self.map(kind)?;
        let target = buffer.bytes().get_mut(..data.len()).ok_or_else(|| empty("buffer size"))?;
        target.copy_from_slice(data);
        Ok(data.len())
    }

    fn map(&self, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> Result<Mapped<'_>, DecodeError> {
        let (mut size, mut data) = (0, std::ptr::null_mut());
        // SAFETY: the decoder of this context; both out pointers are valid locals.
        unsafe { self.context.GetDecoderBuffer(&self.decoder, kind, &raw mut size, &raw mut data) }
            .map_err(|e| failed("GetDecoderBuffer", &e))?;
        let size = usize::try_from(size).unwrap_or(0);
        if data.is_null() {
            return Err(empty("GetDecoderBuffer"));
        }
        Ok(Mapped { decoder: self, kind, data: data.cast(), size })
    }
}

/// A buffer of the driver, given back when it drops.
struct Mapped<'a> {
    decoder: &'a VideoDecoder,
    kind: D3D11_VIDEO_DECODER_BUFFER_TYPE,
    data: *mut u8,
    size: usize,
}

impl Mapped<'_> {
    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the driver handed out `size` writable bytes at `data`, not null, until the
        // release in `drop`; the borrow of `self` keeps them alone and alive.
        unsafe { std::slice::from_raw_parts_mut(self.data, self.size) }
    }

    /// Writes the tiles one after the other; the bytes used and their `DXVA_Tile_AV1` entries.
    /// `None` when they do not fit.
    fn tiles<'b>(
        &mut self,
        tiles: impl Iterator<Item = (&'b [u8], (u16, u16))>,
    ) -> Option<(usize, Vec<u8>)> {
        let (mut at, mut control) = (0, Vec::new());
        let buffer = self.bytes();
        for (tile, (row, column)) in tiles {
            buffer.get_mut(at..at + tile.len())?.copy_from_slice(tile);
            let mut entry = Av1Tile::zeroed();
            entry.data_offset = u32::try_from(at).ok()?;
            entry.data_size = u32::try_from(tile.len()).ok()?;
            (entry.row, entry.column) = (row, column);
            entry.anchor_frame = 0xff;
            control.extend_from_slice(bytes(&[entry]));
            at += tile.len();
        }
        Some((at + pad(buffer, at), control))
    }

    /// Writes the slices, each behind a start code; the bytes used and their short entries. `None`
    /// when they do not fit.
    fn slices<'b>(&mut self, slices: impl Iterator<Item = &'b [u8]>) -> Option<(usize, Vec<u8>)> {
        let (mut at, mut entries) = (0, Vec::new());
        let buffer = self.bytes();
        for slice in slices {
            let mut entry = ShortSlice::zeroed();
            entry.location = u32::try_from(at).ok()?;
            for part in [&START_CODE[..], slice] {
                buffer.get_mut(at..at + part.len())?.copy_from_slice(part);
                at += part.len();
            }
            entry.bytes = u32::try_from(START_CODE.len() + slice.len()).ok()?;
            entries.push(entry);
        }
        // The padding belongs to the last slice.
        let padding = pad(buffer, at);
        if let Some(last) = entries.last_mut() {
            last.bytes += u32::try_from(padding).ok()?;
        }
        Some((at + padding, bytes(&entries).to_vec()))
    }
}

impl Drop for Mapped<'_> {
    fn drop(&mut self) {
        let VideoDecoder { context, decoder, .. } = self.decoder;
        // SAFETY: the buffer was mapped by `GetDecoderBuffer` and is released once, here; no
        // borrow of its bytes outlives `self`.
        let released = unsafe { context.ReleaseDecoderBuffer(decoder, self.kind) };
        if let Err(error) = released {
            tracing::warn!(%error, "decode: a buffer of the driver was not released");
        }
    }
}

/// Zeros behind the `used` bytes up to the next [`CHUNK`], as far as the buffer goes.
fn pad(buffer: &mut [u8], used: usize) -> usize {
    let end = used.next_multiple_of(CHUNK).min(buffer.len());
    let zeros = buffer.get_mut(used..end).unwrap_or_default();
    zeros.fill(0);
    zeros.len()
}
