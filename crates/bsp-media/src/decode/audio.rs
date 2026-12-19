//! [`AudioDecoder`]: raw AAC-LC frames to interleaved `f32` over symphonia 0.6. The
//! decoder takes the track's `AudioSpecificConfig`; priming and pre-roll are not trimmed here,
//! the edit list says which decoded samples the player presents.
//!
//! The output buffer is the caller's: each frame resizes it to the frame's samples, so a buffer
//! reused across frames keeps its capacity.

use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder as _, AudioDecoderOptions,
};
use symphonia::core::packet::PacketRef;
use symphonia::core::units::{Duration, Timestamp};
use symphonia::default::codecs::AacDecoder;

use crate::error::{MediaError, Result};
use crate::track::AudioSpec;

pub struct AudioDecoder {
    inner: AacDecoder,
    frame_length: u32,
    channels: u8,
    sample_rate: u32,
}

impl AudioDecoder {
    pub fn new(spec: &AudioSpec) -> Result<Self> {
        let mut params = AudioCodecParameters::new();
        params
            .for_codec(CODEC_ID_AAC)
            .with_sample_rate(spec.sample_rate())
            .with_extra_data(spec.asc.clone().into());
        let inner = AacDecoder::try_new(&params, &AudioDecoderOptions::default())
            .map_err(|e| MediaError::AudioDecoder(e.to_string()))?;
        Ok(Self {
            inner,
            frame_length: spec.config.frame_length,
            channels: spec.channels(),
            sample_rate: spec.sample_rate(),
        })
    }

    pub fn channels(&self) -> u8 {
        self.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Decodes one AAC frame into `out` as interleaved samples; returns the frames per channel.
    pub fn decode(&mut self, packet: &[u8], out: &mut Vec<f32>) -> Result<usize> {
        let packet = PacketRef::new(
            0,
            Timestamp::new(0),
            Duration::new(u64::from(self.frame_length)),
            packet,
        );
        let decoded =
            self.inner.decode_ref(&packet).map_err(|e| MediaError::AudioDecoder(e.to_string()))?;
        decoded.copy_to_vec_interleaved(out);
        Ok(decoded.frames())
    }

    /// Forgets the decoder's overlap state, for a seek; the next frame decodes as a pre-roll.
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}
