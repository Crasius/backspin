//! What it costs to get to a frame (ignored: `measure`; run alone, release, on a quiet PC). The
//! clip is the file `BSP_DECODE_CLIP` names: a recording, or the pattern clip that the export's
//! measurement in bsp-engine keeps.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bsp_decode::stills::{Maker, Still};
use bsp_decode::test_support::hardware;
use bsp_decode::{Decoder, EVERY, Wanted, process};
use bsp_gpu::{Adapter, AdapterChoice, GpuDevice};
use bsp_media::Mp4File;
use bsp_media::still::{self, Fit};
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};

fn clip() -> (Mp4File, usize) {
    let path = PathBuf::from(std::env::var_os("BSP_DECODE_CLIP").expect("BSP_DECODE_CLIP"));
    let file = Mp4File::open(&path).unwrap();
    let track = file.video_track().unwrap();
    (file, track)
}

/// Decodes the samples up to `last` from a flush and takes each `wanted` frame into system memory;
/// the time it took and the frames taken.
fn reach(decoder: &mut Decoder, samples: &[Vec<u8>], wanted: Wanted<'_>) -> (Duration, usize) {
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
    (since(started), taken)
}

fn since(started: Timestamp) -> Duration {
    let hns = QpcClock.now().since(started).as_hns();
    Duration::from_nanos(u64::try_from(hns).unwrap() * 100)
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

/// The decoder `BSP_DECODE_WAY` names: `vendor` for the vendor's own, `d3d11` (the default) for
/// Windows' interface, on the graphics card whose name has `BSP_DECODE_CARD` in it, on the app's
/// device or, with `BSP_DECODE_DEVICE=own`, on one as the recorder has it.
fn decoder(config: &bsp_media::VideoConfig, held: usize) -> Decoder {
    let card = std::env::var("BSP_DECODE_CARD").unwrap_or_default();
    let adapters = bsp_gpu::list_adapters().unwrap();
    let named = adapters.iter().find(|adapter| !card.is_empty() && adapter.name.contains(&card));
    let choice = named.map_or(AdapterChoice::HighPerformance, |own| AdapterChoice::Luid(own.luid));
    if std::env::var("BSP_DECODE_WAY").is_ok_and(|way| way == "vendor") {
        return Decoder::open(&bsp_decode::Gpu::of(choice).unwrap(), config, held).unwrap();
    }
    let adapter = Adapter::find(choice).unwrap();
    // The app's device is made without the driver's own threads.
    let device = if std::env::var("BSP_DECODE_DEVICE").is_ok_and(|kind| kind == "own") {
        Arc::new(GpuDevice::on(&adapter).unwrap())
    } else {
        GpuDevice::shared(adapter.info().luid).unwrap()
    };
    Decoder::on(&device, config, held).unwrap()
}

/// What decoding costs while a clip plays, and how fast it goes: `BSP_DECODE_SECONDS` of the clip (10)
/// at its own rate, `BSP_DECODE_BATCH` frames (1) at each wake; a rate of `0` decodes without a wait.
/// `BSP_DECODE_TAKE=0` decodes every frame and takes none out, and with `BSP_DECODE_WAY=read` the
/// samples are only read, the part no decoder can save. A sampler beside it reads the processor time
/// and the memory of this process.
#[test]
#[ignore = "measure: decoding at a clip's own rate; BSP_DECODE_CLIP names the clip"]
fn a_clip_decoded_at_its_own_rate_with_the_frames_left_on_the_card() {
    const HELD: usize = 4;
    let number = |name: &str, default: u32| {
        std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(default)
    };
    let (seconds, batch) = (number("BSP_DECODE_SECONDS", 10), number("BSP_DECODE_BATCH", 1));
    let (file, track) = clip();
    let spec = file.track(track).unwrap().spec.as_video().unwrap();
    let fps = number("BSP_DECODE_RATE", spec.frame_rate.rounded());
    let frames = usize::try_from(seconds * spec.frame_rate.rounded()).unwrap();
    let frames = frames.min(file.samples(track).len());
    let is_read_alone = std::env::var("BSP_DECODE_WAY").is_ok_and(|way| way == "read");
    let is_taken = number("BSP_DECODE_TAKE", 1) > 0;
    let wanted: Wanted<'_> = &|_| is_taken;
    let mut decoder = (!is_read_alone).then(|| decoder(&spec.config, HELD + 1));
    if let Some(decoder) = &mut decoder {
        decoder.prime().unwrap();
    }
    let (mut sample, mut held, mut out) = (Vec::new(), VecDeque::new(), 0_usize);
    let started = QpcClock.now();
    for index in 0..frames {
        let at = u32::try_from(index).unwrap();
        if fps > 0 && at.is_multiple_of(batch) {
            let due = Duration::from_secs(1) * at / fps;
            #[expect(
                clippy::disallowed_methods,
                reason = "the measurement plays at the clip's rate"
            )]
            std::thread::sleep(due.saturating_sub(since(started)));
        }
        file.read_sample(track, index, &mut sample).unwrap();
        let Some(decoder) = &mut decoder else { continue };
        decoder.send(&mut sample, i64::from(at), wanted).unwrap();
        while let Some(output) = decoder.receive(wanted).unwrap() {
            held.push_back(output);
            out += 1;
            if held.len() > HELD {
                held.pop_front();
            }
        }
    }
    while let Some(output) = decoder.as_mut().and_then(|decoder| decoder.drain(wanted).unwrap()) {
        drop(output);
        out += 1;
    }
    println!("{out} of {frames} frames in {:.0?}", since(started));
    assert!(out == frames || is_read_alone);
}

