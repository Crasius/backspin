//! A stream on Windows' decoder interface behind the decode seam: `crate::stream` reads the
//! headers, `super::device` hands the pictures to the card, and a wanted frame goes out as a lease on
//! its copy on the card (`bsp_gpu::PictureArray::take`).

use std::collections::VecDeque;
use std::sync::Arc;

use bsp_gpu::GpuDevice;
use bsp_media::VideoConfig;
use bsp_model::units::FrameSize;

use super::device::{VideoDecoder, VideoDevice, empty};
use crate::decoder::{Decoded, Output, Session, Wanted};
use crate::drivers::is_faulty;
use crate::error::{DecodeError, RuntimeState};
use crate::gpu::Backend;
use crate::shape::Shape;
use crate::stream::{Step, Stream, StreamError};

/// One stream on the card (module doc).
pub(crate) struct D3d11Session {
    shape: Shape,
    stream: Stream,
    decoder: VideoDecoder,
    ready: VecDeque<Output>,
}

/// `error` of a stream of `shape` as the seam's error.
pub(crate) fn unread(error: StreamError, shape: &Shape) -> DecodeError {
    match error {
        StreamError::Broken(error) => {
            tracing::warn!(%error, "decode: the stream's headers do not read");
            DecodeError::Failed { backend: Backend::D3d11, call: "the stream's headers", code: 0 }
        }
        StreamError::Refused(why) => shape.refused(why),
    }
}

impl D3d11Session {
    /// The decoder of `config`'s stream on `device`; `frames` frames may be held at once.
    pub(crate) fn open(
        device: &Arc<GpuDevice>,
        config: &VideoConfig,
        frames: usize,
    ) -> Result<Self, DecodeError> {
        let shape = Shape::of(config);
        if is_faulty(device.adapter(), shape.codec) {
            let error = DecodeError::Runtime(RuntimeState::Faulty(device.adapter().driver));
            tracing::warn!(%error, gpu = device.adapter_name(), "decode: refused");
            return Err(error);
        }
        let stream = Stream::of(config).map_err(|error| unread(error, &shape))?;
        let video = VideoDevice::of(device)?;
        let offer = video.offer(&shape, stream.coded_size()).map_err(|why| {
            tracing::info!(?why, ?shape, gpu = device.adapter_name(), "decode: refused");
            shape.refused(why)
        })?;
        let shown = (stream.origin(), FrameSize::new(shape.width, shape.height));
        let decoder = video.open(&offer, shown, stream.slots(), frames)?;
        Ok(Self { shape, stream, decoder, ready: VecDeque::new() })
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
        let stream = Stream::new(self.shape.codec, header);
        self.stream = stream.map_err(|error| unread(error, &self.shape))?;
        Ok(())
    }

    fn send(&mut self, sample: &mut [u8], pts: i64, wanted: Wanted<'_>) -> Result<(), DecodeError> {
        let steps = self.stream.read(sample).map_err(|error| unread(error, &self.shape))?;
        // The context is held from a picture's begin to its copy (`super::submit`), and never over the
        // begin of the next one, which may wait.
        let mut held = None;
        for step in steps {
            match step {
                Step::Decode(picture) => {
                    drop(held.take());
                    held = Some(self.decoder.decode(&picture, sample)?);
                }
                Step::Show(slot) if wanted(pts) => {
                    let picture = self.decoder.pictures().take(slot).map_err(|error| {
                        tracing::warn!(%error, "decode: no texture for a picture");
                        empty("the picture's texture")
                    })?;
                    let picture = picture.ok_or_else(|| empty("a texture for the picture"))?;
                    self.ready.push_back(Output::of(Decoded::Texture { pts, picture }));
                }
                Step::Show(_) => self.ready.push_back(Output::unwanted(pts)),
            }
        }
        Ok(())
    }

    fn receive(&mut self, _wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        Ok(self.ready.pop_front())
    }

    fn drain(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        self.receive(wanted)
    }

    fn flush(&mut self) -> Result<(), DecodeError> {
        self.stream.flush();
        self.ready.clear();
        Ok(())
    }
}
