//! Recorded mask sequences: the `ClassMasks` of a profile's regions frame after frame, as raw
//! words.
//!
//! `tools/detect-eval` writes one per decoded clip, so a rule change re-runs on the recorded masks
//! in seconds instead of decoding the clips again (the colour classes and the regions are part of
//! the file's cache key there), and the tick benchmark (`bench_tick_cost`) replays them. The
//! files hold masks, not frames, and stay in the dataset folder outside the repository (DT-09).
//!
//! Layout, little endian: the magic `BSPMASK2`, `regions: u8`, `classes: u8`, two zero bytes,
//! then per region `grid_w: u16` and `grid_h: u16`, then per frame each region's words in order
//! (`bsp_model::detect::ClassMasks::words`).

use std::io::{self, ErrorKind, Read, Write};

use bsp_model::detect::ClassMasks;

const MAGIC: &[u8; 8] = b"BSPMASK2";

/// Writes the header for frames shaped like `masks`, one per region, all of one class count.
pub fn write_header(out: &mut impl Write, masks: &[ClassMasks]) -> io::Result<()> {
    let regions = u8::try_from(masks.len())
        .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "more than 255 regions"))?;
    let classes = masks.first().map_or(0, ClassMasks::classes);
    if masks.iter().any(|m| m.classes() != classes) {
        return Err(io::Error::new(ErrorKind::InvalidInput, "regions of different class counts"));
    }
    out.write_all(MAGIC)?;
    out.write_all(&[regions, classes, 0, 0])?;
    for region in masks {
        out.write_all(&region.grid_w().to_le_bytes())?;
        out.write_all(&region.grid_h().to_le_bytes())?;
    }
    Ok(())
}

/// Appends one frame's masks, one per region in header order.
pub fn write_frame(out: &mut impl Write, masks: &[ClassMasks]) -> io::Result<()> {
    for word in masks.iter().flat_map(ClassMasks::words) {
        out.write_all(&word.to_le_bytes())?;
    }
    Ok(())
}

/// Reads a recorded sequence frame by frame into reused masks.
pub struct MaskReader<R> {
    inner: R,
    shape: Vec<ClassMasks>,
    bytes: Vec<u8>,
}

impl<R: Read> MaskReader<R> {
    pub fn new(mut inner: R) -> io::Result<Self> {
        let mut header = [0_u8; 12];
        inner.read_exact(&mut header)?;
        let [m0, m1, m2, m3, m4, m5, m6, m7, regions, classes, ..] = header;
        if [m0, m1, m2, m3, m4, m5, m6, m7] != *MAGIC {
            return Err(io::Error::new(ErrorKind::InvalidData, "not a recorded mask sequence"));
        }
        let mut shape = Vec::with_capacity(usize::from(regions));
        for _ in 0..regions {
            let mut grid = [0_u8; 4];
            inner.read_exact(&mut grid)?;
            let [w0, w1, h0, h1] = grid;
            let (w, h) = (u16::from_le_bytes([w0, w1]), u16::from_le_bytes([h0, h1]));
            shape.push(ClassMasks::new(w, h, classes));
        }
        let words: usize = shape.iter().map(|m| m.words().len()).sum();
        Ok(Self { inner, shape, bytes: vec![0; words * 4] })
    }

    /// Empty masks of the recorded shape, one per region, to read into.
    pub fn blank(&self) -> Vec<ClassMasks> {
        self.shape.clone()
    }

    /// Reads the next frame into `masks` (of the recorded shape); false at the end.
    pub fn read_into(&mut self, masks: &mut [ClassMasks]) -> io::Result<bool> {
        let same_shape = masks.len() == self.shape.len()
            && masks.iter().zip(&self.shape).all(|(m, s)| m.words().len() == s.words().len());
        if !same_shape {
            return Err(io::Error::new(ErrorKind::InvalidInput, "masks of another shape"));
        }
        match self.inner.read_exact(&mut self.bytes) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e),
        }
        let words = masks.iter_mut().flat_map(ClassMasks::words_mut);
        for (word, bytes) in words.zip(self.bytes.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*bytes);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_sequence_of_two_regions_reads_back_frame_by_frame() {
        let mut first = [ClassMasks::new(40, 3, 2), ClassMasks::new(7, 5, 2)];
        first[0].set(1, 39, 2);
        first[1].set(0, 6, 4);
        let mut second = first.clone();
        second[0].set(0, 0, 0);
        second[1].set(1, 0, 0);
        let mut file = Vec::new();
        write_header(&mut file, &first).unwrap();
        write_frame(&mut file, &first).unwrap();
        write_frame(&mut file, &second).unwrap();
        let mut reader = MaskReader::new(file.as_slice()).unwrap();
        let mut masks = reader.blank();
        let mut read = Vec::new();
        while reader.read_into(&mut masks).unwrap() {
            read.push(masks.clone());
        }
        assert_eq!(read, [first.to_vec(), second.to_vec()]);
    }

    #[test]
    fn a_file_of_another_format_is_refused() {
        let file = b"BSPMASK1\x10\x00\x04\x00\x02\x00\x00\x00";
        let err = MaskReader::new(file.as_slice()).err().unwrap();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }
}
