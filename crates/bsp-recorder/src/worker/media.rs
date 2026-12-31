//! The jobs the add-on host gives (the messages are `bsp_ipc::protocol::media`, the jobs
//! `bsp_model::media_job`): parts of clips joined into one video, a clip copied with other sound in one
//! track, a picture of one frame. They share the worker, its words and its graphics card with the
//! exports ([`super::export`]).

use bsp_engine::export::{Control, ExportError, compose, resound, still};
use bsp_ipc::MediaNotice;
use bsp_model::media_job::{MediaJob, MediaMade};
use bsp_model::settings::GpuChoice;
use bsp_model::time::QpcClock;

use super::export;

/// Makes `job` on the settings' `adapter`; its result comes back.
pub(super) fn make(
    job: &MediaJob,
    (adapter, control): (Option<&GpuChoice>, &Control),
    tell: &mut dyn FnMut(MediaNotice),
) -> MediaNotice {
    let watch = (&QpcClock as _, control);
    work(tell, |told| match job {
        MediaJob::Compose(job) => compose::run(job, adapter, watch, told),
        MediaJob::Resound(job) => resound::run(job, watch, told),
        MediaJob::Still(job) => still::run(job, adapter),
    })
}

/// Runs `engine`: its progress goes to `tell` where it grew, its result comes back.
fn work(
    tell: &mut dyn FnMut(MediaNotice),
    engine: impl FnOnce(&mut dyn FnMut(u32)) -> Result<MediaMade, ExportError>,
) -> MediaNotice {
    let mut last = None;
    let made = engine(&mut |done| {
        if last.is_none_or(|last| last < done) {
            last = Some(done);
            tell(MediaNotice::Progress(done));
        }
    });
    match made {
        Ok(made) => MediaNotice::Made(made),
        Err(error) => {
            MediaNotice::Failed { reason: export::failure(&error), detail: error.to_string() }
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_ipc::ExportFailure;
    use bsp_model::clip::{AudioTrackKind, VideoCodec, VideoInfo};
    use bsp_model::time::TimeSpan;
    use bsp_model::units::{Bitrate, ByteSize, FrameRate};

    use super::*;

    #[test]
    fn a_job_tells_its_progress_where_it_grew_and_a_failure_its_kind() {
        let made = MediaMade {
            duration: TimeSpan::from_secs(3),
            bytes: ByteSize::from_bytes(1_000),
            video: VideoInfo {
                codec: VideoCodec::Av1,
                width: 1920,
                height: 1080,
                frame_rate: FrameRate::fps(60),
                bitrate: Bitrate::from_mbps(20),
                hdr: false,
            },
            tracks: vec![AudioTrackKind::Microphone],
            parts: Vec::new(),
        };
        let mut heard = Vec::new();
        let result = work(&mut |notice| heard.push(notice), |told| {
            [10, 10, 500, 400, 1000].into_iter().for_each(told);
            Ok(made.clone())
        });
        assert_eq!(heard, [10, 500, 1000].map(MediaNotice::Progress));
        assert_eq!(result, MediaNotice::Made(made));
        let failed = work(&mut |_| {}, |_| Err(ExportError::Cancelled));
        let is_cancelled =
            matches!(failed, MediaNotice::Failed { reason: ExportFailure::Cancelled, .. });
        assert!(is_cancelled, "{failed:?}");
    }
}
