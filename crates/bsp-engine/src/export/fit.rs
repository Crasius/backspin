//! What an export makes of its clip, and how a size preset gets under its size.
//!
//! - **The target** ([`Target::resolve`]). A job names a preset's values, not a picture: the
//!   worker resolves them against the file with `bsp_model::settings::plan`, the one rule the
//!   menu's columns and the Settings table use too, since only the file knows the part's
//!   length, its picture and its bitrate. A job "as the source" keeps the clip's codec, size,
//!   frame rate and measured bitrate ("Save with overlay"). A re-encode in place is
//!   resolved with `Recode::plan`, at a bitrate or at constant quality. Both refuse a 4:4:4
//!   clip: their result is a library clip, which must not lose the chroma its source has, and
//!   the encoder takes 4:2:0 only here (an AYUV encode path is not built).
//! - **The fit loop** ([`fit`]). A size is a promise: a chat refuses a file one byte above its
//!   limit. The encoders' constant bitrate lands near its target, not on it, so the first pass
//!   aims under the size (`bsp_model::settings::FIT_SHARE_PERCENT`) and the size is checked
//!   when the pass is encoded, before the file is written: the encoded video's bytes, the
//!   sound's and the most the container can add ([`container_bound`]). A pass that is too
//!   large is thrown away and everything is encoded again at the bitrate its own size asks
//!   for, a little lower ([`RETRY_SHARE_PERCENT`]). After [`MAX_PASSES`] the export fails as
//!   too long for the size; nothing larger than the limit is ever written. Every pass decodes
//!   the clip again, so a second pass doubles the time.

use bsp_audio::AacBitrate;
use bsp_media::MediaTime;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{
    CONTAINER, ClipFacts, ExportPreset, Limit, Plan, PresetId, RateControl, Recode,
    Sound as PresetSound, plan,
};
use bsp_model::time::{HNS_PER_SEC, TimeSpan};
use bsp_model::units::{Bitrate, ByteSize};

use super::encode::Stream;
use super::pick::Pick;
use super::source::Clip;
use super::{ExportError, Sound, Video, mix};

/// The encode passes of one export at most (ours).
pub(crate) const MAX_PASSES: u8 = 3;
/// The share of the bitrate a too large pass asks for that the next one gets, in percent (ours).
const RETRY_SHARE_PERCENT: u128 = 97;

/// The bytes of a file besides its samples at most: `ftyp`, `moov` and the `mdat` header as
/// `bsp_media`'s writer lays them out. Per track its boxes and codec record; per sample its size
/// (4 bytes) and, at worst, a time entry of its own (8); per chunk its offset and its run (20),
/// a chunk being half a second of one track. Ours, held against a written file by the test
/// `the_written_file_holds_the_part_to_the_frame_and_a_mixed_track_that_hides_nothing`.
pub(crate) fn container_bound(tracks: &[usize], seconds: u64) -> u64 {
    let chunks = 2 * seconds + 2;
    let per_track = |samples: &usize| 2_048 + 12 * *samples as u64 + 20 * chunks;
    4_096 + tracks.iter().map(per_track).sum::<u64>()
}

/// What one export makes (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub codec: VideoCodec,
    /// The picture, the frame rate, the bitrates and the size the first pass aims at.
    pub plan: Plan,
    /// The size the file must stay under; `None` without a size limit.
    pub limit: Option<ByteSize>,
    /// Constant quality at this level instead of the plan's bitrate; a re-encode's only.
    pub quality: Option<u8>,
    /// The frames the new file shows.
    pub pick: Pick,
    /// Whether the frame rate is cut: the new file's frames then last one tick of the new rate
    /// each; otherwise every frame keeps its time in the clip.
    pub paced: bool,
    /// The frames the new file shows before the clip starts, under its title.
    pub held: Held,
}

/// The time before the clip in the new file ([`Target::hold`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub frames: usize,
    /// How long they show together, in ticks of `timescale`.
    pub ticks: i64,
    pub timescale: u32,
}

