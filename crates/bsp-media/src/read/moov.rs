//! Parses `moov` into track descriptions and, for non-fragmented files, full sample tables
//! (ISO/IEC 14496-12, 8.2 to 8.8). Tracks of other codecs or kinds are skipped, not errors:
//! a file may carry a timecode or chapter track we do not need.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::units::FrameRate;

use crate::boxes::{FourCc, Reader, children};
use crate::codec::VideoConfig;
use crate::codec::av1::Av1Config;
use crate::codec::nal::NalConfig;
use crate::edit::Edit;
use crate::error::{MediaError, Result};
use crate::read::SampleInfo;
use crate::read::esds::audio_specific_config;
use crate::read::stbl::SampleTables;
use crate::track::{AudioSpec, TrackSpec, VideoSpec};
use crate::write::moov::AUDIO_HANDLERS;
use crate::write::sample_entry::entry_codes;

pub(crate) struct MovieInfo {
    pub timescale: u32,
    pub fragmented: bool,
    pub tracks: Vec<TrackInfo>,
}

pub(crate) struct TrackInfo {
    pub id: u32,
    pub spec: TrackSpec,
    pub edit: Edit,
    pub samples: Vec<SampleInfo>,
    pub defaults: TrexDefaults,
}

/// A track's `trex` sample defaults, for fragments whose `tfhd` and `trun` leave fields out.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TrexDefaults {
    pub duration: u32,
    pub size: u32,
    pub flags: u32,
}

pub(crate) fn parse_moov(body: &[u8]) -> Result<MovieInfo> {
    let mut timescale = 0;
    let mut fragmented = false;
    let mut tracks = Vec::new();
    let mut defaults = Vec::new();
    for child in children(body) {
        let (kind, body) = child?;
        match &kind {
            b"mvhd" => timescale = parse_mvhd(body)?,
            b"trak" => {
                if let Some(track) = parse_trak(body)? {
                    tracks.push(track);
                }
            }
            b"mvex" => {
                fragmented = true;
                defaults = parse_mvex(body)?;
            }
            _ => {}
        }
    }
    if timescale == 0 {
        return Err(MediaError::Malformed("mvhd missing or timescale 0"));
    }
    for track in &mut tracks {
        if let Some((_, d)) = defaults.iter().find(|(id, _)| *id == track.id) {
            track.defaults = *d;
        }
    }
    Ok(MovieInfo { timescale, fragmented, tracks })
}

fn parse_mvhd(body: &[u8]) -> Result<u32> {
    let mut r = Reader::new(body);
    let (version, _) = r.full_header()?;
    r.skip(if version == 1 { 16 } else { 8 })?;
    r.u32()
}

fn parse_mvex(body: &[u8]) -> Result<Vec<(u32, TrexDefaults)>> {
    let mut out = Vec::new();
    for child in children(body) {
        let (kind, body) = child?;
        if &kind == b"trex" {
            let mut r = Reader::new(body);
            r.full_header()?;
            let id = r.u32()?;
            r.u32()?; // default_sample_description_index
            out.push((id, TrexDefaults { duration: r.u32()?, size: r.u32()?, flags: r.u32()? }));
        }
    }
    Ok(out)
}

/// The boxes of one `trak` this reader needs.
#[derive(Default)]
struct TrakBoxes<'a> {
    id: u32,
    edit: Option<Edit>,
    timescale: u32,
    handler: FourCc,
    name: &'a [u8],
    stbl: &'a [u8],
}

fn parse_trak(body: &[u8]) -> Result<Option<TrackInfo>> {
    let mut boxes = TrakBoxes::default();
    for child in children(body) {
        let (kind, body) = child?;
        match &kind {
            b"tkhd" => boxes.id = parse_tkhd(body)?,
            b"edts" => boxes.edit = parse_edts(body)?,
            b"mdia" => parse_mdia(body, &mut boxes)?,
            _ => {}
        }
    }
    if boxes.timescale == 0 {
        return Err(MediaError::Malformed("mdhd missing or timescale 0"));
    }
    let tables = SampleTables::parse(boxes.stbl)?;
    let Some(spec) = sample_entry(&boxes, &tables)? else { return Ok(None) };
    let samples = tables.samples(spec.is_video())?;
    let spec = with_frame_rate(spec, &samples);
    let edit = boxes.edit.unwrap_or(Edit::IDENTITY);
    Ok(Some(TrackInfo { id: boxes.id, spec, edit, samples, defaults: TrexDefaults::default() }))
}

fn parse_tkhd(body: &[u8]) -> Result<u32> {
    let mut r = Reader::new(body);
    let (version, _) = r.full_header()?;
    r.skip(if version == 1 { 16 } else { 8 })?;
    r.u32()
}

