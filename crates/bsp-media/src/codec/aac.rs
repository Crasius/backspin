//! The AAC `AudioSpecificConfig` (ISO/IEC 14496-3, 1.6.2.1): the sample rate, channel count and
//! frame length the `mp4a` sample entry repeats, read from the encoder's config bytes so that the
//! entry and the `esds` descriptor can never disagree.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::error::{MediaError, Result};

/// `samplingFrequencyIndex` to Hz.
const SAMPLE_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8000,
    7350,
];

/// The fields of an `AudioSpecificConfig` this crate uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AacConfig {
    /// `audioObjectType`: 2 is AAC-LC.
    pub object_type: u8,
    pub sample_rate: u32,
    pub channels: u8,
    /// PCM frames per AAC frame: 1024, or 960 with `frameLengthFlag`.
    pub frame_length: u32,
}

impl AacConfig {
    pub fn parse(asc: &[u8]) -> Result<Self> {
        let mut bits = Bits { data: asc, bit: 0 };
        let mut object_type = bits.take(5)?;
        if object_type == 31 {
            object_type = 32 + bits.take(6)?;
        }
        let index = bits.take(4)?;
        let sample_rate = if index == 15 {
            bits.take(24)?
        } else {
            let index = usize::try_from(index).map_err(|_| MediaError::Malformed("AAC config"))?;
            *SAMPLE_RATES.get(index).ok_or(MediaError::Malformed("AAC sampling frequency index"))?
        };
        let channels = bits.take(4)?;
        if channels == 0 || channels > 7 {
            return Err(MediaError::Unsupported("AAC channel configuration"));
        }
        // GASpecificConfig starts with frameLengthFlag for the general audio object types.
        let frame_length = if bits.take(1).unwrap_or(0) == 1 { 960 } else { 1024 };
        Ok(Self {
            object_type: u8::try_from(object_type).map_err(|_| MediaError::Malformed("AAC"))?,
            sample_rate,
            channels: u8::try_from(channels).map_err(|_| MediaError::Malformed("AAC"))?,
            frame_length,
        })
    }
}

struct Bits<'a> {
    data: &'a [u8],
    bit: usize,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Result<u32> {
        let mut value = 0;
        for _ in 0..n {
            let byte = *self.data.get(self.bit / 8).ok_or(MediaError::Truncated("AAC config"))?;
            value = (value << 1) | u32::from((byte >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lc_stereo_48k_and_rejects_short_or_odd_configs() {
        // 0x11 0x90: object type 2 (LC), index 3 (48 kHz), channel configuration 2.
        let c = AacConfig::parse(&[0x11, 0x90]).unwrap();
        assert_eq!(
            c,
            AacConfig { object_type: 2, sample_rate: 48_000, channels: 2, frame_length: 1024 }
        );
        // An explicit 24-bit frequency (index 15).
        let c = AacConfig::parse(&[0x17, 0x80, 0x5D, 0xC0, 0x10]).unwrap();
        assert_eq!((c.sample_rate, c.channels), (48_000, 2));
        assert!(AacConfig::parse(&[0x11]).is_err());
        assert!(AacConfig::parse(&[0x16, 0x80]).is_err(), "index 13 is reserved");
        assert!(AacConfig::parse(&[0x11, 0x80]).is_err(), "channel configuration 0");
    }
}
