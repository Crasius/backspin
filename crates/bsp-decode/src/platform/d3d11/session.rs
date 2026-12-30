//! A stream on Windows' decoder interface behind the decode seam: `crate::stream` reads the
//! headers, `super::device` hands the pictures to the card, and a wanted frame goes out as a lease on
//! its copy on the card (`bsp_gpu::PictureArray::take`).

use std::sync::Arc;

use bsp_gpu::GpuDevice;
use bsp_media::{FrameData, VideoConfig};
use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, FullChroma};
use bsp_model::units::FrameSize;

use super::device::{VideoDecoder, VideoDevice, empty};
use crate::decoder::{Decoded, Room, Session};
use crate::drivers::is_faulty;
use crate::error::DecodeError;
use crate::shape::Shape;
use crate::stream::{Step, Stream, StreamError};

/// One stream on the card (module doc).
pub(crate) struct D3d11Session {
    shape: Shape,
    stream: Stream,
    decoder: VideoDecoder,
    is_reordered: bool,
}

/// `error` of a stream of `shape` as the seam's error.
pub(crate) fn unread(error: StreamError, shape: &Shape) -> DecodeError {
    match error {
        StreamError::Broken(error) => {
            tracing::warn!(%error, "decode: the stream's headers do not read");
            DecodeError::Damaged
        }
        StreamError::Refused(why) => shape.refused(why),
    }
}

/// What the card of `device` decodes in 4:4:4, each codec as the open of an HD clip would be answered.
pub(crate) fn full_chroma(device: &Arc<GpuDevice>) -> Result<FullChroma, DecodeError> {
    let video = VideoDevice::of(device)?;
    let takes = |codec, bit_depth| {
        let (width, height) = (1920, 1080);
        let shape = Shape { codec, width, height, bit_depth, full_chroma: true };
        !is_faulty(device.adapter(), codec) && video.offer(&shape, (width, height)).is_ok()
    };
    let of = |codec| match (takes(codec, 8), takes(codec, 10)) {
        (false, _) => CodecSupport::No,
        (true, false) => CodecSupport::EightBit,
        (true, true) => CodecSupport::TenBit,
    };
    let answer = FullChroma {
        av1: of(VideoCodec::Av1),
        hevc: of(VideoCodec::Hevc),
        h264: of(VideoCodec::H264),
    };
    tracing::info!(?answer, gpu = device.adapter_name(), "decode: 4:4:4");
    Ok(answer)
}

impl D3d11Session {
    /// The decoder of `config`'s stream on `device`.
    pub(crate) fn open(
        device: &Arc<GpuDevice>,
        config: &VideoConfig,
        Room { held, is_reordered }: Room,
    ) -> Result<Self, DecodeError> {
        let shape = Shape::of(config);
        if is_faulty(device.adapter(), shape.codec) {
            let error = DecodeError::Driver { version: device.adapter().driver };
            tracing::warn!(%error, gpu = device.adapter_name(), "decode: refused");
            return Err(error);
        }
        let stream = Stream::of(config, is_reordered).map_err(|error| unread(error, &shape))?;
        let video = VideoDevice::of(device)?;
        let offer = video.offer(&shape, stream.coded_size()).map_err(|why| {
            tracing::info!(?why, ?shape, gpu = device.adapter_name(), "decode: refused");
            shape.refused(why)
        })?;
        let shown = (stream.origin(), FrameSize::new(shape.width, shape.height));
        let decoder = video.open(&offer, shown, stream.slots(), held)?;
        Ok(Self { shape, stream, decoder, is_reordered })
    }

    /// Whether the driver took the device away.
    pub(crate) fn is_lost(&self) -> bool {
        self.decoder.gpu().removal().is_some()
    }
}

impl Session for D3d11Session {
    /// The stream starts from its header each time; the card's side stays (`crate::stream`, Every start
    /// is the same).
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError> {
        let stream = Stream::new(self.shape.codec, header, self.is_reordered);
        self.stream = stream.map_err(|error| unread(error, &self.shape))?;
        Ok(())
    }

    fn send(&mut self, data: &FrameData, is_wanted: bool) -> Result<Option<Decoded>, DecodeError> {
        let steps = self.stream.read(data).map_err(|error| unread(error, &self.shape))?;
        let mut shown = None;
        // The context is held from a picture's begin to its copy (`super::submit`), and never over the
        // begin of the next one, which may wait.
        let mut held = None;
        for step in steps {
            match step {
                Step::Decode(picture) => {
                    drop(held.take());
                    held = Some(self.decoder.decode(&picture, data.bytes())?);
                }
                Step::Show(slot) if is_wanted => {
                    let picture = self.decoder.pictures().take(slot).map_err(|error| {
                        tracing::warn!(%error, "decode: no texture for a picture");
                        empty("the picture's texture")
                    })?;
                    let picture = picture.ok_or_else(|| empty("a texture for the picture"))?;
                    let pts = i64::try_from(data.frame()).unwrap_or(i64::MAX);
                    shown = Some(Decoded::Texture { pts, picture });
                }
                Step::Show(_) => {}
            }
        }
        Ok(shown)
    }

    fn flush(&mut self) {
        self.stream.flush();
    }
}
