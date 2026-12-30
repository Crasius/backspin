//! What a moved clip costs on its way into a folder: the time and the CPU per gigabyte of its copy,
//! and of the proof before the clip is deleted because of it. `BSP_CLIP=<MB>` measures another clip.

use std::fs;

use bsp_model::clip::ClipKind;
use bsp_testkit::cpu::{Mark, mark, report};

use super::*;
use crate::library::read_entry;
use crate::scratch::{Scratch, sidecar, write_clip};

const MB: usize = 1_000_000;

fn told(what: &str, len: usize, began: &Mark) {
    let used = report(began, &mark().unwrap());
    #[expect(clippy::cast_precision_loss, reason = "a clip's size is far below 2^52")]
    let gigabytes = len as f64 / 1e9;
    let seconds = used.span_seconds();
    println!("  {what}: {seconds:.2} s, {:.2} CPU s/GB", used.process_seconds() / gigabytes);
}

#[test]
#[ignore = "measure: a clip into a folder and its proof"]
fn a_moved_clip_into_a_folder() {
    let own = std::env::var("BSP_CLIP").ok();
    let len = own.map_or(1000, |own| own.parse().expect("a number")) * MB;
    let scratch = Scratch::new("folder-measure");
    let video: Vec<u8> = (0..len).map(|n| u8::try_from(n % 251).unwrap()).collect();
    let clip = sidecar(1, "cs2", ClipKind::Auto, 1_000);
    let path = write_clip(&scratch.paths(), "Round 1", &clip, &video);
    drop(video);
    let entry = read_entry(&path).unwrap();
    println!("{} MB", len / MB);
    for round in 1..=2 {
        let root = scratch.path().join(format!("nas-{round}"));
        fs::create_dir_all(&root).unwrap();
        let began = mark().unwrap();
        let here = &entry.video_path;
        let write = |temp: &Path| {
            let copied = copy_video(here, temp, &|_| true);
            told(&format!("round {round}, copied"), len, &began);
            copied
        };
        let same = |video: &Path| is_same_video(here, video, &|_| true);
        let own = (&entry, &entry.sidecar, "own");
        let put = put_in_folder(&root, own, write, same, &|_| true).unwrap();
        told(&format!("round {round}, and proven"), len, &began);
        drop(put.unwrap());
        fs::remove_dir_all(&root).unwrap();
    }
}
