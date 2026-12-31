//! What it costs to get to a frame (ignored: `measure`; run alone, release, on a quiet PC). The
//! clip is the file `BSP_DECODE_CLIP` names: a recording, or the pattern clip that the export's
//! measurement in bsp-engine keeps.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bsp_decode::stills::{Maker, Still};
use bsp_decode::test_support::hardware;
use bsp_decode::{Decoder, Room, process};
use bsp_gpu::{Adapter, AdapterChoice, GpuDevice};
use bsp_media::{FrameData, Mp4File};
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};

fn clip() -> (Mp4File, usize) {
    let path = PathBuf::from(std::env::var_os("BSP_DECODE_CLIP").expect("BSP_DECODE_CLIP"));
    let file = Mp4File::open(&path).unwrap();
    let track = file.video_track().unwrap();
    (file, track)
}

/// Decodes `frames` from a flush and takes those from `from` on into system memory; the time it took and
/// the frames taken.
fn reach(decoder: &mut Decoder, frames: &[FrameData], from: usize) -> (Duration, usize) {
    let started = QpcClock.now();
    decoder.flush();
    decoder.prime().unwrap();
    let mut taken = 0;
    for data in frames {
        if let Some(decoded) = decoder.send(data, data.frame() >= from).unwrap() {
            drop(decoded.into_host().unwrap());
            taken += 1;
        }
    }
    (since(started), taken)
}

/// The room for a decoder of the video `track` of `file` with `held` pictures out at once.
fn room(file: &Mp4File, track: usize, held: usize) -> Room {
    Room { held, is_reordered: file.track(track).unwrap().is_reordered() }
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
        let mut data = FrameData::default();
        file.read_frame(track, index, &mut data).unwrap();
        data
    };
    let frames: Vec<FrameData> = (0..gop).map(read).collect();
    let mut decoder = Decoder::open(&gpu, &config, room(&file, track, 1)).unwrap();
    for (name, from) in [("every frame", 0), ("the last one", gop - 1)] {
        let mut runs: Vec<_> = (0..5).map(|_| reach(&mut decoder, &frames, from)).collect();
        runs.sort_unstable();
        let (took, taken) = runs[2];
        println!("{}: frame {gop} of its GOP, {name}: {taken} taken, {took:.1?}", gpu.name());
    }
}

/// The device of the graphics card whose name has `BSP_DECODE_CARD` in it: the app's or, with
/// `BSP_DECODE_DEVICE=own`, one as the recorder has it.
fn device() -> Arc<GpuDevice> {
    let card = std::env::var("BSP_DECODE_CARD").unwrap_or_default();
    let adapters = bsp_gpu::list_adapters().unwrap();
    let named = adapters.iter().find(|adapter| !card.is_empty() && adapter.name.contains(&card));
    let choice = named.map_or(AdapterChoice::HighPerformance, |own| AdapterChoice::Luid(own.luid));
    let adapter = Adapter::find(choice).unwrap();
    // The app's device is made without the driver's own threads.
    if std::env::var("BSP_DECODE_DEVICE").is_ok_and(|kind| kind == "own") {
        Arc::new(GpuDevice::on(&adapter).unwrap())
    } else {
        GpuDevice::shared(adapter.info().luid).unwrap()
    }
}

/// A decoder on that device.
fn decoder(config: &bsp_media::VideoConfig, room: Room) -> Decoder {
    Decoder::on(&device(), config, room).unwrap()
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
    let room = room(&file, track, HELD + 1);
    let mut decoder = (!is_read_alone).then(|| decoder(&spec.config, room));
    if let Some(decoder) = &mut decoder {
        decoder.prime().unwrap();
    }
    let (mut data, mut held, mut out) = (FrameData::default(), VecDeque::new(), 0_usize);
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
        file.read_frame(track, index, &mut data).unwrap();
        let Some(decoder) = &mut decoder else { continue };
        held.push_back(decoder.send(&data, is_taken).unwrap());
        out += 1;
        if held.len() > HELD {
            held.pop_front();
        }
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
    let mut key = FrameData::default();
    file.read_start(track, 0, &mut key).unwrap();
    let room = room(&file, track, 2);
    let mut kept = Vec::new();
    for round in 0..3 {
        let started = QpcClock.now();
        let choice = AdapterChoice::HighPerformance;
        let device = Arc::new(GpuDevice::on(&Adapter::find(choice).unwrap()).unwrap());
        let with_device = since(started);
        for again in 0..2 {
            let started = QpcClock.now();
            let mut decoder = Decoder::on(&device, &config, room).unwrap();
            decoder.prime().unwrap();
            let open = since(started);
            let started = QpcClock.now();
            decoder.send(&key, true).unwrap().unwrap().into_host().unwrap();
            let first = since(started);
            println!(
                "round {round}.{again}: device {with_device:.1?}, decoder {open:.1?}, first frame in \
                 memory {first:.1?}"
            );
            kept.push(decoder);
        }
    }
}

