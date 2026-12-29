//! A sound track of a clip as samples to work on ([`SoundReader`]): 48 kHz mono, counted from the
//! clip's first presented frame, any stretch in any order.
//!
//! - **Time.** Sample `n` is heard `n / 48000` seconds into the clip, whatever the track's edit
//!   hides before it. Where the track has no sound (it starts late, it ends early) it is silent,
//!   so every track of a clip has as many samples as the clip is long.
//! - **Mono** is the mean of the channels: what is worked on this way is a voice.
//! - **In a row it is cheap.** The decoder stands after the frame it read last; the next stretch
//!   goes on there. A jump decodes one frame more, the overlap AAC needs.
//! - **Memory** is one AAC frame and the file's sample table.

use std::path::Path;

use bsp_model::clip::AudioTrackKind;

use crate::AudioDecoder;
use crate::error::{MediaError, Result};
use crate::read::Mp4File;
use crate::track::MediaTime;

/// The rate of the samples a [`SoundReader`] gives.
pub const SOUND_RATE: u32 = 48_000;

/// Reads one sound track (module doc).
pub struct SoundReader {
    file: Mp4File,
    track: usize,
    decoder: AudioDecoder,
    /// The media tick of the track that sample 0 is.
    origin: i64,
    total: u64,
    /// The track's sample that `pcm` holds decoded.
    held: Option<usize>,
    pcm: Vec<f32>,
    packet: Vec<u8>,
}

impl SoundReader {
    /// Opens the first track of `kind` of the clip at `path`; `None` when the clip has none.
    pub fn open(path: &Path, kind: AudioTrackKind) -> Result<Option<Self>> {
        let file = Mp4File::open(path)?;
        let video = file.video_track().and_then(|video| file.track(video));
        let video = video.ok_or(MediaError::NoVideo)?;
        let (start, end) = video.presented_range();
        let at =
            |tick: i64| MediaTime::new(tick + video.shift(), video.timescale()).rescale(SOUND_RATE);
        let (start, end) = (at(start), at(end));
        let spec_of = |index: &usize| file.track(*index)?.spec.as_audio();
        let is_kind = |index: &usize| spec_of(index).is_some_and(|spec| spec.kind == kind);
        let Some(index) = file.audio_tracks().find(is_kind) else { return Ok(None) };
        let (Some(track), Some(spec)) = (file.track(index), spec_of(&index)) else {
            return Ok(None);
        };
        if spec.sample_rate() != SOUND_RATE {
            return Err(MediaError::Unsupported("a sound track of another rate than 48 kHz"));
        }
        Ok(Some(Self {
            decoder: AudioDecoder::new(spec)?,
            origin: start - track.shift(),
            total: u64::try_from(end - start).unwrap_or(0),
            track: index,
            held: None,
            pcm: Vec::new(),
            packet: Vec::new(),
            file,
        }))
    }

    /// The samples of the whole clip.
    pub const fn total(&self) -> u64 {
        self.total
    }

    /// Fills `out` with the samples from sample `from` on; silence past the end.
    pub fn read(&mut self, from: u64, out: &mut [f32]) -> Result<()> {
        out.fill(0.0);
        let left = usize::try_from(self.total.saturating_sub(from)).unwrap_or(usize::MAX);
        let mut out = out.get_mut(..left.min(out.len())).unwrap_or_default();
        let mut tick = self.origin.saturating_add(i64::try_from(from).unwrap_or(i64::MAX));
        while !out.is_empty() {
            let taken = self.stretch(tick, out)?;
            tick += i64::try_from(taken).unwrap_or(i64::MAX);
            out = out.get_mut(taken..).unwrap_or_default();
        }
        Ok(())
    }

    /// Fills the start of `out` with what is heard from media tick `tick` on, as far as one
    /// decoded frame or one silence reaches, and says how far that is: one sample at least.
    fn stretch(&mut self, tick: i64, out: &mut [f32]) -> Result<usize> {
        let Some(track) = self.file.track(self.track) else { return Ok(out.len()) };
        let (start, end) = track.presented_range();
        let count = |ticks: i64| usize::try_from(ticks.max(1)).unwrap_or(usize::MAX);
        if tick < start {
            return Ok(count(start - tick).min(out.len()));
        }
        let Some(sample) = track.sample_at(tick).filter(|_| tick < end) else {
            return Ok(out.len());
        };
        let Some(heard) = track.samples.get(sample).copied() else { return Ok(out.len()) };
        // How far into the frame the tick lies, and how far the frame may be heard.
        let into = usize::try_from(tick - heard.pts).unwrap_or(0);
        let lasts = count(i64::from(heard.duration).min(end - heard.pts));
        if into >= lasts {
            // A hole in the track: silent to the next frame.
            let next = track.samples.get(sample + 1).map_or(end, |next| next.pts);
            return Ok(count(next - tick).min(out.len()));
        }
        self.decode(sample)?;
        let channels = usize::from(self.decoder.channels()).max(1);
        let length = (lasts - into).min(out.len());
        let frames = self.pcm.chunks_exact(channels).skip(into).take(length);
        #[expect(clippy::cast_precision_loss, reason = "two channels, eight at most")]
        let share = 1.0 / channels as f32;
        for (out, frame) in out.iter_mut().zip(frames) {
            *out = frame.iter().sum::<f32>() * share;
        }
        Ok(length)
    }

    /// Decodes the track's sample `sample` into `pcm`, unless it is there.
    fn decode(&mut self, sample: usize) -> Result<()> {
        if self.held == Some(sample) {
            return Ok(());
        }
        let is_next = self.held.is_some_and(|held| held + 1 == sample);
        self.held = None;
        let first = if is_next {
            sample
        } else {
            self.decoder.reset();
            sample.saturating_sub(1)
        };
        for sample in first..=sample {
            self.file.read_sample(self.track, sample, &mut self.packet)?;
            self.decoder.decode(&self.packet, &mut self.pcm)?;
        }
        self.held = Some(sample);
        Ok(())
    }
}
