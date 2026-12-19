//! Waveform peaks: how loud each audio track of a clip is over time, for the editor's audio
//! lanes. [`scan`] decodes every audio track once, off the UI thread (the caller's worker), and
//! the lanes draw from the result; nothing here runs per frame.
//!
//! - **Tracks** are the file's audio tracks in file order, the order of
//!   [`crate::ClipInfo::tracks`] and so of the player's tracks: lane `i` is track `i`. A track
//!   at another sample rate than the first, which the player does not mix, still has its peaks.
//! - **Buckets.** One level per [`BUCKET`] of presented time (10 ms, our own number: a frame at
//!   100 fps, and at the timeline's closest zoom of one second over a thousand points a bucket
//!   still spans ten). A bucket holds its loudest sample over both channels, on a log scale from
//!   [`FLOOR_DB`] (0) to full scale (255): game sound sits well below full scale, and a linear
//!   scale would draw most of it as a flat line. Times follow the track's edit list, so the
//!   priming before the first presented sample and what lies after the presented end leave no
//!   bucket.
//! - **Parts** (US-06). The tracks decode in step, [`PART`] of audio at a time; after each part
//!   the caller gets what is known so far, so a long recording's lanes fill from the left while
//!   the rest decodes. The caller's cancel flag ends the scan between two packets; the peaks then
//!   come back incomplete.
//! - **Cost.** A bucket costs one byte per track: 6 KB per track and minute, 72 KB for a 20 minute
//!   recording. A packet that does not decode leaves its buckets silent; a track whose decoder
//!   does not open has no levels, and its lane draws none.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use bsp_media::{AudioDecoder, MediaError, Mp4File};
use bsp_model::time::{HNS_PER_SEC, TimeSpan};

/// Buckets per second of presented time (module doc).
pub const PER_SECOND: u32 = 100;
/// One bucket's length: a [`PER_SECOND`]th of a second.
pub const BUCKET: TimeSpan = TimeSpan::from_millis(10);
/// The quietest level drawn above silence, in dB below full scale; quieter reads as 0.
pub const FLOOR_DB: f32 = -60.0;
/// How much of every track decodes before the caller gets a part (our own number: a 2 minute
/// clip arrives in four steps).
pub const PART: TimeSpan = TimeSpan::from_secs(30);

/// The levels of a clip's audio tracks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peaks {
    /// One per audio track in file order: the level of each bucket from the presented start,
    /// 0 (at or below [`FLOOR_DB`]) to 255 (full scale). A part holds the buckets decoded so far.
    pub tracks: Vec<Vec<u8>>,
    /// Whether every track was decoded to its end.
    pub is_complete: bool,
}

impl Peaks {
    /// The loudest level of track `track` from `from` to `to`, 0 to 1; `None` where nothing is
    /// known (past what is decoded, or no such track). A stretch shorter than a bucket reads the
    /// bucket it starts in.
    pub fn level(&self, track: usize, from: TimeSpan, to: TimeSpan) -> Option<f32> {
        let levels = self.tracks.get(track)?;
        let first = bucket_of(from)?;
        let past = bucket_of(to - TimeSpan::from_hns(1)).map_or(first, |last| last.max(first)) + 1;
        let loudest = levels.get(first..past.min(levels.len()))?.iter().copied().max()?;
        Some(f32::from(loudest) / 255.0)
    }
}

/// The bucket `at` falls in; `None` before the start.
fn bucket_of(at: TimeSpan) -> Option<usize> {
    let hns = u64::try_from(at.as_hns()).ok()?;
    let bucket = u128::from(hns) * u128::from(PER_SECOND) / u128::from(HNS_PER_SEC.unsigned_abs());
    usize::try_from(bucket).ok()
}

/// The level of a peak amplitude (0 to 1 of full scale) on the log scale (module doc).
pub fn level_of(peak: f32) -> u8 {
    if peak.is_nan() || peak <= 0.0 {
        return 0;
    }
    let db = 20.0 * peak.min(1.0).log10();
    let share = ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0);
    to_byte(share * 255.0)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and clamped into the byte range first"
)]
fn to_byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// One track's buckets while they fill: the loudest amplitude of each, from the presented start
/// to the presented end.
#[derive(Clone, Debug)]
pub struct Buckets {
    rate: u32,
    peaks: Vec<f32>,
}

impl Buckets {
    /// The buckets of a track at `rate` samples per second presented for `duration`.
    pub fn new(rate: u32, duration: TimeSpan) -> Self {
        let count = bucket_of(duration - TimeSpan::from_hns(1)).map_or(0, |last| last + 1);
        Self { rate: rate.max(1), peaks: vec![0.0; count] }
    }

