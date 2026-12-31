//! The encoded video of an export between the encoder and the file: a temp file beside the
//! destination.
//!
//! The writer needs every sample's size before it writes the first byte (`moov` comes before
//! `mdat`, so the clip starts playing at once), and the encoder says a frame's size only when
//! it is encoded. The packets of a two minute clip are hundreds of megabytes, so they wait on
//! the disk, not in memory: written in encode order as the samples the file stores
//! (`bsp_media::codec::sample_of`), read back one at a time when the file is written. The
//! drive holds the video twice for that moment, so there has to be room for both before the work
//! begins ([`has_room`]). The temp file goes when the spool drops, and with the program
//! ([`Unfinished`]): it never becomes a file that stays.

use std::fs::OpenOptions;
use std::io::{self, BufWriter, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;

use bsp_media::codec::{Units, sample_of};
use bsp_model::clip::VideoCodec;
use bsp_model::unfinished::Unfinished;
use bsp_model::units::ByteSize;

use super::ExportError;
use super::fit::Target;

/// Fails as a full drive when `free` is too little for the file `target` plans and its spool. At a
/// constant quality nobody knows the size before, and a drive that does not say what it has shows it
/// when it is written.
pub(crate) fn has_room(target: &Target, free: io::Result<ByteSize>) -> Result<(), ExportError> {
    let planned = target.plan.bytes.as_bytes().saturating_mul(2);
    if target.quality.is_none() && free.is_ok_and(|free| free.as_bytes() < planned) {
        return Err(ExportError::Write(io::ErrorKind::StorageFull.into()));
    }
    Ok(())
}

/// One spooled sample: where it lies and whether it is a keyframe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spooled {
    pub offset: u64,
    pub size: u32,
    pub keyframe: bool,
}

/// The spool while the encoder fills it (module doc).
pub(crate) struct Spool {
    out: BufWriter<Unfinished>,
    codec: VideoCodec,
    samples: Vec<Spooled>,
    bytes: u64,
    units: Units,
}

impl Spool {
    /// A new spool beside `destination`, for the packets of `codec` and about `frames` of them.
    pub(crate) fn create(destination: &Path, codec: VideoCodec, frames: usize) -> io::Result<Self> {
        let file = Unfinished::beside(destination, &mut OpenOptions::new())?;
        Ok(Self {
            out: BufWriter::with_capacity(1 << 20, file),
            codec,
            samples: Vec::with_capacity(frames),
            bytes: 0,
            units: Units::default(),
        })
    }

    /// Appends one encoded frame as the encoder wrote it.
    pub(crate) fn push(&mut self, packet: &[u8], keyframe: bool) -> io::Result<()> {
        let sample = sample_of(self.codec, packet, &mut self.units);
        let size = u32::try_from(sample.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a frame above 4 GiB"))?;
        let (out, mut written) = (&mut self.out, Ok(()));
        sample.each(|part| {
            if written.is_ok() {
                written = out.write_all(part);
            }
        });
        written?;
        self.samples.push(Spooled { offset: self.bytes, size, keyframe });
        self.bytes += u64::from(size);
        Ok(())
    }

    /// Ends the writing; the samples can be read back from here.
    pub(crate) fn finish(self) -> io::Result<SpoolReader> {
        let Self { out, samples, .. } = self;
        let file = out.into_inner().map_err(io::IntoInnerError::into_error)?;
        Ok(SpoolReader { file, samples, at: None, buf: Vec::new() })
    }
}

/// The spool while the file is written from it.
pub(crate) struct SpoolReader {
    file: Unfinished,
    samples: Vec<Spooled>,
    /// The offset the file stands at, while it is known.
    at: Option<u64>,
    buf: Vec<u8>,
}

impl SpoolReader {
    pub(crate) fn samples(&self) -> &[Spooled] {
        &self.samples
    }

    pub(crate) fn path(&self) -> &Path {
        self.file.path()
    }

    /// The bytes of every sample together: the encoded video's size in the new file.
    pub(crate) fn bytes(&self) -> u64 {
        self.samples.last().map_or(0, |last| last.offset + u64::from(last.size))
    }

    /// The bytes of sample `index`.
    pub(crate) fn read(&mut self, index: usize) -> io::Result<&[u8]> {
        let sample = self
            .samples
            .get(index)
            .copied()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no such sample"))?;
        let mut file = self.file.file();
        if self.at != Some(sample.offset) {
            file.seek(SeekFrom::Start(sample.offset))?;
        }
        self.at = None;
        self.buf.resize(sample.size as usize, 0);
        file.read_exact(&mut self.buf)?;
        self.at = Some(sample.offset + u64::from(sample.size));
        Ok(&self.buf)
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;
    use bsp_testkit::killed::{at_work, killed_at_work, part, work_dir};

    use super::*;

    #[test]
    #[ignore = "a part of the test after it, which starts it"]
    fn has_a_spool_until_it_is_killed() {
        let clip = work_dir().join("clip.mp4");
        let mut spool = Spool::create(&clip, VideoCodec::Hevc, 1).unwrap();
        spool.push(&[0, 0, 0, 1, 0x26, 1, 2, 3], true).unwrap();
        let _reader = spool.finish().unwrap();
        at_work();
    }

    /// Regression: the encoded video of a worker that died stayed beside the clip.
    #[test]
    fn a_worker_that_dies_leaves_no_spool() {
        let dir = TempDir::new("export-spool-killed");
        let test = "export::spool::tests::has_a_spool_until_it_is_killed";
        assert_eq!(killed_at_work(&mut part(test, dir.path()), || dir.names().len()), 1);
        assert_eq!(dir.names(), [""; 0]);
    }

    #[test]
    fn samples_read_back_in_any_order_and_the_temp_file_goes_with_the_spool() {
        let dir = TempDir::new("export-spool");
        let destination = dir.join("clip.mp4");
        let mut spool = Spool::create(&destination, VideoCodec::Hevc, 3).unwrap();
        // Annex B frames: the spool stores them as MP4 samples, a length before each unit.
        let frames: [&[u8]; 3] =
            [&[0, 0, 0, 1, 0x26, 1, 2, 3], &[0, 0, 0, 1, 0x02, 9], &[0, 0, 0, 1, 0x02, 7, 7]];
        for (index, frame) in frames.iter().enumerate() {
            spool.push(frame, index == 0).unwrap();
        }
        let mut reader = spool.finish().unwrap();
        assert_eq!(reader.samples().len(), 3);
        let path = reader.path().to_path_buf();
        assert!(path.exists() && path.parent() == destination.parent());
        assert_eq!(reader.samples()[0], Spooled { offset: 0, size: 8, keyframe: true });
        assert_eq!(reader.bytes(), 8 + 6 + 7);
        assert_eq!(reader.read(2).unwrap(), [0, 0, 0, 3, 0x02, 7, 7]);
        assert_eq!(reader.read(0).unwrap(), [0, 0, 0, 4, 0x26, 1, 2, 3]);
        assert_eq!(reader.read(1).unwrap(), [0, 0, 0, 2, 0x02, 9]);
        assert!(reader.read(3).is_err());
        drop(reader);
        assert!(!path.exists(), "the temp file is gone");
    }
}
