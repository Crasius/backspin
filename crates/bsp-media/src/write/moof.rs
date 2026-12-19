//! Movie fragment boxes (ISO/IEC 14496-12, 8.8): `moof` with one `traf` per track that has
//! samples in the fragment, and the closing `mfra` random-access index.

use crate::boxes::BoxBuf;
use crate::error::{MediaError, Result};

/// `tfhd` flags: `default-base-is-moof` and `default-sample-flags-present`.
const TFHD_FLAGS: u32 = 0x02_0000 | 0x00_0020;
/// `trun` flags: data offset, per-sample duration and size; video adds per-sample flags.
const TRUN_FLAGS: u32 = 0x00_0001 | 0x00_0100 | 0x00_0200;
const TRUN_SAMPLE_FLAGS: u32 = 0x00_0400;
/// Sample flags (8.8.3.1): depends on no other sample, a sync sample.
pub(crate) const SYNC_FLAGS: u32 = 0x0200_0000;
/// Depends on others and `sample_is_non_sync_sample`.
pub(crate) const NON_SYNC_FLAGS: u32 = 0x0101_0000;

/// One track's run in the fragment.
pub(crate) struct TrafRun<'a> {
    pub track_id: u32,
    /// Decode time of the first sample, track ticks since the track's media origin.
    pub decode_time: u64,
    pub durations: &'a [u32],
    pub sizes: &'a [u32],
    /// Per-sample sync flags for video; `None` marks every sample a sync sample (audio).
    pub keyframes: Option<&'a [bool]>,
}

/// Writes `moof` for `runs` whose data follows in this order right after the `moof` and an
/// 8-byte `mdat` header; patches each `trun.data_offset` once the `moof` size is known.
pub(crate) fn write_moof<'a>(
    out: &mut BoxBuf,
    sequence: u32,
    runs: impl Iterator<Item = TrafRun<'a>>,
) -> Result<()> {
    let start = out.len();
    let moof = out.open(*b"moof");
    let mfhd = out.open_full(*b"mfhd", 0, 0);
    out.u32(sequence);
    out.close(mfhd)?;
    // (offset of the data_offset field, bytes of this run's data)
    let mut offsets: [(usize, u64); 4] = [(0, 0); 4];
    let mut count = 0;
    for run in runs {
        let slot =
            offsets.get_mut(count).ok_or(MediaError::InvalidInput("more than four tracks"))?;
        *slot = write_traf(out, &run)?;
        count += 1;
    }
    out.close(moof)?;
    let moof_len = u64::try_from(out.len() - start).unwrap_or(u64::MAX);
    let mut data_offset = moof_len + 8;
    for (at, bytes) in offsets.iter().take(count) {
        let value = u32::try_from(data_offset).map_err(|_| MediaError::TooLarge("fragment"))?;
        out.patch_u32(*at, value)?;
        data_offset += bytes;
    }
    Ok(())
}

fn write_traf(out: &mut BoxBuf, run: &TrafRun<'_>) -> Result<(usize, u64)> {
    let traf = out.open(*b"traf");
    let tfhd = out.open_full(*b"tfhd", 0, TFHD_FLAGS);
    out.u32(run.track_id);
    out.u32(if run.keyframes.is_some() { NON_SYNC_FLAGS } else { SYNC_FLAGS });
    out.close(tfhd)?;
    let tfdt = out.open_full(*b"tfdt", 1, 0);
    out.u64(run.decode_time);
    out.close(tfdt)?;
    let flags = TRUN_FLAGS | if run.keyframes.is_some() { TRUN_SAMPLE_FLAGS } else { 0 };
    let trun = out.open_full(*b"trun", 0, flags);
    out.u32(u32::try_from(run.sizes.len()).map_err(|_| MediaError::TooLarge("trun"))?);
    let data_offset_at = out.len();
    out.u32(0); // patched by write_moof
    for (i, (duration, size)) in run.durations.iter().zip(run.sizes).enumerate() {
        out.u32(*duration);
        out.u32(*size);
        if let Some(keyframes) = run.keyframes {
            let key = keyframes.get(i).copied().unwrap_or(false);
            out.u32(if key { SYNC_FLAGS } else { NON_SYNC_FLAGS });
        }
    }
    out.close(trun)?;
    out.close(traf)?;
    let bytes = run.sizes.iter().map(|s| u64::from(*s)).sum();
    Ok((data_offset_at, bytes))
}

/// One random-access point: a fragment whose run of this track starts with a sync sample.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AccessPoint {
    /// The sample's presentation time in track ticks (its decode time; no B-frames).
    pub time: u64,
    pub moof_offset: u64,
    /// 1-based index of the track's `traf` in that `moof`.
    pub traf_number: u8,
}

/// Writes `mfra` with one `tfra` per track and the closing `mfro`.
#[expect(clippy::similar_names, reason = "the bindings are named after the box types they open")]
pub(crate) fn write_mfra<'a>(
    out: &mut BoxBuf,
    tracks: impl Iterator<Item = (u32, &'a [AccessPoint])>,
) -> Result<()> {
    let start = out.len();
    let mfra = out.open(*b"mfra");
    for (track_id, points) in tracks {
        let tfra = out.open_full(*b"tfra", 1, 0);
        out.u32(track_id);
        out.u32(0); // traf, trun and sample numbers are one byte each
        out.u32(u32::try_from(points.len()).map_err(|_| MediaError::TooLarge("tfra"))?);
        for point in points {
            out.u64(point.time);
            out.u64(point.moof_offset);
            out.u8(point.traf_number);
            out.u8(1); // trun_number
            out.u8(1); // sample_number
        }
        out.close(tfra)?;
    }
    let mfro = out.open_full(*b"mfro", 0, 0);
    let size_at = out.len();
    out.u32(0);
    out.close(mfro)?;
    out.close(mfra)?;
    let size = u32::try_from(out.len() - start).map_err(|_| MediaError::TooLarge("mfra"))?;
    out.patch_u32(size_at, size)
}
