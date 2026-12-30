//! One bit reader for the headers of all three codecs: the fixed-length and Exp-Golomb codes of
//! H.264 and HEVC (ITU-T H.264 9.1, H.265 9.2) and the codes of AV1 (AV1 spec 4.10). Every read
//! past the end is an error, never a panic: the bytes come from a file (RS-DONT-04).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::error::{MediaError, Result};

/// The largest count a loop over a header runs for: the recommendations' own bounds are far below
/// it, and a hostile header cannot ask for more.
const MAX_COUNT: u32 = 256;

/// The payload of a NAL unit without its emulation prevention bytes (`00 00 03` reads `00 00`).
pub fn rbsp(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len());
    let mut zeros = 0;
    for &byte in payload {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// MSB-first bit reader (module doc).
#[derive(Clone, Debug)]
pub struct Bits<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    /// The bits read so far.
    pub fn position(&self) -> usize {
        self.bit
    }

    /// The bytes from the next whole one on (`byte_alignment()`).
    pub fn rest(&self) -> &'a [u8] {
        self.data.get(self.bit.div_ceil(8)..).unwrap_or_default()
    }

    /// `f(1)` and `u(1)`.
    pub fn flag(&mut self) -> Result<bool> {
        let byte = *self.data.get(self.bit / 8).ok_or(MediaError::Truncated("codec header"))?;
        let value = (byte >> (7 - self.bit % 8)) & 1;
        self.bit += 1;
        Ok(value == 1)
    }

    /// `f(n)` and `u(n)` for `n` up to 32.
    pub fn bits(&mut self, n: u32) -> Result<u32> {
        let mut value: u32 = 0;
        for _ in 0..n.min(32) {
            value = (value << 1) | u32::from(self.flag()?);
        }
        Ok(value)
    }

    /// `f(n)` and `u(n)` for `n` up to 8.
    pub fn small(&mut self, n: u32) -> Result<u8> {
        Ok(u8::try_from(self.bits(n.min(8))?).unwrap_or(u8::MAX))
    }

    pub fn byte(&mut self) -> Result<u8> {
        self.small(8)
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        let end = self.bit.checked_add(n).filter(|end| *end <= self.data.len() * 8);
        self.bit = end.ok_or(MediaError::Truncated("codec header"))?;
        Ok(())
    }

    /// `ue(v)`.
    pub fn ue(&mut self) -> Result<u32> {
        let mut leading_zeros = 0;
        while !self.flag()? {
            leading_zeros += 1;
            if leading_zeros >= 32 {
                return Err(MediaError::Malformed("Exp-Golomb code"));
            }
        }
        let value = self.bits(leading_zeros)?;
        Ok(value.saturating_add((1 << leading_zeros) - 1))
    }

    /// `ue(v)` of a field whose values end at `max`.
    pub fn ue_to(&mut self, max: u8) -> Result<u8> {
        let value = u8::try_from(self.ue()?).ok().filter(|value| *value <= max);
        value.ok_or(MediaError::Malformed("codec header field"))
    }

    /// `se(v)`.
    pub fn se(&mut self) -> Result<i32> {
        let code = i64::from(self.ue()?);
        let value = if code % 2 == 0 { -(code / 2) } else { (code + 1) / 2 };
        i32::try_from(value).map_err(|_| MediaError::Malformed("Exp-Golomb code"))
    }

    /// `se(v)` of a field that holds a small number, as the offsets of the quantiser do.
    pub fn small_se(&mut self) -> Result<i8> {
        i8::try_from(self.se()?).map_err(|_| MediaError::Malformed("codec header field"))
    }

    /// `ue(v)` as a loop count.
    pub fn count(&mut self) -> Result<u32> {
        let count = self.ue()?;
        if count > MAX_COUNT {
            return Err(MediaError::Malformed("codec header count"));
        }
        Ok(count)
    }

    /// `uvlc()` of AV1 (4.10.3).
    pub fn uvlc(&mut self) -> Result<u32> {
        let mut leading_zeros = 0;
        while !self.flag()? {
            leading_zeros += 1;
            if leading_zeros >= 32 {
                return Ok(u32::MAX);
            }
        }
        let value = self.bits(leading_zeros)?;
        Ok(value.saturating_add((1 << leading_zeros) - 1))
    }

    /// `su(n)` of AV1 (4.10.6) for `n` up to 16.
    pub fn su(&mut self, n: u32) -> Result<i16> {
        let value = i32::try_from(self.bits(n)?).unwrap_or(0);
        let sign = 1 << (n - 1);
        let value = if value & sign == 0 { value } else { value - 2 * sign };
        Ok(i16::try_from(value).unwrap_or(0))
    }

    /// `ns(n)` of AV1 (4.10.7): a value below `n`.
    pub fn ns(&mut self, n: u32) -> Result<u32> {
        let Some(width) = n.checked_ilog2() else {
            return Err(MediaError::Malformed("AV1 code of no values"));
        };
        let short = (1_u32 << width).wrapping_mul(2).wrapping_sub(n);
        let value = self.bits(width)?;
        if value < short {
            return Ok(value);
        }
        Ok((value << 1).wrapping_sub(short).wrapping_add(u32::from(self.flag()?)))
    }

    /// `le(n)` of AV1 (4.10.4): `n` bytes, up to 4, the lowest first.
    pub fn le(&mut self, n: u32) -> Result<u32> {
        let mut value = 0;
        for at in 0..n.min(4) {
            value |= u32::from(self.byte()?) << (8 * at);
        }
        Ok(value)
    }
}
