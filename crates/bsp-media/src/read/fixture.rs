//! [`write_rendition`]: the test fixture as a platform's rendition, for the tests of this crate
//! and the crates above it (feature `test-support`, like `counting`). A rendition is the
//! fixture's video or its sound alone, in fragments behind a `sidx`, the layout a DASH platform streams
//! (module `sidx`): `ftyp`, `moov`, `sidx`, then `moof` and `mdat` per fragment, no `mfra`.
//!
//! The fixture is cycled to the length asked: its 90 frames start on a keyframe, so a cycle
//! decodes to the same pictures as the first, and frame `n` shows what fixture frame `n % 90`
//! does. The sound cycles its AAC packets on one continuous timeline.

use std::fs;
use std::path::Path;

use crate::error::{MediaError, Result};
use crate::read::Mp4File;
use crate::test_support::{AAC_FRAME, FPS, FRAMES, PRIMING, fixture};
use crate::track::Sample;
use crate::write::{Durability, FragmentWriter};

/// Which half of a clip a rendition holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    Video,
    Audio,
}

/// Writes `half` of the fixture, cycled `cycles` times (3 s each), as a rendition at `path`
/// (module doc). Its fragments are the writer's: one per GOP for the video, one per second for
/// the sound.
pub fn write_rendition(path: &Path, half: Half, cycles: usize) -> Result<()> {
    let fx = fixture();
    let plain = path.with_extension("plain.mp4");
    let spec = match half {
        Half::Video => fx.video.clone(),
        Half::Audio => fx.audio.clone(),
    };
    let mut writer = FragmentWriter::create(
        &plain,
        std::slice::from_ref(&spec),
        Durability::ProcessCrash,
        None,
    )?;
    match half {
        Half::Video => {
            let ticks = fx.frame_ticks();
            for n in 0..FRAMES * cycles {
                let at = n % FRAMES;
                let (Some(data), Some(&keyframe)) = (fx.frames.get(at), fx.keyframes.get(at))
                else {
                    continue;
                };
                let pts = i64::try_from(n).unwrap_or(i64::MAX) * ticks;
                let duration = u32::try_from(ticks).unwrap_or(u32::MAX);
                writer.push(0, Sample { data, pts, duration, keyframe })?;
            }
        }
        Half::Audio => {
            let seconds = u64::try_from(FRAMES * cycles).unwrap_or(0) / u64::from(FPS);
            let packets = seconds * 48_000 / u64::from(AAC_FRAME) + 2;
            for (n, data) in (0..packets).zip(fx.aac.iter().cycle()) {
                let pts = i64::try_from(n).unwrap_or(i64::MAX) * i64::from(AAC_FRAME)
                    - i64::from(PRIMING);
                writer.push(0, Sample { data, pts, duration: AAC_FRAME, keyframe: true })?;
            }
        }
    }
    writer.finish()?;
    let bytes = fs::read(&plain).map_err(|error| MediaError::io("read", &plain, error))?;
    let _gone = fs::remove_file(&plain);
    let indexed = with_index(&bytes)?;
    fs::write(path, indexed).map_err(|error| MediaError::io("write", path, error))
}

/// `bytes` of a fragmented file of one track with a `sidx` after its `moov`, without its
/// `mfra` (the writer's `tfhd` takes offsets from each `moof`, so nothing else moves).
fn with_index(bytes: &[u8]) -> Result<Vec<u8>> {
    let boxes = top_level(bytes);
    let file =
        Mp4File::from_source(Box::new(crate::read::CountingSource::new(bytes.to_vec(), "x")))?;
    let track = file.track(0).ok_or(MediaError::InvalidInput("a rendition has a track"))?;
    let moofs: Vec<usize> =
        boxes.iter().filter(|(_, _, kind)| kind == b"moof").map(|(at, _, _)| *at).collect();
    // A fragment runs from its moof to the next moof, or to the mfra after the last.
    let end_of_media =
        boxes.iter().find(|(_, _, kind)| kind == b"mfra").map_or(bytes.len(), |(at, _, _)| *at);
    let mut references = Vec::new();
    for (index, start) in moofs.iter().enumerate() {
        let end = moofs.get(index + 1).copied().unwrap_or(end_of_media);
        let (from, to) = (u64::try_from(*start).unwrap_or(0), u64::try_from(end).unwrap_or(0));
        let duration: u64 = track
            .samples
            .iter()
            .filter(|sample| (from..to).contains(&sample.offset))
            .map(|sample| u64::from(sample.duration))
            .sum();
        references.push((end - start, duration));
    }
    let first = track.samples.first().map_or(0, |sample| sample.pts);
    let sidx = sidx_box(track.timescale(), first, &references);
    let moov_end = boxes
        .iter()
        .find(|(_, _, kind)| kind == b"moov")
        .map(|(at, size, _)| at + size)
        .ok_or(MediaError::Malformed("no moov"))?;
    let media = moofs.first().copied().unwrap_or(moov_end);
    let mut out = Vec::with_capacity(bytes.len() + sidx.len());
    out.extend_from_slice(bytes.get(..moov_end).unwrap_or_default());
    out.extend_from_slice(&sidx);
    out.extend_from_slice(bytes.get(media..end_of_media).unwrap_or_default());
    Ok(out)
}

/// A version-1 `sidx` for track 1 whose subsegments follow it at once.
fn sidx_box(timescale: u32, earliest: i64, references: &[(usize, u64)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&0x0100_0000_u32.to_be_bytes()); // version 1, no flags
    body.extend_from_slice(&1_u32.to_be_bytes());
    body.extend_from_slice(&timescale.to_be_bytes());
    body.extend_from_slice(&u64::try_from(earliest).unwrap_or(0).to_be_bytes());
    body.extend_from_slice(&0_u64.to_be_bytes()); // first_offset
    body.extend_from_slice(&0_u16.to_be_bytes());
    body.extend_from_slice(&u16::try_from(references.len()).unwrap_or(u16::MAX).to_be_bytes());
    for (size, duration) in references {
        body.extend_from_slice(&u32::try_from(*size).unwrap_or(u32::MAX).to_be_bytes());
        body.extend_from_slice(&u32::try_from(*duration).unwrap_or(u32::MAX).to_be_bytes());
        body.extend_from_slice(&0x9000_0000_u32.to_be_bytes()); // starts with SAP of type 1
    }
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&u32::try_from(body.len() + 8).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(b"sidx");
    out.extend_from_slice(&body);
    out
}

/// The top-level boxes of `bytes`: offset, size and type.
fn top_level(bytes: &[u8]) -> Vec<(usize, usize, [u8; 4])> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(head) = bytes.get(at..at + 8) {
        let (size, kind) = head.split_at(4);
        let size = u32::from_be_bytes(size.try_into().unwrap_or_default());
        let size = usize::try_from(size).unwrap_or(0);
        let Ok(kind) = <[u8; 4]>::try_from(kind) else { break };
        if size < 8 {
            break;
        }
        out.push((at, size, kind));
        at += size;
    }
    out
}