/// The library's pictures: `BSP_DECODE_STILLS` keyframes of the clip (24), 480 pixels wide, one maker
/// for each, and all of them from one maker.
#[test]
#[ignore = "measure: many stills; BSP_DECODE_CLIP names the clip"]
fn many_stills_with_a_decoder_for_each_and_with_one_for_all() {
    const WIDTH: u32 = 480;
    let _hardware = hardware();
    let path = PathBuf::from(std::env::var_os("BSP_DECODE_CLIP").expect("BSP_DECODE_CLIP"));
    let (file, _) = clip();
    let count = std::env::var("BSP_DECODE_STILLS").ok().and_then(|n| n.parse().ok()).unwrap_or(24);
    let length = file.duration();
    let times: Vec<TimeSpan> =
        (0..count).map(|at| TimeSpan::from_hns(length.as_hns() * at / count)).collect();
    let gpu = process().unwrap();
    // What the process opens once is no part of any way.
    let _device = gpu.device().unwrap();
    let still = |at| Still { path: &path, at, earliest: TimeSpan::ZERO, width: WIDTH };
    for round in 0..3 {
        let started = QpcClock.now();
        let each: Vec<_> =
            times.iter().map(|at| Maker::on(gpu.clone()).still(still(*at)).unwrap()).collect();
        let (alone, started) = (since(started), QpcClock.now());
        let mut all = Vec::new();
        let queue = times.iter().map(|at| ((), still(*at)));
        Maker::on(gpu.clone()).many(queue, &mut |(), made| all.push(made.unwrap()));
        let together = since(started);
        assert!(each == all, "a picture depends on what was made before it");
        println!(
            "round {round}: {count} stills, a maker for each {alone:.1?}, one for all {together:.1?}"
        );
    }
}

/// One clip of the measurement below: where it is, how many frames of it, how many at each wake.
struct Played {
    file: Mp4File,
    track: usize,
    frames: usize,
    fps: u32,
    batch: u32,
}

impl Played {
    fn of(path: &std::path::Path, seconds: u32, batch: u32) -> Self {
        let file = Mp4File::open(path).unwrap();
        let track = file.video_track().unwrap();
        let fps = file.track(track).unwrap().spec.as_video().unwrap().frame_rate.rounded();
        let frames = usize::try_from(seconds * fps).unwrap().min(file.samples(track).len());
        Self { file, track, frames, fps, batch }
    }

    /// Its frames into `decoder` at its own rate from `started` on, four kept as a player keeps them; the
    /// latest one, after the time it was due.
    fn run(&self, decoder: &mut Decoder, started: Timestamp) -> Duration {
        const HELD: usize = 4;
        let (mut data, mut held, mut latest) =
            (FrameData::default(), VecDeque::new(), Duration::ZERO);
        for index in 0..self.frames {
            let at = u32::try_from(index).unwrap();
            let due = Duration::from_secs(1) * (at - at % self.batch) / self.fps;
            if at.is_multiple_of(self.batch) {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the measurement plays at the clip's rate"
                )]
                std::thread::sleep(due.saturating_sub(since(started)));
            }
            self.file.read_frame(self.track, index, &mut data).unwrap();
            held.push_back(decoder.send(&data, true).unwrap());
            if held.len() > HELD {
                held.pop_front();
            }
            latest = latest.max(since(started).saturating_sub(due));
        }
        latest
    }
}

/// What a second video costs beside a clip that plays: the clip of `BSP_DECODE_CLIP`, and the one of
/// `BSP_DECODE_BESIDE` `BSP_DECODE_LAYERS` times (1), each at its own rate on a thread with a decoder of
/// its own, all on one device. `BSP_DECODE_BATCH` and `BSP_DECODE_LAYER_BATCH` are the frames at each
/// wake. A sampler beside it reads the processor time and the memory of this process.
#[test]
#[ignore = "measure: videos beside a clip; BSP_DECODE_CLIP and BSP_DECODE_BESIDE name the clips"]
fn videos_decoded_beside_a_clip_each_at_its_own_rate() {
    let number = |name: &str, default: u32| {
        std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(default)
    };
    let named = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
    let seconds = number("BSP_DECODE_SECONDS", 10);
    let mut clips =
        vec![Played::of(&named("BSP_DECODE_CLIP"), seconds, number("BSP_DECODE_BATCH", 4))];
    for _ in 0..number("BSP_DECODE_LAYERS", 1) {
        let batch = number("BSP_DECODE_LAYER_BATCH", 1);
        clips.push(Played::of(&named("BSP_DECODE_BESIDE"), seconds, batch));
    }
    let started = QpcClock.now();
    let mut decoders: Vec<Decoder> = Vec::new();
    for clip in &clips {
        let config = &clip.file.track(clip.track).unwrap().spec.as_video().unwrap().config;
        let mut own = decoder(config, room(&clip.file, clip.track, 5));
        own.prime().unwrap();
        decoders.push(own);
    }
    println!("{} decoders open in {:.1?}", decoders.len(), since(started));
    let started = QpcClock.now();
    let late: Vec<Duration> = std::thread::scope(|scope| {
        let runs: Vec<_> = clips
            .iter()
            .zip(&mut decoders)
            .map(|(clip, decoder)| scope.spawn(move || clip.run(decoder, started)))
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    println!("in {:.0?}, the latest frame of each after its time: {late:.1?}", since(started));
}

/// How many decoders of one clip a card has open at once, each with a picture out: up to
/// `BSP_DECODE_LAYERS` (64), or until the card says no.
#[test]
#[ignore = "measure: decoders open at once; BSP_DECODE_CLIP names the clip"]
fn decoders_open_at_once_until_the_card_says_no() {
    let most = std::env::var("BSP_DECODE_LAYERS").ok().and_then(|n| n.parse().ok()).unwrap_or(64);
    let (file, track) = clip();
    let config = file.track(track).unwrap().spec.as_video().unwrap().config.clone();
    let mut key = FrameData::default();
    file.read_start(track, 0, &mut key).unwrap();
    let mut open = Vec::new();
    let refusal = (0..most).find_map(|_| {
        let made =
            Decoder::on(&device(), &config, room(&file, track, 5)).and_then(|mut decoder| {
                decoder.prime()?;
                let picture = decoder.send(&key, true)?;
                Ok((decoder, picture))
            });
        made.map(|made| open.push(made)).err()
    });
    println!("{} open at once, then {refusal:?}", open.len());
}
