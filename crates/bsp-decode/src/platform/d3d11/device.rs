//! Windows' decoder interface on one card (`ID3D11VideoDevice`, `ID3D11VideoContext`): which
//! profile takes a stream, the decoder with its array of pictures, and one picture handed to it.
//!
//! - **Asked, not assumed** ([`VideoDevice::offer`]): the card's list of profiles, the output format
//!   of the profile and a configuration that takes whole slices, at the clip's size. The first no
//!   is the refusal the user reads.
//! - **The pictures** are one array (`bsp_gpu::PictureArray`), a slot each (`crate::stream`), as every
//!   driver takes them. Windows gives a shader no view of it, so a frame that is used is copied on
//!   the card.
//! - **One picture** ([`VideoDecoder::decode`]) is `super::submit`'s; the calls it makes stand here.
//! - **The end.** A decoder that never failed is left to the next clip of its shape
//!   (`bsp_gpu::SpareDecoder`).
#![expect(unsafe_code, reason = "Windows' decoder interface")]

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use bsp_gpu::{
    DecoderShape, Fence, GpuDevice, GpuError, Hold, PictureArray, PictureFormat, PictureLayout,
    SpareDecoder,
};
use bsp_model::clip::VideoCodec;
use bsp_model::time::{Clock as _, QpcClock, TimeSpan};
use bsp_model::units::FrameSize;
use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
    D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, D3D11_TEX2D_VDOV,
    D3D11_VDOV_DIMENSION_TEXTURE2D, D3D11_VIDEO_DECODER_BUFFER_DESC,
    D3D11_VIDEO_DECODER_BUFFER_TYPE, D3D11_VIDEO_DECODER_CONFIG, D3D11_VIDEO_DECODER_DESC,
    D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC, D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC_0, ID3D11Texture2D,
    ID3D11VideoContext, ID3D11VideoDecoder, ID3D11VideoDecoderOutputView, ID3D11VideoDevice,
};
use windows::core::{GUID, Interface};

use super::submit;
use crate::error::{DecodeError, Refusal};
use crate::shape::Shape;
use crate::stream::Picture;

/// The profiles of HEVC in 4:4:4 (`d3d11.h` of the Windows SDK 10.0.26100.0; the `windows` crate
/// does not hold them yet).
const HEVC_MAIN_444: GUID = GUID::from_u128(0x4008018f_f537_4b36_98cf_61af8a2c1a33);
const HEVC_MAIN10_444: GUID = GUID::from_u128(0x0dabeffa_4458_4602_bc03_0795659d617c);

/// A configuration whose slices come unencrypted (`DXVA_NoEncrypt` in `dxva.h`; the `windows` crate
/// holds it only with Media Foundation).
const NOT_ENCRYPTED: GUID = GUID::from_u128(0x1b81bed0_a0c7_11d3_b984_00c04f2e73c5);

/// A failed call of the decoder interface as the seam's error.
pub(super) fn failed(call: &'static str, error: &windows::core::Error) -> DecodeError {
    DecodeError::Failed { call, code: i64::from(error.code().0) }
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
    /// whose shown part, given by its first sample and its size, `leases` may be out at once.
    pub(super) fn open(
        &self,
        offer: &Offer,
        ((left, top), shown): ((u32, u32), FrameSize),
        slots: u8,
        leases: usize,
    ) -> Result<VideoDecoder, DecodeError> {
        let Offer { desc, config, format, stored } = *offer;
        let least = u8::try_from(config.ConfigMinRenderTargetBuffCount).unwrap_or(u8::MAX);
        let slots = slots.max(least);
        let coded = (desc.SampleWidth, desc.SampleHeight);
        let shape = DecoderShape { profile: desc.Guid, coded, format, stored, slots };
        let spare = self.gpu.decoders().take(&shape);
        let layout = PictureLayout { format, stored, shown, origin: [left, top], slots, leases };
        let texture = spare.as_ref().map(|spare| spare.pictures.clone());
        let pictures =
            PictureArray::with(Arc::clone(self.gpu), layout, texture).map_err(|error| {
                tracing::warn!(%error, "decode: no textures for the pictures");
                empty("the pictures' textures")
            })?;
        let parts = match spare {
            Some(spare) => spare,
            None => self.make((&desc, &config), pictures.texture(), slots)?,
        };
        let context =
            self.gpu.context().cast().map_err(|e| failed("QueryInterface(VideoContext)", &e))?;
        let fence = Fence::new(self.gpu).map_err(|error| {
            tracing::warn!(%error, "decode: no fence");
            empty("CreateFence")
        })?;
        let (gpu, fence) = (Arc::clone(self.gpu), RefCell::new(fence));
        let (has_failed, under_way) = (Cell::new(false), submit::under_way(stored));
        Ok(VideoDecoder { gpu, context, shape, parts, has_failed, fence, under_way, pictures })
    }

    /// A decoder that writes into the `slots` of `pictures`.
    fn make(
        &self,
        (desc, config): (&D3D11_VIDEO_DECODER_DESC, &D3D11_VIDEO_DECODER_CONFIG),
        pictures: &ID3D11Texture2D,
        slots: u8,
    ) -> Result<SpareDecoder, DecodeError> {
        // SAFETY: the desc and the configuration are the device's own answers.
        let decoder = unsafe { self.video.CreateVideoDecoder(desc, config) }
            .map_err(|e| failed("CreateVideoDecoder", &e))?;
        let views = (0..slots)
            .map(|slot| self.view(pictures, desc.Guid, slot))
            .collect::<Result<_, _>>()?;
        Ok(SpareDecoder { decoder, pictures: pictures.clone(), views })
    }

    fn view(
        &self,
        pictures: &ID3D11Texture2D,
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
            self.video.CreateVideoDecoderOutputView(pictures, &raw const desc, Some(&raw mut view))
        }
        .map_err(|e| failed("CreateVideoDecoderOutputView", &e))?;
        view.ok_or_else(|| empty("CreateVideoDecoderOutputView"))
    }
}

