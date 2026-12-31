//! The jobs that export a clip (`bsp_ipc::protocol::export`): "Save with overlay", every export preset, a
//! re-encode in place and the file of a link. The engine does the work ([`bsp_engine::export`]); here its
//! words become the messages: what the job was resolved to, the progress with its step and pass, and the
//! result ([`ExportNotice`]).
//!
//! A pause makes the export give the graphics card back and wait, and it begins the pass it was in again;
//! cancelled, it removes what it wrote (`super`, The words).

use bsp_engine::export::{
    Cause, Control, DecodeError, Event, ExportError, IdleCard, Job, Progress, Refusal, Report,
    Sound, Step, Video,
};
use bsp_ipc::{
    DecodeLack, ExportFailure, ExportJob, ExportNotice, ExportStep, SoundAsk, Undecodable, VideoAsk,
};
use bsp_model::settings::GpuChoice;
use bsp_model::time::QpcClock;

/// Makes `job` on the settings' `adapter`, with what the export before left in `idle`; its result comes
/// back.
pub(super) fn make(
    job: ExportJob,
    (adapter, idle): (Option<GpuChoice>, &mut IdleCard),
    control: &Control,
    tell: &mut dyn FnMut(ExportNotice),
) -> ExportNotice {
    let job = engine_job(job, adapter);
    work(tell, |told| bsp_engine::export::run(&job, idle, &QpcClock, control, told))
}

/// The engine's job of the app's `job`, on the settings' `adapter`.
fn engine_job(job: ExportJob, adapter: Option<GpuChoice>) -> Job {
    let ExportJob { source, destination, range, video, sound, layers } = job;
    let video = match video {
        VideoAsk::AsSource => Video::AsSource,
        VideoAsk::Preset { codec, limit, picture, frame_rate } => {
            Video::Preset { codec, limit, picture, frame_rate }
        }
        VideoAsk::Recode { codec, rate, lines, fps } => Video::Recode { codec, rate, lines, fps },
        VideoAsk::Keep => Video::Keep,
    };
    let sound = match sound {
        SoundAsk::Copy { keep } => Sound::Copy { keep },
        SoundAsk::Mix { bitrate, gains } => Sound::Mix { bitrate, gains },
    };
    Job { source, destination, range, video, sound, layers, adapter }
}

/// The notice of what the engine tells while it works.
fn notice_of(event: Event) -> ExportNotice {
    match event {
        Event::Started { plan, frames } => ExportNotice::Started { plan, frames },
        Event::Progress(Progress { step, pass, frames_done, frames }) => {
            let step = match step {
                Step::Reading => ExportStep::Reading,
                Step::Encoding => ExportStep::Encoding,
                Step::Writing => ExportStep::Writing,
            };
            ExportNotice::Progress { step, pass, frames_done, frames }
        }
    }
}

/// Runs `export`, the engine's: what it tells goes to `tell` as it comes, its result comes back.
fn work(
    tell: &mut dyn FnMut(ExportNotice),
    export: impl FnOnce(&mut dyn FnMut(Event)) -> Result<Report, ExportError>,
) -> ExportNotice {
    match export(&mut |event| tell(notice_of(event))) {
        Ok(report) => ExportNotice::Done {
            frames: report.frames,
            duration: report.duration,
            elapsed: report.elapsed,
            bytes: report.bytes,
            passes: report.passes,
        },
        Err(error) => ExportNotice::Failed { reason: failure(&error), detail: error.to_string() },
    }
}

/// The kind of failure the app words for the user.
pub(crate) fn failure(error: &ExportError) -> ExportFailure {
    match error.cause() {
        Cause::Cancelled => ExportFailure::Cancelled,
        Cause::FullChroma => ExportFailure::FullChroma,
        Cause::TenBit => ExportFailure::TenBit,
        Cause::Undecodable(error) => ExportFailure::Undecodable(undecodable(error)),
        Cause::NoEncoder => ExportFailure::NoEncoder,
        Cause::NoCodec => ExportFailure::NoCodec,
        Cause::TooLong => ExportFailure::TooLong,
        Cause::Destination => ExportFailure::Destination,
        Cause::DiskFull => ExportFailure::DiskFull,
        Cause::Source => ExportFailure::Source,
        Cause::Film(id) => ExportFailure::Film(id),
        Cause::Other => ExportFailure::Other,
    }
}

