//! The sound of a composed video: one AAC track per kind of track its parts have.
//!
//! - **Time.** A part's sound starts at the sample of its first frame, counted over all frames
//!   before it, so a hundred parts are as much in step as one. Under the cover, and under a part
//!   whose clip has no such track, the track is silent.
//! - **No clicks.** Two sounds cut against each other jump. Each part's sound comes in and goes
//!   out over [`EDGE`], too short to hear as a fade.
//! - **Memory** is the encoded tracks': at most 1.4 MB a minute each (`super::super::mix`).

use bsp_audio::{AAC_FRAME, AAC_PRIMING, AacEncoder, AudioBlock, CHANNELS, SAMPLE_RATE};
use bsp_media::{AudioSpec, MediaTime, TrackSpec};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, FrameRate, TimeBase};

use super::{Piece, Place};
use crate::export::mix::{Mixed, Voice};
use crate::export::{Control, ExportError, TOLD_EVERY};

/// How long a part's sound takes to come in and to go out (ours).
const EDGE: TimeSpan = TimeSpan::from_millis(8);
/// The new tracks' bitrate: what the recorder gives a track at most.
const BITRATE: Bitrate = Bitrate::from_kbps(192);

/// A stretch of the new file in samples: from its first to the one after its last.
type Stretch = (usize, usize);

