//! The sample tables of a non-fragmented track (`stbl`, ISO/IEC 14496-12, 8.5 to 8.7):
//! sizes, decode times, composition offsets, sync samples and chunk offsets, resolved into one
//! [`SampleInfo`] per sample.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::boxes::{FourCc, Reader, children};
use crate::error::{MediaError, Result};
use crate::read::SampleInfo;

/// Samples per track this reader accepts: ten hours at 240 fps.
const MAX_SAMPLES: usize = 10 * 3600 * 240;

/// The raw sample tables of one `stbl`.
#[derive(Default)]
pub(super) struct SampleTables<'a> {
    stsd: &'a [u8],
    stts: &'a [u8],
    ctts: Option<&'a [u8]>,
    stss: Option<&'a [u8]>,
    stsc: &'a [u8],
    stsz: &'a [u8],
    chunk_offsets: Option<(&'a [u8], bool)>,
}

impl<'a> SampleTables<'a> {
    pub(super) fn parse(stbl: &'a [u8]) -> Result<Self> {
        let mut t = Self::default();
        for child in children(stbl) {
            let (kind, body) = child?;
            match &kind {
                b"stsd" => t.stsd = body,
                b"stts" => t.stts = body,
                b"ctts" => t.ctts = Some(body),
                b"stss" => t.stss = Some(body),
                b"stsc" => t.stsc = body,
                b"stsz" => t.stsz = body,
                b"stco" => t.chunk_offsets = Some((body, false)),
                b"co64" => t.chunk_offsets = Some((body, true)),
                _ => {}
            }
        }
        Ok(t)
    }

    /// The first sample entry: its type and body.
    pub(super) fn entry(&self) -> Result<(FourCc, &'a [u8])> {
        let mut r = Reader::new(self.stsd);
        r.full_header()?;
        r.u32()?; // entry_count
        children(r.rest()).next().ok_or(MediaError::Malformed("stsd without an entry"))?
    }

    /// Every sample with its file offset, size, pts and sync flag (empty for fragmented files).
    pub(super) fn samples(&self, video: bool) -> Result<Vec<SampleInfo>> {
        if self.stsz.is_empty() {
            return Ok(Vec::new());
        }
        let sizes = parse_stsz(self.stsz)?;
        let mut samples = Vec::with_capacity(sizes.len());
        let mut deltas = Runs::parse(self.stts)?;
        let mut offsets = self.ctts.map(Runs::parse).transpose()?;
        let mut dts: i64 = 0;
        // Without `stss` every sample is a sync sample (8.6.2.1).
        let all_sync = self.stss.is_none() || !video;
        for size in &sizes {
            let duration = deltas.value().ok_or(MediaError::Malformed("stts shorter than stsz"))?;
            let offset =
                offsets.as_mut().and_then(Runs::value).map_or(0, |o| i64::from(o.cast_signed()));
            samples.push(SampleInfo {
                offset: 0,
                size: *size,
                pts: dts + offset,
                duration,
                keyframe: all_sync,
            });
            dts += i64::from(duration);
        }
        self.place_chunks(&mut samples)?;
        if let Some(stss) = self.stss.filter(|_| !all_sync) {
            let mut r = Reader::new(stss);
            r.full_header()?;
            for _ in 0..r.count(4)? {
                let number =
                    usize::try_from(r.u32()?).map_err(|_| MediaError::Malformed("stss"))?;
                let sample = number.checked_sub(1).and_then(|i| samples.get_mut(i));
                sample.ok_or(MediaError::Malformed("stss sample number"))?.keyframe = true;
            }
        }
        Ok(samples)
    }

    /// Fills every sample's file offset from `stsc` and `stco`/`co64`.
    fn place_chunks(&self, samples: &mut [SampleInfo]) -> Result<()> {
        let (body, wide) = self.chunk_offsets.ok_or(MediaError::Malformed("no chunk offsets"))?;
        let mut r = Reader::new(body);
        r.full_header()?;
        let chunks = r.count(if wide { 8 } else { 4 })?;
        let mut stsc = Reader::new(self.stsc);
        stsc.full_header()?;
        let entries = stsc.count(12)?;
        let mut runs = Vec::with_capacity(entries);
        for _ in 0..entries {
            runs.push((stsc.u32()?, stsc.u32()?));
            stsc.u32()?; // sample_description_index
        }
        let mut sample = 0;
        for chunk in 0..chunks {
            let mut offset = if wide { r.u64()? } else { u64::from(r.u32()?) };
            let number = u32::try_from(chunk + 1).unwrap_or(u32::MAX);
            let per_chunk =
                runs.iter().take_while(|(first, _)| *first <= number).last().map_or(0, |(_, n)| *n);
            for _ in 0..per_chunk {
                let Some(s) = samples.get_mut(sample) else { return Ok(()) };
                s.offset = offset;
                offset = offset.saturating_add(u64::from(s.size));
                sample += 1;
            }
        }
        if sample < samples.len() {
            return Err(MediaError::Malformed("chunks hold fewer samples than stsz"));
        }
        Ok(())
    }
}

fn parse_stsz(body: &[u8]) -> Result<Vec<u32>> {
    let mut r = Reader::new(body);
    r.full_header()?;
    let fixed = r.u32()?;
    if fixed != 0 {
        let count = usize::try_from(r.u32()?).map_err(|_| MediaError::TooLarge("stsz"))?;
        if count > MAX_SAMPLES {
            return Err(MediaError::TooLarge("sample count"));
        }
        return Ok(vec![fixed; count]);
    }
    let count = r.count(4)?;
    if count > MAX_SAMPLES {
        return Err(MediaError::TooLarge("sample count"));
    }
    (0..count).map(|_| r.u32()).collect()
}

/// A run-length table of `(count, value)` entries (`stts`, `ctts`) as a value per sample.
struct Runs<'a> {
    reader: Reader<'a>,
    left: usize,
    run_left: u32,
    value: u32,
}

impl<'a> Runs<'a> {
    fn parse(body: &'a [u8]) -> Result<Self> {
        let mut reader = Reader::new(body);
        reader.full_header()?;
        let left = reader.count(8)?;
        Ok(Self { reader, left, run_left: 0, value: 0 })
    }

    /// The next sample's value; `None` past the table's end.
    fn value(&mut self) -> Option<u32> {
        while self.run_left == 0 {
            if self.left == 0 {
                return None;
            }
            self.left -= 1;
            self.run_left = self.reader.u32().ok()?;
            self.value = self.reader.u32().ok()?;
        }
        self.run_left -= 1;
        Some(self.value)
    }
}
