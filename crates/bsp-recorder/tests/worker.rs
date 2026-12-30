//! This crate's own program as an export worker that has more than one job, as a queue of the app gives
//! them, with the graphics card behind it.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use bsp_ipc::{Asked, ExportFailure, ExportJob, ExportNotice, SoundAsk, VideoAsk, Words, Worker};
use bsp_media::test_support::{TempDir, write_clip, write_nal_clip};
use bsp_model::clip::{AudioTrackKind, VideoCodec};

/// Hears the job to its end; the result.
fn heard(worker: &mut Worker) -> ExportNotice {
    let mut last = None;
    while let Some(notice) = worker.hear() {
        last = Some(notice);
    }
    last.expect("a result")
}

fn job(source: &Path, destination: PathBuf) -> Asked {
    Asked::Export(ExportJob {
        source: source.to_path_buf(),
        destination,
        range: None,
        video: VideoAsk::AsSource,
        sound: SoundAsk::copy_all(),
        layers: None,
    })
}

#[test]
#[ignore = "gpu: the export worker's hardware encoder and decoder"]
fn a_worker_makes_one_export_after_the_other_and_a_late_cancel_ends_none() {
    let dir = TempDir::new("worker-stays");
    let clips = [dir.join("av1.mp4"), dir.join("h264.mp4")];
    write_clip(&clips[0], &[AudioTrackKind::Game], None);
    write_nal_clip(&clips[1], VideoCodec::H264);
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_backspin-recorder"));
    let mut worker = Worker::start(&exe, Stdio::null()).unwrap();
    let mut before = Words::default();
    for round in 0..4 {
        let new = dir.join(&format!("new {round}.mp4"));
        let words = Words::default();
        worker.ask(job(&clips[round % 2], new.clone()), &words).unwrap();
        // As a click does that crossed the result on the way.
        std::mem::replace(&mut before, words).cancel();
        let last = heard(&mut worker);
        assert!(matches!(last, ExportNotice::Done { frames: 90 | 36, .. }), "{round}: {last:?}");
        assert!(worker.is_free() && new.is_file(), "{round}");
    }
    // A clip that is gone fails its job and not the worker.
    worker.ask(job(&dir.join("gone.mp4"), dir.join("none.mp4")), &Words::default()).unwrap();
    let last = heard(&mut worker);
    let is_gone = matches!(last, ExportNotice::Failed { reason: ExportFailure::Source, .. });
    assert!(is_gone, "{last:?}");
    let words = Words::default();
    worker.ask(job(&clips[0], dir.join("cancelled.mp4")), &words).unwrap();
    words.cancel();
    let last = heard(&mut worker);
    let is_cancelled =
        matches!(last, ExportNotice::Failed { reason: ExportFailure::Cancelled, .. });
    assert!(is_cancelled && !dir.join("cancelled.mp4").exists(), "{last:?}");
    worker.end().unwrap();
}
