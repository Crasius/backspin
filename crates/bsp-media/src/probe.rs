//! [`probe`]: what the library scan needs from a video file, in the shared vocabulary of
//! `bsp_model::clip`, without decoding anything.

use std::path::Path;

use bsp_model::clip::{AudioTrackInfo, VideoInfo};
use bsp_model::time::{HNS_PER_SEC, TimeSpan};
use bsp_model::units::{Bitrate, ByteSize};

use crate::error::Result;
use crate::read::Mp4File;

/// The SMPTE ST 2084 (PQ) transfer characteristic.
const TRANSFER_PQ: u8 = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipProbe {
    /// The presented duration.
    pub duration: TimeSpan,
    pub video: Option<VideoInfo>,
    /// Presented video frames.
    pub frames: usize,
    pub audio: Vec<AudioTrackInfo>,
    pub size: ByteSize,
    /// A fragmented recording (possibly still being written or cut by a crash).
    pub fragmented: bool,
    /// A torn tail was dropped while reading (module `read`).
    pub truncated: bool,
}

pub fn probe(path: &Path) -> Result<ClipProbe> {
    let file = Mp4File::open(path)?;
    let duration = file.duration();
    let mut frames = 0;
    let video = file.video_track().and_then(|i| file.track(i)).and_then(|track| {
        let spec = track.spec.as_video()?;
        let (start, end) = track.presented_range();
        frames = track.samples.iter().filter(|s| s.pts >= start && s.pts < end).count();
        let bytes: u64 = track.samples.iter().map(|s| u64::from(s.size)).sum();
        let hns = track.spec.span(track.media_end()).as_hns().max(1);
        let bps = u128::from(bytes) * 8 * u128::from(HNS_PER_SEC.unsigned_abs())
            / u128::from(hns.unsigned_abs());
        let info = spec.config.info();
        let pq = info.color.is_some_and(|c| c.transfer == TRANSFER_PQ);
        Some(VideoInfo {
            codec: spec.config.codec(),
            width: spec.width,
            height: spec.height,
            frame_rate: spec.frame_rate,
            bitrate: Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX)),
            hdr: pq || info.bit_depth > 8,
        })
    });
    let audio = file
        .audio_tracks()
        .filter_map(|i| file.track(i)?.spec.as_audio())
        .map(|a| AudioTrackInfo {
            kind: a.kind,
            sample_rate: a.sample_rate(),
            channels: a.channels(),
        })
        .collect();
    Ok(ClipProbe {
        duration,
        video,
        frames,
        audio,
        size: ByteSize::from_bytes(file.file_size()),
        fragmented: file.is_fragmented(),
        truncated: file.truncated(),
    })
}
