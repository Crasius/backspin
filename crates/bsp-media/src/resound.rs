//! A copy of a clip in which one sound track has other sound ([`resound`]); every other track is
//! copied as it is, and nothing moves in time.
//!
//! The track's sound comes out as the player hears it and goes back frame by frame: the caller
//! gets all of its decoded samples ([`sound`]) and gives one AAC frame for each it had.

use std::path::Path;

use bsp_model::clip::AudioTrackKind;

use crate::error::{MediaError, Result};
use crate::read::{Mp4File, Track};
use crate::track::{MediaTime, TrackSpec};
use crate::write::{ClipSummary, SampleMeta, SampleSource, TrackInput, Window, write_mp4};
use crate::{AudioDecoder, AudioSpec};

/// A sound track decoded: interleaved samples of all its frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub samples: Vec<f32>,
    pub channels: u8,
    pub sample_rate: u32,
}

/// The first track of `kind` in `file` with its place.
fn of_kind(file: &Mp4File, kind: AudioTrackKind) -> Result<(usize, &Track, &AudioSpec)> {
    let mut tracks = file.audio_tracks().filter_map(|index| {
        let track = file.track(index)?;
        Some((index, track, track.spec.as_audio()?))
    });
    tracks.find(|(_, _, spec)| spec.kind == kind).ok_or(MediaError::Unsupported("no such track"))
}

/// The sound of the first track of `kind` in the file at `src`.
pub fn sound(src: &Path, kind: AudioTrackKind) -> Result<Sound> {
    let file = Mp4File::open(src)?;
    let (index, track, spec) = of_kind(&file, kind)?;
    let mut decoder = AudioDecoder::new(spec)?;
    let (mut packet, mut frame, mut samples) = (Vec::new(), Vec::new(), Vec::new());
    for at in 0..track.samples.len() {
        file.read_sample(index, at, &mut packet)?;
        decoder.decode(&packet, &mut frame)?;
        samples.extend_from_slice(&frame);
    }
    Ok(Sound { samples, channels: spec.channels(), sample_rate: spec.sample_rate() })
}

/// Writes the clip at `src` into `dst` with `frames` as the AAC frames of the first track of
/// `kind`, whose decoder configuration is `asc`; frames past the track's own are left out.
pub fn resound(
    src: &Path,
    dst: &Path,
    kind: AudioTrackKind,
    (asc, frames): (&[u8], &[Vec<u8>]),
) -> Result<ClipSummary> {
    let file = Mp4File::open(src)?;
    let (changed, track, _) = of_kind(&file, kind)?;
    if frames.len() < track.samples.len() {
        return Err(MediaError::InvalidInput("fewer frames than the track had"));
    }
    let new = TrackSpec::Audio(AudioSpec::new(kind, asc, 0)?);
    let mut inputs = Vec::with_capacity(file.tracks().len());
    for (index, track) in file.tracks().iter().enumerate() {
        let size = |at: usize, own: u32| {
            let frame = (index == changed).then(|| frames.get(at)).flatten();
            frame.map_or(Ok(own), |frame| {
                u32::try_from(frame.len()).map_err(|_| MediaError::InvalidInput("a frame's size"))
            })
        };
        let meta = |(at, sample): (usize, &crate::SampleInfo)| {
            Ok(SampleMeta {
                size: size(at, sample.size)?,
                pts: sample.pts + track.shift(),
                duration: sample.duration,
                keyframe: sample.keyframe,
            })
        };
        inputs.push(TrackInput {
            spec: if index == changed { &new } else { &track.spec },
            samples: track.samples.iter().enumerate().map(meta).collect::<Result<_>>()?,
            content_start: 0,
            content_end: i64::MAX,
        });
    }
    let video = file.video_track().and_then(|index| file.track(index));
    let video = video.ok_or(MediaError::NoVideo)?;
    let (start, end) = video.presented_range();
    let window = Window {
        start: MediaTime::new(0, video.timescale()),
        end: MediaTime::new(end - start, video.timescale()),
    };
    let mut source = Swapped { file: &file, changed, frames, buf: Vec::new() };
    write_mp4(dst, &inputs, Some(window), None, &mut source)
}

struct Swapped<'a> {
    file: &'a Mp4File,
    changed: usize,
    frames: &'a [Vec<u8>],
    buf: Vec<u8>,
}

impl SampleSource for Swapped<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> Result<&[u8]> {
        if track == self.changed {
            return self
                .frames
                .get(sample)
                .map_or(Err(MediaError::InvalidInput("sample index")), |frame| {
                    Ok(frame.as_slice())
                });
        }
        self.file.read_sample(track, sample, &mut self.buf)?;
        Ok(&self.buf)
    }
}