/// A call that succeeded without its object, which its contract rules out.
pub(super) fn empty(call: &'static str) -> DecodeError {
    DecodeError::Failed { call, code: 0 }
}

/// One decoder and its pictures (module doc).
pub(super) struct VideoDecoder {
    gpu: Arc<GpuDevice>,
    context: ID3D11VideoContext,
    shape: DecoderShape,
    parts: SpareDecoder,
    /// The driver refused a picture: no other clip gets it.
    has_failed: Cell<bool>,
    /// For the waits for room (`super::submit`).
    fence: RefCell<Fence>,
    /// How many pictures the card may have before it (`super::submit`).
    under_way: u64,
    /// Dropped last: with it the device counts the decoder no more (`GpuDevice::tidy`).
    pictures: PictureArray,
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        if !self.has_failed.get() && self.gpu.removal().is_none() {
            self.gpu.decoders().keep(self.shape, self.parts.clone(), QpcClock.now());
        }
    }
}

impl VideoDecoder {
    pub(super) fn gpu(&self) -> &GpuDevice {
        &self.gpu
    }

    /// What a call for one picture needs.
    fn calls(&self) -> (&ID3D11VideoContext, &ID3D11VideoDecoder) {
        (&self.context, &self.parts.decoder)
    }

    /// The array the pictures lie in, a slot per slice.
    pub(super) fn pictures(&self) -> &PictureArray {
        &self.pictures
    }

    /// Hands `picture`, whose slices lie in `sample`, to the card (`super::submit`). The context stays
    /// held until the answer drops, so a copy of the picture can go right behind it.
    pub(super) fn decode(&self, picture: &Picture, sample: &[u8]) -> Result<Hold<'_>, DecodeError> {
        let view = self.parts.views.get(usize::from(picture.slot)).ok_or_else(|| empty("slot"))?;
        // While this one plays the window never rests, which lets go of the others.
        self.gpu.decoders().let_go(QpcClock.now());
        let held = submit::decode(&Card { decoder: self, view }, &QpcClock, picture, sample);
        self.has_failed.set(self.has_failed.get() || held.is_err());
        held
    }
}

fn unanswered(error: &GpuError) -> DecodeError {
    tracing::warn!(%error, "decode: the card does not get done");
    empty("the card's answer")
}

/// The driver's side of one picture ([`submit::Driver`]).
struct Card<'a> {
    decoder: &'a VideoDecoder,
    view: &'a ID3D11VideoDecoderOutputView,
}

impl<'a> submit::Driver for Card<'a> {
    type Held = Hold<'a>;

    fn hold(&self) -> Hold<'a> {
        self.decoder.gpu.hold()
    }

    fn begin(&self) -> windows::core::Result<()> {
        let (context, decoder) = self.decoder.calls();
        // SAFETY: the decoder of this context and a view of its pictures; no content key.
        unsafe { context.DecoderBeginFrame(decoder, self.view, 0, None) }
    }

    fn rest(&self) {
        Fence::rest();
    }

    fn follow(&self, patience: TimeSpan) -> Result<(), DecodeError> {
        let VideoDecoder { gpu, fence, under_way, .. } = self.decoder;
        fence.borrow_mut().follow(gpu, *under_way, patience).map_err(|error| unanswered(&error))
    }

    fn catch_up(&self, patience: TimeSpan) -> Result<(), DecodeError> {
        let VideoDecoder { gpu, fence, .. } = self.decoder;
        fence.borrow_mut().catch_up(gpu, patience).map_err(|error| unanswered(&error))
    }

    fn map(&self, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> windows::core::Result<*mut [u8]> {
        let (context, decoder) = self.decoder.calls();
        let (mut size, mut data) = (0, std::ptr::null_mut());
        // SAFETY: the decoder of this context; both out pointers are valid locals.
        unsafe { context.GetDecoderBuffer(decoder, kind, &raw mut size, &raw mut data) }?;
        if data.is_null() {
            return Err(E_POINTER.into());
        }
        let size = usize::try_from(size).unwrap_or(0);
        Ok(std::ptr::slice_from_raw_parts_mut(data.cast(), size))
    }

    fn release(&self, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> windows::core::Result<()> {
        let (context, decoder) = self.decoder.calls();
        // SAFETY: the buffer was mapped by `map` and is released once (`submit::Mapped`).
        unsafe { context.ReleaseDecoderBuffer(decoder, kind) }
    }

    fn submit(&self, buffers: &[D3D11_VIDEO_DECODER_BUFFER_DESC]) -> windows::core::Result<()> {
        let (context, decoder) = self.decoder.calls();
        // SAFETY: the buffers were released and hold as many bytes as the descs name.
        unsafe { context.SubmitDecoderBuffers(decoder, buffers) }
    }

    fn end(&self) -> windows::core::Result<()> {
        let (context, decoder) = self.decoder.calls();
        // SAFETY: the decoder of this context, between its begin and end.
        unsafe { context.DecoderEndFrame(decoder) }
    }
}