/// The decoder's refusal as the app reads it for the decoder's own sentence.
const fn undecodable(error: DecodeError) -> Undecodable {
    match error {
        DecodeError::NoAdapter => Undecodable::NoAdapter,
        DecodeError::Driver { version } => Undecodable::Driver { version },
        DecodeError::Refused { codec, full_chroma, bit_depth, why } => {
            let lacks = match why {
                Refusal::Codec => DecodeLack::Codec,
                Refusal::FullChroma => DecodeLack::FullChroma,
                Refusal::BitDepth => DecodeLack::BitDepth,
                Refusal::Size => DecodeLack::Size,
                Refusal::Chroma => DecodeLack::Chroma,
                Refusal::Order => DecodeLack::Order,
                Refusal::Crop => DecodeLack::Crop,
                Refusal::Changes => DecodeLack::Changes,
                Refusal::Kind => DecodeLack::Kind,
            };
            Undecodable::Refused { codec, full_chroma, bit_depth, lacks }
        }
        DecodeError::Damaged | DecodeError::Failed { .. } => Undecodable::Failed,
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use bsp_model::clip::VideoCodec;
    use bsp_model::clip::overlay::films::FilmId;
    use bsp_model::settings::Plan;
    use bsp_model::time::TimeSpan;
    use bsp_model::units::{Bitrate, ByteSize, FrameRate, FrameSize};

    use super::*;

    fn plan() -> Plan {
        Plan {
            size: FrameSize::new(1920, 1080),
            frame_rate: FrameRate::fps(60),
            video_bitrate: Bitrate::from_kbps(5_000),
            sound_bitrate: Bitrate::from_kbps(128),
            bytes: ByteSize::from_bytes(19_200_000),
        }
    }

    fn report() -> Report {
        Report {
            frames: 90,
            duration: TimeSpan::from_secs(3),
            elapsed: TimeSpan::from_secs(1),
            bytes: ByteSize::from_bytes(1_000),
            passes: 2,
            plan: plan(),
            pass_bytes: [1_200, 900, 0],
            rasters: 12,
            timings: bsp_engine::export::Timings::default(),
        }
    }

    #[test]
    fn what_the_engine_tells_goes_out_as_it_comes_and_the_report_comes_back() {
        let mut heard = Vec::new();
        let done = work(&mut |notice| heard.push(notice), |told| {
            told(Event::Started { plan: plan(), frames: 90 });
            let progress = |step, pass, frames_done| {
                Event::Progress(Progress { step, pass, frames_done, frames: 90 })
            };
            told(progress(Step::Reading, 1, 90));
            told(progress(Step::Encoding, 2, 30));
            told(progress(Step::Writing, 2, 0));
            Ok(report())
        });
        let progress = |step, pass, frames_done| ExportNotice::Progress {
            step,
            pass,
            frames_done,
            frames: 90,
        };
        assert_eq!(
            heard,
            [
                ExportNotice::Started { plan: plan(), frames: 90 },
                progress(ExportStep::Reading, 1, 90),
                progress(ExportStep::Encoding, 2, 30),
                progress(ExportStep::Writing, 2, 0),
            ]
        );
        let report = ExportNotice::Done {
            frames: 90,
            duration: TimeSpan::from_secs(3),
            elapsed: TimeSpan::from_secs(1),
            bytes: ByteSize::from_bytes(1_000),
            passes: 2,
        };
        assert_eq!(done, report);
    }

    #[test]
    fn a_failure_names_its_kind() {
        let quiet = &mut |notice| panic!("no progress without frames: {notice:?}");
        let failed = work(quiet, |_| Err(ExportError::FullChroma));
        let ExportNotice::Failed { reason, detail } = failed else { panic!("{failed:?}") };
        assert_eq!(reason, ExportFailure::FullChroma);
        assert!(detail.contains("4:4:4"), "{detail}");
        // A clip the graphics card does not decode: the refusal as the decoder said it.
        let (codec, full_chroma, bit_depth) = (VideoCodec::Av1, false, 8);
        let refused = DecodeError::Refused { codec, full_chroma, bit_depth, why: Refusal::Codec };
        let lacks = DecodeLack::Codec;
        let said = Undecodable::Refused { codec, full_chroma, bit_depth, lacks };
        assert_eq!(failure(&refused.into()), ExportFailure::Undecodable(said));
        let full = || io::Error::from_raw_os_error(112);
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let (length, limit) = (TimeSpan::from_secs(760), ByteSize::from_bytes(20_000_000));
        let id = FilmId::from_u32(7);
        let gone = ExportError::Still(io::ErrorKind::NotFound.into());
        let cases = [
            (ExportError::Write(full()), ExportFailure::DiskFull),
            (ExportError::Destination(full()), ExportFailure::DiskFull),
            (ExportError::Destination(denied), ExportFailure::Destination),
            (ExportError::Cancelled, ExportFailure::Cancelled),
            (ExportError::NoEncoder(String::new()), ExportFailure::NoEncoder),
            (ExportError::NoCodec(VideoCodec::Av1), ExportFailure::NoCodec),
            (ExportError::TooLong { length, limit }, ExportFailure::TooLong),
            (ExportError::TooLarge { bytes: limit, limit }, ExportFailure::TooLong),
            (ExportError::Picture("an even size"), ExportFailure::Source),
            (ExportError::Sound("48 kHz stereo in every track"), ExportFailure::Source),
            (ExportError::Film { id, source: Box::new(gone) }, ExportFailure::Film(id)),
        ];
        for (error, kind) in cases {
            assert_eq!(failure(&error), kind, "{error}");
        }
    }
}
