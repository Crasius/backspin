//! One mixed sound track for an export: every kept track
//! of the clip decoded, weighted by its gain, summed, limited and encoded again as one stereo
//! AAC track.
//!
//! - **Why mixed.** Most players and every chat client play only a file's first sound track,
//!   so a clip with the game and the microphone on two tracks would be shared without one of
//!   them.
//! - **Time.** The new track's sample 0 is the part's first video frame, to the sample: each
//!   source track is decoded from one AAC frame before the part (the decoder's pre-roll) and
//!   what lies before the part's first tick is dropped, as is what its own edit hides. A
//!   track that starts later or ends earlier than the part is silent there. The encoder is
//!   Media Foundation's (`bsp_audio::AacEncoder`), whose stream has no priming
//!   (`bsp_audio::AAC_PRIMING`), so the new track hides nothing: its edit starts at its first
//!   sample.
//! - **Gains.** Percent of a track's level; 0 leaves the track out, and a clip none of whose
//!   tracks is left gets no sound track.
//! - **The limiter** ([`Limiter`], ours). Two loud tracks summed can pass full scale, and the
//!   encoder would clip them. The limiter holds the sum under [`CEILING`]: the moment a frame
//!   would pass it, the gain drops to what keeps it there, and it recovers over [`RELEASE`]. A
//!   mix that never reaches the ceiling passes as it is, bit for bit.
//! - **Format.** 48 kHz stereo only, what the recorder writes; another track is refused with
//!   its reason.
//! - **Memory.** The new track waits in memory until the file is written: 192 kbit/s is
//!   1.4 MB a minute, 29 MB for a recording of twenty minutes (ours). The decoded sound is never
//!   held: one AAC frame per track at a time.

use bsp_audio::{AAC_FRAME, AAC_PRIMING, AacEncoder, AudioBlock, CHANNELS, SAMPLE_RATE};
use bsp_media::{AudioDecoder, AudioSpec, MediaTime, Mp4File, SampleMeta, Track, TrackSpec};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, TimeBase};

use super::control::Control;
use super::fit::Held;
use super::source::Clip;
use super::{Cover, ExportError, TOLD_EVERY};

/// The level the limiter holds the mix under: 1 dB below full scale (ours), the room a lossy
/// encoder's overshoot needs.
pub(crate) const CEILING: f32 = 0.891;
/// How long the limiter takes to let go: the time its gain needs for about two thirds of the
/// way back (ours).
const RELEASE: TimeSpan = TimeSpan::from_millis(200);
/// A gain that leaves a track as it is, in percent.
const UNCHANGED: u16 = 100;

/// Holds a stereo signal under [`CEILING`] (module doc).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limiter {
    gain: f32,
    /// The share of the way back to 1 the gain goes per frame.
    recover: f32,
}

impl Limiter {
    pub(crate) fn new() -> Self {
        #[expect(clippy::cast_possible_truncation, reason = "a small constant")]
        let frames = (RELEASE.as_secs_f64() * f64::from(SAMPLE_RATE)) as f32;
        Self { gain: 1.0, recover: 1.0 - (-1.0 / frames.max(1.0)).exp() }
    }

    /// Limits `block`, interleaved stereo.
    pub(crate) fn limit(&mut self, block: &mut [f32]) {
        for frame in block.as_chunks_mut::<CHANNELS>().0 {
            let peak = frame.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
            self.gain += (1.0 - self.gain) * self.recover;
            if peak * self.gain > CEILING {
                self.gain = CEILING / peak;
            }
            if self.gain < 1.0 {
                for sample in frame {
                    *sample *= self.gain;
                }
            }
        }
    }
}

/// Adds `source` times `gain` to `out`, sample by sample.
pub(crate) fn add(out: &mut [f32], source: &[f32], gain: f32) {
    for (sum, sample) in out.iter_mut().zip(source) {
        *sum += sample * gain;
    }
}

/// Fades `block`, whose first frame is the mix's frame `from`, with the title: in once `held`
/// frames are over, out before the clip's `length` frames after them end.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "frame numbers of a clip"
)]
fn fade(block: &mut [f32], (from, length): (usize, usize), held: usize, cover: &Cover) {
    let frames = |span: TimeSpan| (span.as_secs_f64() * f64::from(SAMPLE_RATE)).max(1.0) as f32;
    let (fade, ending) = (frames(cover.fade), frames(cover.ending));
    for (number, frame) in block.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
        let at = (from + number).saturating_sub(held);
        let left = length.saturating_sub(at);
        let gain = (at as f32 / fade).min(left as f32 / ending).min(1.0);
        for sample in frame {
            *sample *= gain;
        }
    }
}

