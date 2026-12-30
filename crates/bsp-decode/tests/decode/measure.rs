//! What it costs to get to a frame (ignored: `measure`; run alone, release, on a quiet PC). The
//! clip is the file `BSP_DECODE_CLIP` names: a recording, or the pattern clip that the export's
//! measurement in bsp-engine keeps.

use std::path::PathBuf;

use bsp_decode::test_support::hardware;
use bsp_decode::{Decoder, EVERY, Wanted, process};
use bsp_media::Mp4File;
use bsp_model::time::{Clock, QpcClock};

fn clip() -> (Mp4File, usize) {
    let path = PathBuf::from(std::env::var_os("BSP_DECODE_CLIP").expect("BSP_DECODE_CLIP"));
    let file = Mp4File::open(&path).unwrap();
    let track = file.video_track().unwrap();
    (file, track)
}

/// Decodes the samples up to `last` from a flush and takes each `wanted` frame into system memory;
/// the time it took and the frames taken.
fn reach(
    decoder: &mut Decoder,
    samples: &[Vec<u8>],
    wanted: Wanted<'_>,
) -> (std::time::Duration, usize) {
    let mut samples = samples.to_vec();
    let started = QpcClock.now();
    decoder.flush().unwrap();
    decoder.prime().unwrap();
    let mut taken = 0;
    for (index, sample) in samples.iter_mut().enumerate() {
        decoder.send(sample, i64::try_from(index).unwrap(), wanted).unwrap();
        while let Some(output) = decoder.receive(wanted).unwrap() {
            taken += usize::from(output.into_host().unwrap().is_some());
        }
    }
    while let Some(output) = decoder.drain(wanted).unwrap() {
        taken += usize::from(output.into_host().unwrap().is_some());
    }
    let hns = QpcClock.now().since(started).as_hns();
    (std::time::Duration::from_nanos(u64::try_from(hns).unwrap() * 100), taken)
}

/// A still behind an in point and an exact seek: the frame wanted lies deep in its GOP. "Every
/// frame" is what either cost before a decoder was asked which frame is wanted.
#[test]
#[ignore = "measure: the way to a frame late in a GOP; BSP_DECODE_CLIP names the clip"]
fn a_frame_late_in_its_gop_with_every_frame_taken_out_and_with_that_one() {
    let _hardware = hardware();
    let gpu = process().unwrap();
    let (file, track) = clip();
    let config = file.track(track).unwrap().spec.as_video().unwrap().config.clone();
    let gop = file.samples(track).iter().skip(1).position(|info| info.keyframe).unwrap() + 1;
    let read = |index| {
        let mut sample = Vec::new();
        file.read_sample(track, index, &mut sample).unwrap();
        sample
    };
    let samples: Vec<Vec<u8>> = (0..gop).map(read).collect();
    let mut decoder = Decoder::open(&gpu, &config, 4).unwrap();
    let last = i64::try_from(gop - 1).unwrap();
    let ways: [(&str, Wanted<'_>); 2] =
        [("every frame", EVERY), ("the last one", &|pts| pts == last)];
    for (name, wanted) in ways {
        let mut runs: Vec<_> = (0..5).map(|_| reach(&mut decoder, &samples, wanted)).collect();
        runs.sort_unstable();
        let (took, taken) = runs[2];
        println!("{}: frame {gop} of its GOP, {name}: {taken} taken, {took:.1?}", gpu.name());
    }
}