/// `elst` in the shape this crate writes (module `edit`), `None` without one.
fn parse_edts(body: &[u8]) -> Result<Option<Edit>> {
    for child in children(body) {
        let (kind, body) = child?;
        if &kind != b"elst" {
            continue;
        }
        let mut r = Reader::new(body);
        let (version, _) = r.full_header()?;
        let count = r.count(if version == 1 { 20 } else { 12 })?;
        let mut edit = Edit::IDENTITY;
        let mut normal = 0;
        for _ in 0..count {
            let (duration, media_time) = if version == 1 {
                (r.u64()?, r.i64()?)
            } else {
                (u64::from(r.u32()?), i64::from(r.i32()?))
            };
            if r.u32()? != 0x0001_0000 {
                return Err(MediaError::Unsupported("edit rate other than 1"));
            }
            if media_time == -1 && normal == 0 {
                edit.empty = edit.empty.saturating_add(duration);
            } else if normal == 0 && media_time >= 0 {
                edit.media_time = media_time;
                edit.duration = duration;
                normal += 1;
            } else {
                return Err(MediaError::Unsupported("edit list with several edits"));
            }
        }
        return Ok(Some(edit));
    }
    Ok(None)
}

fn parse_mdia<'a>(body: &'a [u8], boxes: &mut TrakBoxes<'a>) -> Result<()> {
    for child in children(body) {
        let (kind, body) = child?;
        match &kind {
            b"mdhd" => {
                let mut r = Reader::new(body);
                let (version, _) = r.full_header()?;
                r.skip(if version == 1 { 16 } else { 8 })?;
                boxes.timescale = r.u32()?;
            }
            b"hdlr" => {
                let mut r = Reader::new(body);
                r.full_header()?;
                r.u32()?; // pre_defined
                boxes.handler = r.fourcc()?;
                r.skip(12)?;
                let name = r.rest();
                boxes.name = name.split(|b| *b == 0).next().unwrap_or_default();
            }
            b"minf" => {
                for child in children(body) {
                    let (kind, body) = child?;
                    if &kind == b"stbl" {
                        boxes.stbl = body;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The track's spec from its handler and first sample entry; `None` for codecs we skip.
fn sample_entry(boxes: &TrakBoxes<'_>, tables: &SampleTables<'_>) -> Result<Option<TrackSpec>> {
    let (kind, body) = tables.entry()?;
    let video = [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264]
        .into_iter()
        .find(|codec| entry_codes(*codec).0 == kind);
    match (&boxes.handler, &kind, video) {
        (b"vide", _, Some(codec)) => {
            let mut r = Reader::new(body);
            r.skip(24)?; // reserved, data_reference_index, pre_defined, reserved
            let width = u32::from(r.u16()?);
            let height = u32::from(r.u16()?);
            r.skip(50)?; // resolution, reserved, frame_count, compressorname, depth, pre_defined
            let record_code = entry_codes(codec).1;
            let record = children(r.rest())
                .filter_map(Result::ok)
                .find(|(k, _)| *k == record_code)
                .ok_or(MediaError::Malformed("video sample entry without its configuration"))?;
            let config = match codec {
                VideoCodec::Av1 => VideoConfig::Av1(Av1Config::from_record(record.1)?),
                VideoCodec::Hevc | VideoCodec::H264 => {
                    VideoConfig::Nal(NalConfig::from_record(codec, record.1)?)
                }
            };
            let frame_rate = FrameRate::new(0, 1);
            Ok(Some(TrackSpec::Video(VideoSpec {
                width,
                height,
                frame_rate,
                timescale: boxes.timescale,
                config,
            })))
        }
        (b"soun", b"mp4a", _) => {
            let asc = audio_specific_config(body)?;
            let kind = AUDIO_HANDLERS
                .iter()
                .find(|(_, name)| name.as_bytes() == boxes.name)
                .map_or(AudioTrackKind::Game, |(k, _)| *k);
            let spec = AudioSpec::new(kind, asc, 0)?;
            if spec.sample_rate() != boxes.timescale {
                return Err(MediaError::Unsupported("audio timescale other than its sample rate"));
            }
            Ok(Some(TrackSpec::Audio(spec)))
        }
        _ => Ok(None),
    }
}

/// Sets a video spec's frame rate from its most common sample duration.
pub(crate) fn with_frame_rate(spec: TrackSpec, samples: &[SampleInfo]) -> TrackSpec {
    let TrackSpec::Video(mut video) = spec else { return spec };
    let mut durations: Vec<u32> =
        samples.iter().take(600).map(|s| s.duration).filter(|d| *d > 0).collect();
    durations.sort_unstable();
    let mut best = (0, 0);
    for run in durations.chunk_by(|a, b| a == b) {
        if run.len() > best.1 {
            best = (run.first().copied().unwrap_or(0), run.len());
        }
    }
    if best.0 > 0 {
        let divisor = gcd(video.timescale, best.0);
        video.frame_rate = FrameRate::new(video.timescale / divisor, best.0 / divisor);
    }
    TrackSpec::Video(video)
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}