/// One source track on its way into the mix.
struct Voice<'a> {
    file: &'a Mp4File,
    track: usize,
    decoder: AudioDecoder,
    gain: f32,
    /// The next sample to decode and the one after the last.
    next: usize,
    end: usize,
    /// Decoded frames to drop before the first one mixed: the pre-roll and what lies before
    /// the part.
    skip: usize,
    /// Frames of the mix before this track's first, and how many of its own follow.
    lead: usize,
    left: usize,
    /// The decoded AAC frame in use, and how many of its frames are taken.
    pcm: Vec<f32>,
    taken: usize,
    packet: Vec<u8>,
}

impl<'a> Voice<'a> {
    /// The track `index` of `file` for a mix that starts at tick `origin` and ends before tick
    /// `end` of the presentation timeline at 48 kHz; `None` when it presents nothing there.
    fn open(
        file: &'a Mp4File,
        index: usize,
        (origin, end): (i64, i64),
        gain: f32,
    ) -> Result<Option<Self>, ExportError> {
        let Some(track) = file.track(index) else { return Ok(None) };
        let Some(spec) = track.spec.as_audio() else { return Ok(None) };
        if spec.sample_rate() != SAMPLE_RATE || usize::from(spec.channels()) != CHANNELS {
            return Err(ExportError::Sound("48 kHz stereo in every track"));
        }
        let Some((first, last, low, high)) = span_of(track, (origin, end)) else {
            return Ok(None);
        };
        // One frame before, for the decoder's overlap.
        let next = first.saturating_sub(1);
        let before = track.samples.get(next).map_or(low, |sample| sample.pts);
        let count = |ticks: i64| usize::try_from(ticks.max(0)).unwrap_or(usize::MAX);
        Ok(Some(Self {
            file,
            track: index,
            decoder: AudioDecoder::new(spec)?,
            gain,
            next,
            end: last + 1,
            skip: count(low - before),
            lead: count(low + track.shift() - origin),
            left: count(high - low),
            pcm: Vec::new(),
            taken: 0,
            packet: Vec::new(),
        }))
    }

    /// Adds this track's next frames to `out`, interleaved stereo.
    fn add_to(&mut self, mut out: &mut [f32]) -> Result<(), ExportError> {
        let silent = self.lead.min(out.len() / CHANNELS);
        self.lead -= silent;
        out = out.get_mut(silent * CHANNELS..).unwrap_or(&mut []);
        while !out.is_empty() && self.left > 0 {
            if self.taken * CHANNELS >= self.pcm.len() {
                if self.next >= self.end {
                    // The track's samples end before its edit does: silence from here.
                    self.left = 0;
                    break;
                }
                self.file.read_sample(self.track, self.next, &mut self.packet)?;
                self.decoder.decode(&self.packet, &mut self.pcm)?;
                self.next += 1;
                self.taken = self.skip.min(self.pcm.len() / CHANNELS);
                self.skip -= self.taken;
                continue;
            }
            let ready = self.pcm.get(self.taken * CHANNELS..).unwrap_or(&[]);
            let frames = (ready.len() / CHANNELS).min(out.len() / CHANNELS).min(self.left);
            let (into, rest) = out.split_at_mut(frames * CHANNELS);
            add(into, ready, self.gain);
            out = rest;
            self.taken += frames;
            self.left -= frames;
        }
        Ok(())
    }
}

/// The samples of `track` that cover `[origin, end)` of the presentation timeline at the
/// track's ticks: the first and the last sample, and the media ticks from which and up to
/// which the track is heard. `None` when it presents nothing there.
fn span_of(track: &Track, (origin, end): (i64, i64)) -> Option<(usize, usize, i64, i64)> {
    let shift = track.shift();
    let (presented_start, presented_end) = track.presented_range();
    let low = (origin - shift).max(presented_start);
    let high = (end - shift).min(presented_end);
    if high <= low {
        return None;
    }
    Some((track.sample_at(low)?, track.sample_at(high - 1)?, low, high))
}

