//! Little-endian fields in a byte slice: [`Reader`] walks untrusted bytes and never panics,
//! [`Writer`] fills a caller's buffer and never allocates.

/// The bytes ended before a field did, or a buffer was too small to write one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Short;

/// A cursor over untrusted bytes.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Bytes not read yet.
    pub const fn left(&self) -> usize {
        self.bytes.len()
    }

    /// The next `len` bytes.
    pub fn take(&mut self, len: usize) -> Result<&'a [u8], Short> {
        let (head, tail) = self.bytes.split_at_checked(len).ok_or(Short)?;
        self.bytes = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Short> {
        self.take(N)?.try_into().map_err(|_| Short)
    }

    pub fn u8(&mut self) -> Result<u8, Short> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub fn u16(&mut self) -> Result<u16, Short> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Short> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64, Short> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn f32(&mut self) -> Result<f32, Short> {
        self.array().map(f32::from_le_bytes)
    }

    pub fn f64(&mut self) -> Result<f64, Short> {
        self.array().map(f64::from_le_bytes)
    }

    /// A count or length field as a `usize`.
    pub fn count(&mut self) -> Result<usize, Short> {
        self.u32().and_then(|len| usize::try_from(len).map_err(|_| Short))
    }
}

/// A cursor that fills a caller's buffer.
#[derive(Debug)]
pub struct Writer<'a> {
    bytes: &'a mut [u8],
    at: usize,
}

impl<'a> Writer<'a> {
    pub const fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    /// Bytes written so far.
    pub const fn written(&self) -> usize {
        self.at
    }

    pub fn put(&mut self, bytes: &[u8]) -> Result<(), Short> {
        self.reserve(bytes.len())?.copy_from_slice(bytes);
        Ok(())
    }

    /// Reserves `len` bytes and hands them out to be filled in place.
    pub fn reserve(&mut self, len: usize) -> Result<&mut [u8], Short> {
        let end = self.at.checked_add(len).ok_or(Short)?;
        let slot = self.bytes.get_mut(self.at..end).ok_or(Short)?;
        self.at = end;
        Ok(slot)
    }

    /// Overwrites the four bytes at `at` (a count known only after its body was written).
    pub fn patch_u32(&mut self, at: usize, value: u32) -> Result<(), Short> {
        let end = at.checked_add(4).ok_or(Short)?;
        self.bytes.get_mut(at..end).ok_or(Short)?.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    pub fn u8(&mut self, value: u8) -> Result<(), Short> {
        self.put(&[value])
    }

    pub fn u16(&mut self, value: u16) -> Result<(), Short> {
        self.put(&value.to_le_bytes())
    }

    pub fn u32(&mut self, value: u32) -> Result<(), Short> {
        self.put(&value.to_le_bytes())
    }

    pub fn u64(&mut self, value: u64) -> Result<(), Short> {
        self.put(&value.to_le_bytes())
    }

    pub fn f32(&mut self, value: f32) -> Result<(), Short> {
        self.put(&value.to_le_bytes())
    }

    pub fn f64(&mut self, value: f64) -> Result<(), Short> {
        self.put(&value.to_le_bytes())
    }

    /// A count or length field from a `usize`; one above `u32::MAX` does not fit the format.
    pub fn count(&mut self, count: usize) -> Result<(), Short> {
        self.u32(u32::try_from(count).map_err(|_| Short)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_round_trip_and_short_bytes_are_an_error() {
        let mut buf = [0_u8; 32];
        let mut writer = Writer::new(&mut buf);
        writer.u8(7).unwrap();
        writer.u16(300).unwrap();
        writer.u32(70_000).unwrap();
        writer.u64(1 << 40).unwrap();
        writer.f32(1.5).unwrap();
        writer.patch_u32(3, 70_001).unwrap();
        let written = writer.written();
        assert_eq!(written, 19);
        assert_eq!(writer.put(&[0; 14]), Err(Short));

        let mut reader = Reader::new(&buf[..written]);
        assert_eq!(reader.u8(), Ok(7));
        assert_eq!(reader.u16(), Ok(300));
        assert_eq!(reader.u32(), Ok(70_001));
        assert_eq!(reader.u64(), Ok(1 << 40));
        assert_eq!(reader.f32(), Ok(1.5));
        assert_eq!(reader.left(), 0);
        assert_eq!(reader.u8(), Err(Short));
    }
}
