//! Parses one `moof` (ISO/IEC 14496-12, 8.8) into samples with absolute file offsets. The
//! caller keeps a fragment only when all its sample bytes lie inside the file, which is how a
//! recording cut mid-write still opens to its last whole fragment (PL-08).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::boxes::{Reader, children};
use crate::error::{MediaError, Result};
use crate::read::SampleInfo;
use crate::read::moov::{TrackInfo, TrexDefaults};

const TFHD_BASE_DATA_OFFSET: u32 = 0x00_0001;
const TFHD_DESCRIPTION_INDEX: u32 = 0x00_0002;
const TFHD_DEFAULT_DURATION: u32 = 0x00_0008;
const TFHD_DEFAULT_SIZE: u32 = 0x00_0010;
const TFHD_DEFAULT_FLAGS: u32 = 0x00_0020;
const TRUN_DATA_OFFSET: u32 = 0x00_0001;
const TRUN_FIRST_FLAGS: u32 = 0x00_0004;
const TRUN_DURATION: u32 = 0x00_0100;
const TRUN_SIZE: u32 = 0x00_0200;
const TRUN_FLAGS: u32 = 0x00_0400;
const TRUN_CTS: u32 = 0x00_0800;
const NON_SYNC: u32 = 0x0001_0000;

/// Where each track's media timeline stands between fragments.
pub(crate) struct Cursor {
    /// Decode time after each track's last parsed sample.
    pub next_decode: Vec<i64>,
}

/// The samples of one `moof` at file offset `moof_offset`, as `(track index, sample)`.
pub(crate) fn parse_moof(
    body: &[u8],
    moof_offset: u64,
    tracks: &[TrackInfo],
    cursor: &mut Cursor,
) -> Result<Vec<(usize, SampleInfo)>> {
    let mut out = Vec::new();
    for child in children(body) {
        let (kind, body) = child?;
        if &kind == b"traf" {
            parse_traf(body, moof_offset, tracks, cursor, &mut out)?;
        }
    }
    Ok(out)
}

struct TrafDefaults {
    track: usize,
    base: u64,
    duration: u32,
    size: u32,
    flags: u32,
}

fn parse_traf(
    body: &[u8],
    moof_offset: u64,
    tracks: &[TrackInfo],
    cursor: &mut Cursor,
    out: &mut Vec<(usize, SampleInfo)>,
) -> Result<()> {
    let mut defaults: Option<TrafDefaults> = None;
    let mut decode: Option<i64> = None;
    let mut next_offset: Option<u64> = None;
    for child in children(body) {
        let (kind, body) = child?;
        match &kind {
            b"tfhd" => defaults = parse_tfhd(body, moof_offset, tracks)?,
            b"tfdt" => {
                let mut r = Reader::new(body);
                let (version, _) = r.full_header()?;
                let time = if version == 1 { r.u64()? } else { u64::from(r.u32()?) };
                decode = Some(i64::try_from(time).map_err(|_| MediaError::Malformed("tfdt"))?);
            }
            b"trun" => {
                // A traf of a track we skipped (another codec) has no defaults.
                let Some(d) = &defaults else { continue };
                let slot =
                    cursor.next_decode.get_mut(d.track).ok_or(MediaError::Malformed("track"))?;
                let start = decode.unwrap_or(*slot);
                let run = parse_trun(body, d, next_offset.unwrap_or(d.base), start, out)?;
                next_offset = Some(run.0);
                decode = Some(run.1);
                *slot = run.1;
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_tfhd(body: &[u8], moof_offset: u64, tracks: &[TrackInfo]) -> Result<Option<TrafDefaults>> {
    let mut r = Reader::new(body);
    let (_, flags) = r.full_header()?;
    let id = r.u32()?;
    let Some(track) = tracks.iter().position(|t| t.id == id) else { return Ok(None) };
    let trex = tracks.get(track).map_or_else(TrexDefaults::default, |t| t.defaults);
    let base = if flags & TFHD_BASE_DATA_OFFSET != 0 { r.u64()? } else { moof_offset };
    if flags & TFHD_DESCRIPTION_INDEX != 0 {
        r.u32()?;
    }
    let duration = if flags & TFHD_DEFAULT_DURATION != 0 { r.u32()? } else { trex.duration };
    let size = if flags & TFHD_DEFAULT_SIZE != 0 { r.u32()? } else { trex.size };
    let sample_flags = if flags & TFHD_DEFAULT_FLAGS != 0 { r.u32()? } else { trex.flags };
    Ok(Some(TrafDefaults { track, base, duration, size, flags: sample_flags }))
}

/// Appends the run's samples; returns the file offset and decode time after its last sample.
fn parse_trun(
    body: &[u8],
    defaults: &TrafDefaults,
    data_start: u64,
    decode_start: i64,
    out: &mut Vec<(usize, SampleInfo)>,
) -> Result<(u64, i64)> {
    let mut r = Reader::new(body);
    let (version, flags) = r.full_header()?;
    let per_sample = [TRUN_DURATION, TRUN_SIZE, TRUN_FLAGS, TRUN_CTS]
        .iter()
        .filter(|f| flags & **f != 0)
        .count();
    let count = r.count(per_sample * 4)?;
    let mut offset = if flags & TRUN_DATA_OFFSET != 0 {
        let relative = i64::from(r.i32()?);
        defaults
            .base
            .checked_add_signed(relative)
            .ok_or(MediaError::Malformed("trun data offset"))?
    } else {
        data_start
    };
    let first_flags = if flags & TRUN_FIRST_FLAGS != 0 { Some(r.u32()?) } else { None };
    let mut decode = decode_start;
    for i in 0..count {
        let duration = if flags & TRUN_DURATION != 0 { r.u32()? } else { defaults.duration };
        let size = if flags & TRUN_SIZE != 0 { r.u32()? } else { defaults.size };
        let mut sample_flags = if flags & TRUN_FLAGS != 0 { r.u32()? } else { defaults.flags };
        if i == 0
            && let Some(first) = first_flags
        {
            sample_flags = first;
        }
        let cts = if flags & TRUN_CTS == 0 {
            0
        } else if version == 0 {
            i64::from(r.u32()?)
        } else {
            i64::from(r.i32()?)
        };
        let keyframe = sample_flags & NON_SYNC == 0;
        out.push((
            defaults.track,
            SampleInfo { offset, size, pts: decode + cts, duration, keyframe },
        ));
        offset = offset.saturating_add(u64::from(size));
        decode = decode.saturating_add(i64::from(duration));
    }
    Ok((offset, decode))
}