/// What stands before the first frame: the device, the decoder, a keyframe into system memory; each a
/// second time as well, with the ones before still open.
#[test]
#[ignore = "measure: opening a decoder; BSP_DECODE_CLIP names the clip"]
fn the_way_to_a_first_frame_cold_and_again() {
    let (file, track) = clip();
    let config = file.track(track).unwrap().spec.as_video().unwrap().config.clone();
    let mut key = Vec::new();
    file.read_sample(track, 0, &mut key).unwrap();
    let mut kept = Vec::new();
    for round in 0..3 {
        let started = QpcClock.now();
        let choice = AdapterChoice::HighPerformance;
        let device = Arc::new(GpuDevice::on(&Adapter::find(choice).unwrap()).unwrap());
        let with_device = since(started);
        for again in 0..2 {
            let started = QpcClock.now();
            let mut decoder = Decoder::on(&device, &config, 2).unwrap();
            decoder.prime().unwrap();
            let open = since(started);
            let started = QpcClock.now();
            decoder.send(&mut key.clone(), 0, EVERY).unwrap();
            let frame = decoder.receive(EVERY).unwrap().unwrap().into_host().unwrap();
            let first = since(started);
            assert!(frame.is_some());
            println!(
                "round {round}.{again}: device {with_device:.1?}, decoder {open:.1?}, first frame in \
                 memory {first:.1?}"
            );
            kept.push(decoder);
        }
    }
}

/// The library's pictures: `BSP_DECODE_STILLS` keyframes of the clip (24), 480 pixels wide, the way
/// they were made until the card made them (the vendor's decoder for each, the frame into memory and
/// averaged there), one maker for each, and all of them from one maker.
#[test]
#[ignore = "measure: many stills; BSP_DECODE_CLIP names the clip"]
fn many_stills_with_a_decoder_for_each_and_with_one_for_all() {
    const WIDTH: u32 = 480;
    let _hardware = hardware();
    let path = PathBuf::from(std::env::var_os("BSP_DECODE_CLIP").expect("BSP_DECODE_CLIP"));
    let (file, track) = clip();
    let count = std::env::var("BSP_DECODE_STILLS").ok().and_then(|n| n.parse().ok()).unwrap_or(24);
    let length = file.duration();
    let times: Vec<TimeSpan> =
        (0..count).map(|at| TimeSpan::from_hns(length.as_hns() * at / count)).collect();
    let gpu = process().unwrap();
    // What the process opens once is no part of any way.
    let _device = gpu.device().unwrap();
    let in_memory = |at: TimeSpan| {
        let shown = still::shown(&file, at, TimeSpan::ZERO).unwrap();
        let config = &file.track(track).unwrap().spec.as_video().unwrap().config;
        let mut decoder = Decoder::open(&gpu, config, 1).unwrap();
        decoder.prime().unwrap();
        let mut sample = Vec::new();
        file.read_sample(track, shown.key, &mut sample).unwrap();
        decoder.send(&mut sample, 0, EVERY).unwrap();
        let output = decoder.receive(EVERY).unwrap().or_else(|| decoder.drain(EVERY).unwrap());
        let frame = output.unwrap().into_host().unwrap().unwrap();
        still::to_rgba(&frame, Fit::Width(WIDTH), &config.info())
    };
    let still = |at| Still { path: &path, at, earliest: TimeSpan::ZERO, width: WIDTH };
    for round in 0..3 {
        let started = QpcClock.now();
        let old: Vec<_> = times.iter().map(|at| in_memory(*at)).collect();
        let (before, started) = (since(started), QpcClock.now());
        let each: Vec<_> =
            times.iter().map(|at| Maker::on(gpu.clone()).still(still(*at)).unwrap()).collect();
        let (alone, started) = (since(started), QpcClock.now());
        let mut all = Vec::new();
        let queue = times.iter().map(|at| ((), still(*at)));
        Maker::on(gpu.clone()).many(queue, &mut |(), made| all.push(made.unwrap()));
        let together = since(started);
        assert!(each == all, "a picture depends on what was made before it");
        let off = old.iter().zip(&all).flat_map(|(old, new)| old.pixels.iter().zip(&new.pixels));
        let off = off.map(|(old, new)| old.abs_diff(*new)).max().unwrap();
        println!(
            "round {round}: {count} stills, in memory {before:.1?}, a maker for each {alone:.1?}, \
             one for all {together:.1?}, at most {off} apart"
        );
    }
}
