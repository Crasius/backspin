//! What a clip costs on its way into a folder: the time and the CPU per gigabyte, once where the clip
//! stays on this PC as well and once with the look that lets it go. `BSP_CLIP=<MB>` measures another
//! clip, `BSP_SHARE=<folder>` a folder that is not the temp folder's disk.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use bsp_model::time::QpcClock;
use bsp_testkit::cpu::{Mark, mark, report};

use super::*;
use crate::pace::{Pace, Progress};
use crate::transfer::test_support::{Bench, bytes};
use crate::transfer::{ClipUpload, Lanes, Transfer};
use crate::wait::StopSignal;

const MB: usize = 1_000_000;

fn told(what: &str, len: usize, began: &Mark) {
    let used = report(began, &mark().unwrap());
    #[expect(clippy::cast_precision_loss, reason = "a clip's size is far below 2^52")]
    let gigabytes = len as f64 / 1e9;
    let seconds = used.span_seconds();
    println!(
        "  {what}: {seconds:.2} s, {:.2} GB/s, {:.2} CPU s/GB",
        gigabytes / seconds,
        used.process_seconds() / gigabytes,
    );
}

#[test]
#[ignore = "measure: a clip into a folder, kept here and let go"]
fn a_clip_into_a_folder() {
    let own = std::env::var("BSP_CLIP").ok();
    let len = own.map_or(1000, |own| own.parse().expect("a number")) * MB;
    let bench = Bench::new("share-measure");
    let folder = std::env::var_os("BSP_SHARE").map_or_else(|| bench.path("share"), PathBuf::from);
    fs::create_dir_all(&folder).unwrap();
    let target = ShareTarget::new(&folder.to_string_lossy(), None).unwrap();
    let video = bench.path("clip.mp4");
    fs::write(&video, bytes(len)).unwrap();
    fs::write(video.with_extension("json"), Bench::SIDECAR).unwrap();
    println!("{} MB", len / MB);
    for round in 1..=3 {
        let (stop, progress) = (StopSignal::new(), Progress::new());
        let pace = Pace::new(&QpcClock, &stop);
        let lanes = Arc::new(Lanes::new(crate::transfer::CONNECTIONS));
        let transfer = Transfer::new(&target, &pace, &progress).sharing(lanes, true);
        let began = mark().unwrap();
        let copy = transfer.upload_clip(&ClipUpload {
            clip: Bench::CLIP,
            target: &Bench::target_id(),
            video: &video,
            picture: None,
            input: None,
            sidecar: &video.with_extension("json"),
            recording: false,
            journal: &bench.journal(),
            checksum: true,
        });
        let copy = copy.unwrap();
        assert!(copy.verified);
        told(&format!("round {round}, kept"), len, &began);
        let stat = target.stat(&RemoteRef::of_copy(&copy)).unwrap();
        assert_eq!(stat.crc64nvme, copy.crc64nvme);
        told(&format!("round {round}, and let go"), len, &began);
        target.delete(&RemoteRef::of_copy(&copy)).unwrap();
    }
}