impl Held {
    /// The time in ticks of `timescale`.
    pub(crate) fn in_ticks(self, timescale: u32) -> i64 {
        MediaTime::new(self.ticks, self.timescale.max(1)).rescale(timescale)
    }
}

impl Target {
    /// What `video` and `sound` make of the part of `clip`.
    pub(crate) fn resolve(video: &Video, sound: &Sound, clip: &Clip) -> Result<Self, ExportError> {
        let facts = facts(sound, clip);
        let mut quality = None;
        let (codec, plan, limit) = match *video {
            Video::AsSource | Video::Recode { .. } if clip.is_full_chroma() => {
                return Err(ExportError::FullChroma);
            }
            Video::Recode { codec, rate, lines, fps } => {
                if let RateControl::Quality(level) = rate {
                    quality = Some(level);
                }
                (codec, Recode { codec, rate, lines, fps }.plan(&facts), None)
            }
            Video::AsSource | Video::Keep => {
                (clip.spec.config.codec(), as_source(sound, &facts), None)
            }
            Video::Preset { codec, limit, picture, frame_rate } => {
                let (mixed, sound_bitrate) = match sound {
                    Sound::Copy { .. } => (PresetSound::Separate, Bitrate::default()),
                    Sound::Mix { bitrate, .. } => {
                        (PresetSound::Mixed, AacBitrate::nearest(*bitrate).bitrate())
                    }
                };
                // The preset as the job carries it: its values, no name.
                let preset = ExportPreset {
                    id: PresetId::new("job"),
                    name: String::new(),
                    limit,
                    picture,
                    frame_rate,
                    codec,
                    sound: mixed,
                    sound_bitrate,
                    overlay: false,
                };
                let plan = plan(&preset, &facts).map_err(|too_long| ExportError::TooLong {
                    length: too_long.length,
                    limit: too_long.limit,
                })?;
                let size = match limit {
                    Limit::Size(size) => Some(size),
                    Limit::Bitrate(_) => None,
                };
                (codec, plan, size)
            }
        };
        let paced = plan.frame_rate != clip.spec.frame_rate;
        let pick = if paced {
            let (starts, end) = clip.starts();
            Pick::at_rate(&starts, end, clip.track.timescale(), plan.frame_rate)
        } else {
            Pick::every(clip.frames())
        };
        if pick.frames() == 0 {
            return Err(ExportError::Picture("a frame in the part"));
        }
        Ok(Self { codec, plan, limit, quality, pick, paced, held: Held::default() })
    }

    /// Lets the clip wait on its first frame for the whole frames in `time`.
    pub(crate) fn hold(&mut self, time: TimeSpan, clip: &Clip) {
        // How long a frame of the new file lasts, in ticks of `timescale`.
        let rate = self.plan.frame_rate;
        let first = clip.frame_time(0).map_or(1, |(_, duration)| duration);
        let (lasts, timescale) =
            if self.paced { (rate.den, rate.num) } else { (first, clip.track.timescale()) };
        let lasts = i64::from(lasts.max(1));
        let ticks = i128::from(time.as_hns().max(0)) * i128::from(timescale)
            / i128::from(TimeSpan::from_secs(1).as_hns());
        let frames = i64::try_from(ticks).unwrap_or(0) / lasts;
        self.held =
            Held { frames: usize::try_from(frames).unwrap_or(0), ticks: frames * lasts, timescale };
        self.pick.hold(self.held.frames);
    }

    /// The stream a pass at `bitrate` encodes; a target at constant quality ignores it.
    pub(crate) const fn stream(&self, bitrate: Bitrate) -> Stream {
        let rate = match self.quality {
            Some(level) => RateControl::Quality(level),
            None => RateControl::Bitrate(bitrate),
        };
        Stream {
            codec: self.codec,
            width: self.plan.size.width,
            height: self.plan.size.height,
            frame_rate: self.plan.frame_rate,
            rate,
        }
    }
}

