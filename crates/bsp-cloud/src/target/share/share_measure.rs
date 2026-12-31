//! What a clip costs on its way into a folder: the time and the CPU per gigabyte, once where the clip
//! stays on this PC as well and once with the look that lets it go. And what the order of its parts costs, with
//! nothing else in the way. `BSP_CLIP=<MB>` measures another clip, `BSP_SHARE=<folder>` a folder that is not
//! the temp folder's disk, `BSP_LINE=<Mbit/s>` parts that come no faster than that, `BSP_DRIVE=<D:>` the drive
//! whose own count of written bytes is told beside the time: what is filled with zeros is in it, and so is what
//! other programs write meanwhile. `BSP_ORDER=<name>` takes one of the orders alone.

use std::fs;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use bsp_model::time::{Clock as _, QpcClock, Timestamp};
use bsp_model::units::Bitrate;
use bsp_testkit::cpu::{Mark, mark, report};

use super::*;
use crate::pace::{Pace, Progress};
use crate::platform::{set_sparse, written_on};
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

fn number(name: &str) -> Option<usize> {
    std::env::var(name).ok().map(|own| own.parse().expect("a number"))
}

/// The length of the clip and the folder it goes to.
fn asked(bench: &Bench) -> (usize, PathBuf) {
    let folder = std::env::var_os("BSP_SHARE").map_or_else(|| bench.path("share"), PathBuf::from);
    fs::create_dir_all(&folder).unwrap();
    (number("BSP_CLIP").unwrap_or(1000) * MB, folder)
}

#[test]
#[ignore = "measure: a clip into a folder, kept here and let go"]
fn a_clip_into_a_folder() {
    let bench = Bench::new("share-measure");
    let (len, folder) = asked(&bench);
    let target = ShareTarget::new(&folder.to_string_lossy(), None).unwrap();
    let video = bench.path("clip.mp4");
    fs::write(&video, bytes(len)).unwrap();
    fs::write(video.with_extension("json"), Bench::sidecar()).unwrap();
    println!("{} MB", len / MB);
    for round in 1..=3 {
        let (stop, progress) = (StopSignal::new(), Progress::new());
        let pace = Pace::new(&QpcClock, &stop);
        let lanes = Arc::new(Lanes::new(crate::transfer::CONNECTIONS));
        let transfer = Transfer::new(&target, &pace, &progress).sharing(lanes, true);
        let began = mark().unwrap();
        let copy = transfer.upload_clip(&ClipUpload {
            clip: Bench::clip(),
            target: &Bench::target_id(),
            video: &video,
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
        target.delete(&copy.video()).unwrap();
    }
}

/// The bytes of a part, from memory. It hears how long each write took that lay between two reads.
struct Heard<'a> {
    left: usize,
    since: Option<Timestamp>,
    longest: &'a AtomicI64,
}

impl Read for Heard<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if let Some(since) = self.since {
            self.longest.fetch_max(QpcClock.now().since(since).as_millis(), Ordering::Relaxed);
        }
        let read = self.left.min(into.len());
        into[..read].fill(7);
        self.left -= read;
        self.since = Some(QpcClock.now());
        Ok(read)
    }
}

/// One file in parts as an upload writes them, each over a handle of its own: one after another, side by side
/// from the first on, and the last one first. Once more as a sparse file, where what lies before a part is not
/// filled with zeros. Two rounds of all of them, so a load beside it does not hit one kind alone.
#[test]
#[ignore = "measure: one file in parts, in order and side by side; two minutes"]
fn a_file_in_parts() {
    let bench = Bench::new("parts-measure");
    let (len, folder) = asked(&bench);
    let (len, size) = (len as u64, crate::transfer::PART_SIZE);
    let count = len.div_ceil(size);
    let path = folder.join("parts.bin");
    let limits = Limits::default();
    let line = number("BSP_LINE").map(|own| Bitrate::from_mbps(u32::try_from(own).unwrap()));
    limits.up.set(line);
    println!("{} MB in {count} parts", len / MB as u64);
    let orders = [("in order", 1, false), ("16 at once", 16, false), ("all at once", count, false)];
    let orders = orders.into_iter().chain([("the last first", count, true)]);
    let only = std::env::var("BSP_ORDER").ok();
    let orders = orders.filter(|(name, ..)| only.as_ref().is_none_or(|own| own == name));
    let kinds = orders.flat_map(|order| [(false, order), (true, order)]);
    let rounds = (1..=2).flat_map(|round| kinds.clone().map(move |kind| (round, kind)));
    let volume = std::env::var("BSP_DRIVE")
        .ok()
        .map(|own| fs::OpenOptions::new().access_mode(0).open(format!(r"\\.\{own}")).unwrap());
    let written = || volume.as_ref().map(|own| written_on(own).unwrap());
    for (round, (is_sparse, (order, at_once, is_back))) in rounds {
        let own = files::open_for_piece(&path, true, true).unwrap();
        if is_sparse {
            set_sparse(&own, true).unwrap();
        }
        drop(own);
        let before = written();
        let (next, longest) = (AtomicU64::new(0), AtomicI64::new(0));
        let began = mark().unwrap();
        let part = || {
            let at = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|at| *at < count)?;
            let at = if is_back { count - 1 - at } else { at };
            Some(at * size)
        };
        let sends = || {
            let going = files::Going { limit: &limits.up, is_hung_up: &|| false };
            while let Some(offset) = part() {
                let own = size.min(len - offset);
                let left = usize::try_from(own).unwrap();
                let mut body = Heard { left, since: None, longest: &longest };
                let file = files::open_for_piece(&path, false, true).unwrap();
                files::write_piece((&file, true), offset, own, &mut body, &going).unwrap();
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..at_once {
                scope.spawn(sends);
            }
        });
        files::finish(&path, len).unwrap().unwrap();
        let kind = if is_sparse { "sparse, " } else { "" };
        told(&format!("round {round}, {kind}{order}"), usize::try_from(len).unwrap(), &began);
        let on_drive = written().zip(before).map(|(now, before)| (now - before) / MB as u64);
        println!("    the longest write: {} ms", longest.load(Ordering::Relaxed));
        println!("    the drive wrote: {on_drive:?} MB");
        fs::remove_file(&path).unwrap();
    }
}