/// The sample at which frame `frame` of a video at `rate` starts.
fn sample_at(frame: usize, rate: FrameRate) -> usize {
    let samples = frame as u128 * u128::from(rate.den) * u128::from(SAMPLE_RATE);
    let rate = u128::from(rate.num.max(1));
    usize::try_from((samples + rate / 2) / rate).unwrap_or(usize::MAX)
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few seconds")]
fn samples_in(span: TimeSpan) -> usize {
    (span.as_secs_f64() * f64::from(SAMPLE_RATE)).max(0.0) as usize
}

/// Lets the sound of the stretch come in over `into` samples and go out over `out`; `block` starts
/// at the file's sample `at`.
#[expect(clippy::cast_precision_loss, reason = "counts of samples of a few seconds")]
fn shape(block: &mut [f32], at: usize, (from, to): Stretch, (into, out): (usize, usize)) {
    for (at, frame) in (at..).zip(block.as_chunks_mut::<CHANNELS>().0) {
        let (since, left) = (at.saturating_sub(from), to.saturating_sub(at + 1));
        let rises = if since < into { since as f32 / into as f32 } else { 1.0 };
        let falls = if left < out { left as f32 / out as f32 } else { 1.0 };
        if since < into || left < out {
            for sample in frame {
                *sample *= rises * falls;
            }
        }
    }
}

/// The tracks of the new file (module doc): those of `kept` some part has, all when it names none.
/// `told` hears how much of all samples is done, about five times a second.
pub(super) fn read(
    (pieces, places, frames): (&[Piece<'_>], &[Place], usize),
    (kept, fade_out, rate): (&[AudioTrackKind], TimeSpan, FrameRate),
    (clock, control): (&dyn Clock, &Control),
    told: &mut dyn FnMut((u64, u64)),
) -> Result<Vec<Mixed>, ExportError> {
    let has = |kind: &AudioTrackKind| {
        (kept.is_empty() || kept.contains(kind))
            && pieces.iter().any(|piece| track_of(piece, *kind).is_some())
    };
    let kinds: Vec<AudioTrackKind> = AudioTrackKind::ALL.into_iter().filter(has).collect();
    let total = sample_at(frames, rate);
    let whole = (kinds.len() * total) as u64;
    let (edge, fade_out) = (samples_in(EDGE), samples_in(fade_out));
    let mut last_told = clock.now();
    let mut block = vec![0.0f32; AAC_FRAME as usize * CHANNELS];
    let mut tracks = Vec::with_capacity(kinds.len());
    for (number, kind) in kinds.into_iter().enumerate() {
        let mut writer = Writer::new(kind)?;
        for (piece, place) in pieces.iter().zip(places) {
            let from = sample_at(place.first, rate);
            let to = sample_at(place.first + place.frames, rate);
            // Before the first part lies the cover.
            writer.silence_until(from, &mut block, control)?;
            let mut voice = voice(piece, kind, to - from)?;
            while writer.written < to {
                control.checkpoint()?;
                let at = writer.written;
                let count = (to - at).min(AAC_FRAME as usize);
                let block = block.get_mut(..count * CHANNELS).unwrap_or(&mut []);
                block.fill(0.0);
                if let Some(voice) = &mut voice {
                    voice.add_to(block)?;
                }
                shape(block, at, (from, to), (edge, edge));
                shape(block, at, (0, total), (0, fade_out));
                writer.push(block)?;
                let now = clock.now();
                if now.since(last_told) >= TOLD_EVERY {
                    last_told = now;
                    told(((number * total + writer.written) as u64, whole));
                }
            }
        }
        tracks.push(writer.finish()?);
    }
    Ok(tracks)
}

/// The first track of `kind` of the piece's clip.
fn track_of(piece: &Piece<'_>, kind: AudioTrackKind) -> Option<usize> {
    let file = &piece.clip.file;
    let is_kind = |index: &usize| {
        let track = file.track(*index).and_then(|track| track.spec.as_audio());
        track.is_some_and(|track| track.kind == kind)
    };
    file.audio_tracks().find(is_kind)
}

/// The piece's sound for `length` samples; `None` where its clip has none.
fn voice<'a>(
    piece: &'a Piece<'_>,
    kind: AudioTrackKind,
    length: usize,
) -> Result<Option<Voice<'a>>, ExportError> {
    let Some(track) = track_of(piece, kind) else { return Ok(None) };
    let (start, _) = piece.clip.part();
    let origin = MediaTime::new(start, piece.clip.track.timescale()).rescale(SAMPLE_RATE);
    let end = origin.saturating_add(i64::try_from(length).unwrap_or(i64::MAX));
    Voice::open(&piece.clip.file, track, (origin, end), 1.0)
}

/// One new track on its way through the encoder.
pub(in crate::export) struct Writer {
    kind: AudioTrackKind,
    encoder: AacEncoder,
    made: Mixed,
    /// The samples it has got.
    pub(in crate::export) written: usize,
}

fn failed(error: &bsp_audio::AudioError) -> ExportError {
    ExportError::Mix(error.to_string())
}

impl Writer {
    pub(in crate::export) fn new(kind: AudioTrackKind) -> Result<Self, ExportError> {
        let encoder = AacEncoder::new(BITRATE).map_err(|error| failed(&error))?;
        let spec = AudioSpec::new(kind, encoder.audio_specific_config(), AAC_PRIMING)?;
        Ok(Self { kind, encoder, made: Mixed::new(TrackSpec::Audio(spec)), written: 0 })
    }

    /// Adds `block`, interleaved stereo.
    pub(in crate::export) fn push(&mut self, block: &[f32]) -> Result<(), ExportError> {
        let base = TimeBase::new(1, SAMPLE_RATE);
        let offset = base.span_of(i64::try_from(self.written).unwrap_or(i64::MAX));
        let time = Timestamp::from_hns(0) + offset.unwrap_or(TimeSpan::ZERO);
        self.written += block.len() / CHANNELS;
        let made = &mut self.made;
        let block = AudioBlock { track: self.kind, time, frames: block };
        let encoded = self.encoder.encode(block, |packet| made.push(packet.pts, packet.data));
        encoded.map_err(|error| failed(&error))
    }

    /// Silence up to the sample `end`; `block` is room to work in.
    pub(in crate::export) fn silence_until(
        &mut self,
        end: usize,
        block: &mut [f32],
        control: &Control,
    ) -> Result<(), ExportError> {
        block.fill(0.0);
        while self.written < end {
            control.checkpoint()?;
            let count = (end - self.written).min(block.len() / CHANNELS);
            self.push(block.get(..count * CHANNELS).unwrap_or(&[]))?;
        }
        Ok(())
    }

    pub(in crate::export) fn finish(self) -> Result<Mixed, ExportError> {
        let Self { encoder, mut made, .. } = self;
        let ended = encoder.finish(|packet| made.push(packet.pts, packet.data));
        ended.map_err(|error| failed(&error))?;
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parts_sound_comes_in_and_goes_out_where_its_frames_do() {
        let mut sound = vec![1.0f32; 100 * CHANNELS];
        // The part lies from 20 to 120 of the file; ten samples in and ten out, in two blocks.
        let (first, second) = sound.split_at_mut(35 * CHANNELS);
        shape(first, 20, (20, 120), (10, 10));
        shape(second, 55, (20, 120), (10, 10));
        let at = |sample: usize| sound[(sample - 20) * CHANNELS];
        assert_eq!([at(20), at(25), at(30), at(109), at(119)], [0.0, 0.5, 1.0, 1.0, 0.0]);
        // Frames at a rate that is no whole number stay where the video has them.
        let rate = FrameRate::new(60_000, 1001);
        assert_eq!(sample_at(60_000, rate), 1001 * 48_000);
        assert_eq!(sample_at(1, rate), 801, "800.8");
    }
}