/// The mixed track of one export, encoded (module doc).
pub(crate) struct Mixed {
    pub spec: TrackSpec,
    pub samples: Vec<SampleMeta>,
    /// Every packet's bytes, one after the other, and where each starts.
    data: Vec<u8>,
    starts: Vec<usize>,
}

impl Mixed {
    /// The bytes of packet `index`.
    pub(crate) fn packet(&self, index: usize) -> Option<&[u8]> {
        let start = *self.starts.get(index)?;
        let end = self.starts.get(index + 1).copied().unwrap_or(self.data.len());
        self.data.get(start..end)
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.data.len() as u64
    }

    fn push(&mut self, pts: i64, packet: &[u8]) {
        self.starts.push(self.data.len());
        self.data.extend_from_slice(packet);
        self.samples.push(SampleMeta {
            size: u32::try_from(packet.len()).unwrap_or(u32::MAX),
            pts,
            duration: AAC_FRAME,
            keyframe: true,
        });
    }
}

/// The audio tracks of `clip` a mix with `gains` takes, as their track index and gain. `gains`
/// holds one per audio track in file order, in percent; a track past its end is mixed unchanged.
pub(crate) fn voices(clip: &Clip, gains: &[u16]) -> Vec<(usize, f32)> {
    let tracks = clip.file.audio_tracks().enumerate();
    tracks
        .filter_map(|(position, index)| {
            let percent = gains.get(position).copied().unwrap_or(UNCHANGED);
            (percent > 0).then(|| (index, f32::from(percent) / f32::from(UNCHANGED)))
        })
        .collect()
}