    /// Folds in `frames` interleaved samples of `channels` channels whose first frame is
    /// presented at `start` (before the presented start for the priming); frames outside the
    /// presented range leave nothing.
    pub fn add(&mut self, start: TimeSpan, samples: &[f32], channels: usize) {
        let channels = channels.max(1);
        let rate = i128::from(self.rate);
        let first = i128::from(start.as_hns()) * rate / i128::from(HNS_PER_SEC);
        let per_second = i128::from(PER_SECOND);
        for (offset, frame) in samples.chunks_exact(channels).enumerate() {
            let index = first + i128::try_from(offset).unwrap_or(i128::MAX);
            if index < 0 {
                continue;
            }
            let Some(slot) = usize::try_from(index * per_second / rate)
                .ok()
                .and_then(|bucket| self.peaks.get_mut(bucket))
            else {
                break;
            };
            let loudest = frame.iter().fold(0.0_f32, |loudest, sample| loudest.max(sample.abs()));
            *slot = slot.max(loudest);
        }
    }

    /// The levels of the first `known` of presented time.
    pub fn levels(&self, known: TimeSpan) -> Vec<u8> {
        let count = bucket_of(known).map_or(0, |bucket| bucket.min(self.peaks.len()));
        self.peaks.iter().take(count).map(|&peak| level_of(peak)).collect()
    }

    /// The presented length these buckets cover.
    fn duration(&self) -> TimeSpan {
        let buckets = i64::try_from(self.peaks.len()).unwrap_or(i64::MAX);
        BUCKET.mul(buckets)
    }
}

/// One track's decode during a scan.
struct TrackScan {
    track: usize,
    decoder: Option<AudioDecoder>,
    next: usize,
    buckets: Buckets,
    /// Decoded up to here in presented time.
    reached: TimeSpan,
}

/// Decodes every audio track of the clip at `path` into its peaks (module doc). `part` gets
/// what is known after each [`PART`]; a set `cancel` ends the scan early with incomplete peaks.
pub fn scan(
    path: &Path,
    cancel: &AtomicBool,
    mut part: impl FnMut(&Peaks),
) -> Result<Peaks, MediaError> {
    let file = Mp4File::open(path)?;
    let mut tracks: Vec<TrackScan> = file.audio_tracks().map(|track| open(&file, track)).collect();
    let mut target = TimeSpan::ZERO;
    let mut packet = Vec::new();
    let mut pcm = Vec::new();
    loop {
        target = target + PART;
        for track in &mut tracks {
            if cancel.load(Ordering::Relaxed) {
                return Ok(snapshot(&tracks, false));
            }
            decode_until(&file, track, target, (&mut packet, &mut pcm));
        }
        let is_complete = tracks.iter().all(|track| track.reached >= track.buckets.duration());
        if is_complete {
            return Ok(snapshot(&tracks, true));
        }
        part(&snapshot(&tracks, false));
    }
}

/// Track `track` of `file`, ready to decode from its first sample.
fn open(file: &Mp4File, track: usize) -> TrackScan {
    let source = file.track(track);
    let spec = source.and_then(|source| source.spec.as_audio());
    let decoder = spec.and_then(|spec| {
        AudioDecoder::new(spec)
            .inspect_err(|error| tracing::info!(%error, track, "peaks: track not decoded"))
            .ok()
    });
    let rate = spec.map_or(1, bsp_media::AudioSpec::sample_rate);
    let duration = source.map_or(TimeSpan::ZERO, bsp_media::Track::presented_duration);
    let reached = if decoder.is_some() { TimeSpan::ZERO } else { duration };
    TrackScan { track, decoder, next: 0, buckets: Buckets::new(rate, duration), reached }
}

/// Decodes `scan`'s packets that start before `target`.
fn decode_until(
    file: &Mp4File,
    scan: &mut TrackScan,
    target: TimeSpan,
    (packet, pcm): (&mut Vec<u8>, &mut Vec<f32>),
) {
    let (Some(decoder), Some(source)) = (scan.decoder.as_mut(), file.track(scan.track)) else {
        return;
    };
    let channels = usize::from(decoder.channels());
    while let Some(sample) = source.samples.get(scan.next).copied() {
        let start = source.presentation_time(sample.pts);
        if start >= target {
            scan.reached = start;
            return;
        }
        scan.next += 1;
        let outcome = file
            .read_sample(scan.track, scan.next - 1, packet)
            .and_then(|()| decoder.decode(packet, pcm));
        match outcome {
            Ok(_) => scan.buckets.add(start, pcm, channels),
            Err(error) => tracing::debug!(%error, packet = scan.next - 1, "peaks: packet skipped"),
        }
    }
    scan.reached = scan.buckets.duration();
}