/// What `plan` needs to know of the part of `clip` and the sound the job keeps.
fn facts(sound: &Sound, clip: &Clip) -> ClipFacts {
    let length = clip.length();
    let (tracks, bytes) = match sound {
        Sound::Copy { keep } => {
            let plans = clip.audio(keep);
            (plans.len(), plans.iter().map(super::source::AudioPlan::bytes).sum::<u64>())
        }
        Sound::Mix { gains, .. } => (mix::voices(clip, gains).len(), 0),
    };
    let tracks = u32::try_from(tracks).unwrap_or(u32::MAX);
    let hns = u128::from(length.as_hns().max(1).unsigned_abs());
    let per_track = u128::from(bytes) * 8 * u128::from(HNS_PER_SEC.unsigned_abs())
        / hns
        / u128::from(tracks.max(1));
    ClipFacts {
        size: clip.size(),
        frame_rate: clip.spec.frame_rate,
        bitrate: clip.bitrate(),
        length,
        tracks,
        track_bitrate: Bitrate::from_bps(u32::try_from(per_track).unwrap_or(u32::MAX)),
    }
}

/// The plan of a job "as the source": the clip's own picture, rate and bitrate.
fn as_source(sound: &Sound, facts: &ClipFacts) -> Plan {
    let sound_bitrate = match sound {
        Sound::Copy { .. } => facts.track_bitrate.as_bps().saturating_mul(facts.tracks),
        Sound::Mix { .. } if facts.tracks == 0 => 0,
        Sound::Mix { bitrate, .. } => AacBitrate::nearest(*bitrate).bitrate().as_bps(),
    };
    let total =
        facts.bitrate.as_bps().saturating_add(sound_bitrate).saturating_add(CONTAINER.as_bps());
    Plan {
        size: facts.size,
        frame_rate: facts.frame_rate,
        video_bitrate: facts.bitrate,
        sound_bitrate: Bitrate::from_bps(sound_bitrate),
        bytes: Bitrate::from_bps(total).bytes_over(facts.length),
    }
}