/// Mixes the part of `clip` with `gains` ([`voices`]) into one track at `bitrate` (module doc);
/// `None` when no track is left to hear. `told` hears how many of the mix's frames are done,
/// about five times a second.
pub(crate) fn mix(
    clip: &Clip,
    (gains, bitrate): (&[u16], Bitrate),
    (held, cover): (Held, Option<&Cover>),
    (clock, control): (&dyn Clock, &Control),
    told: &mut dyn FnMut(u64, u64),
) -> Result<Option<Mixed>, ExportError> {
    let (start, end) = clip.part();
    let video_ticks = clip.track.timescale();
    let at = |tick: i64| MediaTime::new(tick, video_ticks).rescale(SAMPLE_RATE);
    let (origin, end) = (at(start), at(end));
    let mut heard = Vec::new();
    let mut kind = None;
    for (index, gain) in voices(clip, gains) {
        if let Some(voice) = Voice::open(&clip.file, index, (origin, end), gain)? {
            let spec = clip.file.track(index).and_then(|track| track.spec.as_audio());
            kind = kind.or(spec.map(|spec| spec.kind));
            heard.push(voice);
        }
    }
    let Some(kind) = kind else { return Ok(None) };
    let held = usize::try_from(held.in_ticks(SAMPLE_RATE)).unwrap_or(0);
    for voice in &mut heard {
        voice.lead += held;
    }
    let total = held + usize::try_from(end - origin).unwrap_or(0);
    let failed = |error: bsp_audio::AudioError| ExportError::Mix(error.to_string());
    let mut encoder = AacEncoder::new(bitrate).map_err(failed)?;
    let asc = encoder.audio_specific_config().to_vec();
    let mut mixed = Mixed {
        spec: TrackSpec::Audio(AudioSpec::new(kind, &asc, AAC_PRIMING)?),
        samples: Vec::with_capacity(total / AAC_FRAME as usize + 1),
        data: Vec::new(),
        starts: Vec::new(),
    };
    let mut limiter = Limiter::new();
    let base = TimeBase::new(1, SAMPLE_RATE);
    let mut block = vec![0.0f32; AAC_FRAME as usize * CHANNELS];
    let mut done = 0usize;
    let mut last_told = clock.now();
    while done < total {
        control.checkpoint()?;
        let frames = (total - done).min(AAC_FRAME as usize);
        let block = block.get_mut(..frames * CHANNELS).unwrap_or(&mut []);
        block.fill(0.0);
        for voice in &mut heard {
            voice.add_to(block)?;
        }
        limiter.limit(block);
        if let Some(cover) = cover {
            fade(block, (done, total - held.min(total)), held, cover);
        }
        let offset = base.span_of(i64::try_from(done).unwrap_or(i64::MAX));
        let time = Timestamp::from_hns(0) + offset.unwrap_or(TimeSpan::ZERO);
        let block = AudioBlock { track: kind, time, frames: block };
        encoder.encode(block, |packet| mixed.push(packet.pts, packet.data)).map_err(failed)?;
        done += frames;
        let now = clock.now();
        if now.since(last_told) >= TOLD_EVERY {
            last_told = now;
            told(done as u64, total as u64);
        }
    }
    encoder.finish(|packet| mixed.push(packet.pts, packet.data)).map_err(failed)?;
    told(total as u64, total as u64);
    Ok(Some(mixed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stereo tone of `frames` frames: `hz` at `level`, the right channel at half of it.
    fn tone(hz: f32, level: f32, frames: usize) -> Vec<f32> {
        #[expect(clippy::cast_precision_loss, reason = "frame numbers of a short test tone")]
        let at = |frame: usize| (frame as f32 * hz * std::f32::consts::TAU / 48_000.0).sin();
        (0..frames).flat_map(|frame| [at(frame) * level, at(frame) * level / 2.0]).collect()
    }

    fn peak(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    #[test]
    fn the_sound_waits_for_the_title_and_fades_at_both_ends() {
        let cover = Cover {
            pixels: std::path::PathBuf::new(),
            shown: TimeSpan::from_secs(1),
            fade: TimeSpan::from_millis(500),
            ending: TimeSpan::from_secs(1),
        };
        // A second of title, then a clip of three seconds, in two blocks.
        let mut out = vec![1.0; 4 * 48_000 * CHANNELS];
        let (first, second) = out.split_at_mut(70_000 * CHANNELS);
        fade(first, (0, 3 * 48_000), 48_000, &cover);
        fade(second, (70_000, 3 * 48_000), 48_000, &cover);
        let at = |ms: usize| out[ms * 48 * CHANNELS];
        assert_eq!([at(0), at(999), at(1_250), at(1_500)], [0.0, 0.0, 0.5, 1.0]);
        assert_eq!([at(2_999), at(3_500)], [1.0, 0.5]);
        assert!(out[out.len() - 1] < 0.001);
    }

    #[test]
    fn a_mix_under_the_ceiling_passes_the_limiter_bit_for_bit() {
        let mut out = tone(440.0, 0.5, 48_000);
        add(&mut out, &tone(1_000.0, 0.3, 48_000), 1.0);
        let quiet = out.clone();
        assert!(peak(&quiet) > 0.7 && peak(&quiet) < CEILING);
        Limiter::new().limit(&mut out);
        assert_eq!(out, quiet);
    }

    #[test]
    fn the_limiter_holds_two_loud_tracks_under_the_ceiling_and_lets_go_after_them() {
        // A second of two loud tones, then a second of a quiet one.
        let mut out = tone(440.0, 0.8, 48_000);
        add(&mut out, &tone(660.0, 0.7, 48_000), 1.0);
        assert!(peak(&out) > 1.3, "the sum passes full scale: {}", peak(&out));
        out.extend(tone(440.0, 0.25, 48_000));
        let dry = out.clone();
        let mut limiter = Limiter::new();
        // In blocks, as the mix hands them over: the state carries from one to the next.
        for block in out.chunks_mut(AAC_FRAME as usize * CHANNELS) {
            limiter.limit(block);
        }
        let (loud, quiet) = out.split_at(48_000 * CHANNELS);
        assert!(peak(loud) <= CEILING + 1e-6, "held: {}", peak(loud));
        assert!(peak(loud) > CEILING * 0.95, "and no lower than needed: {}", peak(loud));
        // Both channels of a frame take the same gain: the picture between them stays.
        for (frame, pair) in loud.as_chunks::<CHANNELS>().0.iter().enumerate().step_by(97) {
            assert!((pair[1] - pair[0] / 2.0).abs() < 1e-6, "frame {frame}: {pair:?}");
        }
        // Five release times on, the quiet tone is back at its own level.
        let from = 5 * 9_600 * CHANNELS;
        let dry_quiet = &dry[48_000 * CHANNELS..];
        for (sample, (limited, dry)) in quiet.iter().zip(dry_quiet).enumerate().skip(from) {
            assert!((limited - dry).abs() < 0.01 * 0.25, "sample {sample}: {limited} for {dry}");
        }
        // Right after the loud part it is still held down: the gain comes back, it does not jump.
        assert!(
            quiet[..960]
                .iter()
                .zip(dry_quiet)
                .any(|(l, d)| d.abs() > 0.1 && l.abs() < d.abs() * 0.9)
        );
    }
}
