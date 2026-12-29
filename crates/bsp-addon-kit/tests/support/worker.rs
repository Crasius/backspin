//! The recorder's program as the maker of a link's file.

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _, pipe};
use std::path::Path;
use std::sync::{Arc, Mutex};

use bsp_addon_kit::export::{Exporter, Worker};
use bsp_cloud::wait::StopSignal;
use bsp_ipc::{EXPORT_CANCEL, ExportFailure, ExportJob, ExportNotice, VideoAsk};
use bsp_media::test_support::{write_clip, write_nal_clip};
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_store::library::input::input_path;

use super::{OWN, lock};

/// The preview strip every clip of these tests has.
pub(crate) const STRIP: &[u8] = b"a strip";

/// What a [`FakeWorker`] does with its next jobs.
#[derive(Clone, Default)]
pub(crate) enum Work {
    #[default]
    Makes,
    Fails(ExportFailure),
    /// Whoever asked for it stops it, and it waits for that word.
    Waits(Arc<StopSignal>),
}

/// It writes a clip that plays, one with H.264 for a preset, or does not.
#[derive(Default)]
pub(crate) struct FakeWorker {
    work: Mutex<Work>,
    /// The source of each was there, and the input of an overlay beside it.
    jobs: Mutex<Vec<ExportJob>>,
}

impl FakeWorker {
    pub(crate) fn does(&self, work: Work) {
        *lock(&self.work) = work;
    }

    pub(crate) fn jobs(&self) -> Vec<ExportJob> {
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

impl Exporter for FakeWorker {
    fn start(&self, job: &Path) -> std::io::Result<Worker> {
        let job = ExportJob::from_json(&fs::read_to_string(job)?)?;
        assert!(job.source.is_file(), "there is something to make it of");
        let has_input = input_path(&job.source).is_file();
        assert!(job.overlay.is_none() || has_input, "there is something to draw");
        lock(&self.jobs).push(job.clone());
        let work = lock(&self.work).clone();
        let ((words, input), (output, mut notices)) = (pipe()?, pipe()?);
        let worker = std::thread::spawn(move || {
            let failed = |reason| ExportNotice::Failed { reason, detail: String::new() };
            let notice = match work {
                Work::Makes => done(&job),
                Work::Fails(reason) => failed(reason),
                Work::Waits(stop) => {
                    stop.stop();
                    let said = BufReader::new(words).lines().next().expect("a word").expect(OWN);
                    assert_eq!(said, EXPORT_CANCEL);
                    failed(ExportFailure::Cancelled)
                }
            };
            writeln!(notices, "{}", notice.to_line().expect(OWN)).expect(OWN);
        });
        Ok(Worker {
            input: Box::new(input),
            output: Box::new(output),
            ended: Box::new(move || {
                worker.join().map_err(|_| std::io::Error::other("it panicked"))
            }),
        })
    }
}