/// Runs encode passes until one fits `limit` (module doc, The fit loop). `pass` encodes
/// everything at the bitrate it is given and answers the encoded video's bytes and what it
/// made; `beside` is what the file holds besides the video. The pass that fits comes back with
/// its number.
pub(crate) fn fit<T>(
    limit: Option<ByteSize>,
    first: Bitrate,
    beside: u64,
    mut pass: impl FnMut(u8, Bitrate) -> Result<(u64, T), ExportError>,
) -> Result<(T, u8), ExportError> {
    let mut bitrate = first;
    let mut number = 1;
    loop {
        let (video, made) = pass(number, bitrate)?;
        let Some(limit) = limit else { return Ok((made, number)) };
        let bytes = video.saturating_add(beside);
        if bytes <= limit.as_bytes() {
            return Ok((made, number));
        }
        // The pass that did not fit goes before the next one is made: its temp file with it.
        drop(made);
        let room = limit.as_bytes().saturating_sub(beside);
        let wanted = u128::from(bitrate.as_bps()) * u128::from(room) * RETRY_SHARE_PERCENT
            / (u128::from(video.max(1)) * 100);
        let lower =
            u32::try_from(wanted).unwrap_or(u32::MAX).min(bitrate.as_bps().saturating_sub(1));
        if number >= MAX_PASSES || lower == 0 {
            return Err(ExportError::TooLarge { bytes: ByteSize::from_bytes(bytes), limit });
        }
        bitrate = Bitrate::from_bps(lower);
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::{self, TempDir};
    use bsp_model::clip::AudioTrackKind;
    use bsp_model::settings::{Picture, RateCap};
    use bsp_model::units::{FrameRate, FrameSize};

    use super::super::Cause;
    use super::*;

    const MB: u64 = 1_000_000;

    /// A fake encoder: every pass lands at `percent` of the bytes its bitrate asks for over
    /// `seconds`. The passes' bitrates come back with the loop's answer.
    fn passes(
        limit: Option<u64>,
        first: Bitrate,
        beside: u64,
        (seconds, percent): (u64, &[u64]),
    ) -> (Result<(u64, u8), ExportError>, Vec<u32>) {
        let mut asked = Vec::new();
        let fitted = fit(limit.map(ByteSize::from_bytes), first, beside, |number, bitrate| {
            asked.push(bitrate.as_bps());
            let share = percent[usize::from(number) - 1];
            let bytes = u64::from(bitrate.as_bps()) / 8 * seconds * share / 100;
            Ok((bytes, bytes))
        });
        (fitted, asked)
    }

    #[test]
    fn a_pass_that_fits_is_the_only_one() {
        let first = Bitrate::from_kbps(5_000);
        // 30 s at 5 Mbit/s are 18.75 MB; with 0.5 MB beside it, under 20 MB.
        let (fitted, asked) = passes(Some(20 * MB), first, MB / 2, (30, &[100]));
        assert_eq!((fitted.unwrap(), asked), ((18_750_000, 1), vec![5_000_000]));
        // On the byte: the limit itself fits.
        let (fitted, _) = passes(Some(18_750_000 + MB / 2), first, MB / 2, (30, &[100]));
        assert_eq!(fitted.unwrap().1, 1);
        // Without a size nothing is checked, whatever the encoder made.
        let (fitted, asked) = passes(None, first, MB, (30, &[400]));
        assert_eq!((fitted.unwrap().1, asked.len()), (1, 1));
    }

    #[test]
    fn an_encoder_that_overshoots_gets_a_second_pass_at_what_its_size_asks_for() {
        let first = Bitrate::from_kbps(5_000);
        // The first pass lands 10 % high: 20.625 MB of video and 0.5 MB beside it.
        let (fitted, asked) = passes(Some(20 * MB), first, MB / 2, (30, &[110, 110]));
        // 19.5 MB of room for 20.625 MB made: 5 Mbit/s * 19.5 / 20.625 * 0.97.
        assert_eq!(asked, [5_000_000, 4_585_454]);
        let (bytes, passes_made) = fitted.unwrap();
        assert_eq!(passes_made, 2);
        assert!(bytes + MB / 2 <= 20 * MB, "the second pass fits: {bytes}");
        assert!(bytes + MB / 2 > 19 * MB, "and uses the size: {bytes}");
    }

    #[test]
    fn three_passes_that_do_not_fit_fail_as_too_long_and_keep_nothing() {
        let first = Bitrate::from_kbps(5_000);
        // An encoder that makes more the less it is asked for: no pass can fit.
        let (fitted, asked) = passes(Some(20 * MB), first, MB / 2, (30, &[150, 250, 400]));
        assert_eq!(asked.len(), usize::from(MAX_PASSES));
        assert!(asked.windows(2).all(|pair| pair[1] < pair[0]), "each pass lower: {asked:?}");
        let error = fitted.unwrap_err();
        assert!(matches!(error, ExportError::TooLarge { .. }), "{error}");
        assert_eq!(error.cause(), Cause::TooLong);
        // What stands beside the video alone is above the size: no bitrate is left to try.
        let (fitted, asked) = passes(Some(MB), first, 2 * MB, (30, &[100, 100, 100]));
        assert!(matches!(fitted, Err(ExportError::TooLarge { .. })));
        assert_eq!(asked.len(), 1);
    }

    fn preset(limit: Limit, picture: Picture, frame_rate: RateCap) -> Video {
        Video::Preset { codec: VideoCodec::H264, limit, picture, frame_rate }
    }

    #[test]
    fn a_job_is_resolved_against_the_file_by_the_presets_one_rule() {
        let dir = TempDir::new("export-fit-resolve");
        let path = dir.join("clip.mp4");
        test_support::write_clip(&path, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
        let clip = Clip::open(&path, None).unwrap();
        let mix = Sound::Mix { bitrate: Bitrate::from_kbps(128), gains: vec![100, 0] };
        let size = FrameSize::new(clip.spec.width, clip.spec.height);

        // As the source: the clip's own shape and bitrate, every frame at its time.
        let same = Target::resolve(&Video::AsSource, &Sound::Copy { keep: vec![] }, &clip).unwrap();
        assert_eq!((same.codec, same.limit, same.paced), (VideoCodec::Av1, None, false));
        assert_eq!((same.plan.size, same.plan.frame_rate), (size, FrameRate::fps(30)));
        assert_eq!(same.plan.video_bitrate, clip.bitrate());
        assert_eq!(same.pick, Pick::every(test_support::FRAMES));
        assert!(same.plan.sound_bitrate.as_bps() > 100_000, "two copied tracks of 64 kbit/s");

        // A bitrate preset never goes above the clip: its picture, its rate, its bitrate.
        let ask = preset(Limit::Bitrate(Bitrate::from_mbps(24)), Picture::Source, RateCap::Source);
        let target = Target::resolve(&ask, &mix, &clip).unwrap();
        assert_eq!((target.codec, target.limit, target.paced), (VideoCodec::H264, None, false));
        assert_eq!((target.plan.size, target.plan.frame_rate), (size, FrameRate::fps(30)));
        assert_eq!(target.plan.video_bitrate, clip.bitrate());
        assert_eq!(target.plan.sound_bitrate, Bitrate::from_kbps(128));
        // A preset for a larger picture at more frames shares its bitrate out by the pixels a
        // second the clip has of them (`bsp_model::settings::plan`): the small clip gets less.
        let ask = preset(Limit::Bitrate(Bitrate::from_mbps(24)), Picture::P1440, RateCap::Fps60);
        let shared = Target::resolve(&ask, &mix, &clip).unwrap();
        assert_eq!((shared.plan.size, shared.plan.frame_rate), (size, FrameRate::fps(30)));
        assert!(shared.plan.video_bitrate < clip.bitrate(), "{}", shared.plan.video_bitrate);

        // A size preset carries its size as the limit; a size no step fits is too long.
        let ask = preset(Limit::megabytes(20), Picture::AsItFits, RateCap::AsItFits);
        let target = Target::resolve(&ask, &mix, &clip).unwrap();
        assert_eq!(target.limit, Some(ByteSize::from_bytes(20 * MB)));
        let tiny = preset(
            Limit::Size(ByteSize::from_bytes(100_000)),
            Picture::AsItFits,
            RateCap::AsItFits,
        );
        let refused = Target::resolve(&tiny, &mix, &clip).unwrap_err();
        assert!(matches!(refused, ExportError::TooLong { .. }), "{refused}");
        assert_eq!(refused.cause(), Cause::TooLong);
    }

    #[test]
    fn a_full_chroma_clip_resolves_for_a_preset_and_is_refused_as_the_source() {
        let dir = TempDir::new("export-fit-full-chroma");
        let path = dir.join("full.mp4");
        test_support::write_full_chroma_clip(&path);
        let clip = Clip::open(&path, None).unwrap();
        let copy = Sound::Copy { keep: vec![] };
        // A preset makes a 4:2:0 copy of it.
        let ask = preset(Limit::Bitrate(Bitrate::from_mbps(24)), Picture::Source, RateCap::Source);
        let target = Target::resolve(&ask, &copy, &clip).expect("a preset takes a 4:4:4 clip");
        assert_eq!(target.plan.size, FrameSize::new(clip.spec.width, clip.spec.height));
        // "Save with overlay" makes a library clip, which keeps its source's chroma or is not made.
        let refused = Target::resolve(&Video::AsSource, &copy, &clip).unwrap_err();
        assert!(matches!(refused, ExportError::FullChroma), "{refused}");
        assert_eq!(refused.cause(), Cause::FullChroma);
    }
}
