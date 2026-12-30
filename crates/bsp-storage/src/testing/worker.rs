//! The recorder's program as the maker of a link's file.

use std::sync::{Arc, Mutex};

use crate::export::Exporter;
use bsp_cloud::wait::StopSignal;
use bsp_ipc::{
    Asked, ExportFailure, ExportJob, ExportNotice, ToWorker, VideoAsk, Worker, test_support,
};
use bsp_media::test_support::{write_clip, write_nal_clip};
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use super::lock;

/// The preview strip every clip of these tests has.
pub const STRIP: &[u8] = b"a strip";

/// What a [`FakeWorker`] does with its next jobs.
#[derive(Clone, Default)]
pub enum Work {
    #[default]
    Makes,
    Fails(ExportFailure),
    /// Whoever asked for it stops it, and it waits for that word.
    Waits(Arc<StopSignal>),
}

/// It writes a clip that plays, one with H.264 for a preset, or does not.
#[derive(Default)]
pub struct FakeWorker {
    work: Mutex<Work>,
    /// The source of each was there, and the layers over it.
    jobs: Arc<Mutex<Vec<ExportJob>>>,
}

impl FakeWorker {
    pub fn does(&self, work: Work) {
        *lock(&self.work) = work;
    }

    pub fn jobs(&self) -> Vec<ExportJob> {
        lock(&self.jobs).clone()
    }
}

fn done(job: &ExportJob) -> ExportNotice {
    if job.video == VideoAsk::Keep {
        write_clip(&job.destination, &[AudioTrackKind::Game], None);
    } else {
        write_nal_clip(&job.destination, VideoCodec::H264);
    }
    let second = TimeSpan::from_secs(1);
    let bytes = ByteSize::from_bytes(1);
    ExportNotice::Done { frames: 1, duration: second, elapsed: second, bytes, passes: 1 }
}

#[expect(clippy::panic, reason = "a test fails by panicking")]
impl Exporter for FakeWorker {
    fn start(&self) -> std::io::Result<Worker> {
        let (work, jobs) = (lock(&self.work).clone(), Arc::clone(&self.jobs));
        test_support::worker(move |mut side| {
            let Asked::Export(job) = side.job() else { panic!("an export") };
            assert!(job.source.is_file(), "there is something to make it of");
            assert!(job.layers.as_ref().is_none_or(|file| file.is_file()), "what is drawn over it");
            lock(&jobs).push(job.clone());
            let failed = |reason| ExportNotice::Failed { reason, detail: String::new() };
            let notice = match work {
                Work::Makes => done(&job),
                Work::Fails(reason) => failed(reason),
                Work::Waits(stop) => {
                    stop.stop();
                    assert_eq!(side.hear(), Some(ToWorker::Cancel));
                    failed(ExportFailure::Cancelled)
                }
            };
            side.tell(&notice);
        })
    }
}