fn snapshot(tracks: &[TrackScan], is_complete: bool) -> Peaks {
    let tracks = tracks.iter().map(|track| track.buckets.levels(track.reached)).collect();
    Peaks { tracks, is_complete }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::{TempDir, write_clip};
    use bsp_model::clip::AudioTrackKind;

    use super::*;

    const RATE: u32 = 48_000;

    fn ms(millis: i64) -> TimeSpan {
        TimeSpan::from_millis(millis)
    }

    /// `millis` of stereo frames at 48 kHz whose peak is `amplitude`.
    fn tone(millis: usize, amplitude: f32) -> Vec<f32> {
        let frames = millis * 48;
        let frame =
            |index: usize| if index.is_multiple_of(2) { [amplitude, -amplitude] } else { [0.0; 2] };
        (0..frames).flat_map(frame).collect()
    }

    #[test]
    fn levels_are_peaks_on_a_sixty_db_scale() {
        assert_eq!(level_of(1.0), 255);
        assert_eq!(level_of(2.0), 255, "clipped samples read as full scale");
        assert_eq!(level_of(0.0), 0);
        assert_eq!(level_of(f32::NAN), 0);
        assert_eq!(level_of(0.000_5), 0, "below -60 dB");
        // -20 dB is two thirds up the scale, -40 dB one third.
        assert_eq!(level_of(0.1), 170);
        assert_eq!(level_of(0.01), 85);
        assert_eq!(BUCKET.mul(i64::from(PER_SECOND)), TimeSpan::from_secs(1));
    }

    #[test]
    fn samples_fill_the_buckets_of_their_presented_time_only() {
        let mut buckets = Buckets::new(RATE, ms(1_000));
        assert_eq!(buckets.levels(ms(1_000)).len(), 100);
        // A packet that starts 5 ms before the presented start: its priming leaves nothing.
        buckets.add(ms(-5), &tone(10, 1.0), 2);
        // Half a second of quiet, then a loud 10 ms that runs past the presented end.
        buckets.add(ms(500), &tone(10, 0.01), 2);
        buckets.add(ms(995), &tone(10, 1.0), 2);
        let levels = buckets.levels(ms(1_000));
        assert_eq!(levels[0], 255, "the first 5 ms after the start");
        assert_eq!(levels[1], 0);
        assert_eq!(levels[50], 85);
        assert_eq!(levels[99], 255);
        assert_eq!(levels.len(), 100, "nothing past the presented end");
        assert_eq!(buckets.levels(ms(300)).len(), 30, "a part holds what is known");
    }

    #[test]
    fn a_stretch_reads_its_loudest_bucket_and_nothing_past_what_is_known() {
        let peaks = Peaks { tracks: vec![vec![10, 200, 30, 40]], is_complete: false };
        assert_eq!(peaks.level(0, ms(0), ms(40)), Some(200.0 / 255.0));
        assert_eq!(peaks.level(0, ms(20), ms(25)), Some(30.0 / 255.0), "inside one bucket");
        assert_eq!(peaks.level(0, ms(25), ms(90)), Some(40.0 / 255.0), "cut at the known end");
        assert_eq!(peaks.level(0, ms(40), ms(50)), None);
        assert_eq!(peaks.level(0, ms(-10), ms(5)), None, "before the start");
        assert_eq!(peaks.level(1, ms(0), ms(10)), None, "no such track");
    }

    /// The fixture's 1 kHz sine on two tracks: every bucket of both tracks at the sine's level
    /// (an eighth upmixed to stereo at -3 dB decodes to peaks of 0.0897, bsp-media's decode test;
    /// the codec's ripple moves a bucket by up to 2 dB); a cancel ends it early.
    #[test]
    fn a_clip_scans_to_the_level_of_every_bucket_of_every_track() {
        let dir = TempDir::new("peaks-scan");
        let path = dir.join("clip.mp4");
        write_clip(&path, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
        let peaks = scan(&path, &AtomicBool::new(false), |_| {}).unwrap();
        assert!(peaks.is_complete);
        assert_eq!(peaks.tracks.len(), 2);
        let sine = level_of(0.0897);
        for levels in &peaks.tracks {
            assert!((300..=301).contains(&levels.len()), "{} buckets", levels.len());
            for &level in &levels[10..290] {
                assert!(level.abs_diff(sine) <= 9, "{level} for {sine}");
            }
        }
        let cancelled = scan(&path, &AtomicBool::new(true), |_| {}).unwrap();
        assert!(!cancelled.is_complete);
    }
}
