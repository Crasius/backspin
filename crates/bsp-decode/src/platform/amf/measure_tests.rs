//! The performance numbers of AMF's decoder (ignored: `measure`; run alone, release,
//! `--ignored --test-threads=1 decode_rate`, without game mode): the decode rate with the
//! read-back at 1440p144 and 2160p60 per codec and the process's private bytes with one clip
//! open. Here and not in `tests/amf/` because the memory counter is a Win32 call, and unsafe
//! code lives in `platform/` (RS-DONT-03).
//!
//! The clips are in `tmp/amf-measure/` (never committed): `FFmpeg`'s test pattern at 2560 x 1440
//! and 144 fps and at 3840 x 2160 and 60 fps, 5 s, a keyframe a second, made as
//! `tests/fixtures/README.md` makes its 1440p clips, with the size and rate changed. A missing
//! clip is named and skipped.

use std::path::PathBuf;
use std::time::Duration;

use bsp_media::Mp4File;
use bsp_model::time::{Clock, QpcClock};
use bsp_testkit::Watchdog;

use crate::test_support::hardware;
use crate::{Backend, Decoder, process, select};

const AMD: u32 = 0x1002;

fn measure_clip(name: &str) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?).join("../../tmp/amf-measure");
    let path = root.join(format!("{name}.mp4"));
    path.is_file().then_some(path)
}

/// The process's private bytes (`PrivateUsage`).
#[expect(unsafe_code, reason = "one Win32 call for the measurement")]
fn private_bytes() -> usize {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a plain struct of numbers; all zeros is a valid value.
    let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap();
    // SAFETY: no arguments; the pseudo handle of this process needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: a process handle and a struct of the size passed.
    let ok = unsafe {
        GetProcessMemoryInfo(process, (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(), size)
    };
    assert_ne!(ok, 0, "GetProcessMemoryInfo");
    counters.PrivateUsage
}

#[test]
#[ignore = "measure: AMF's decode rate with the read-back and the memory of one open clip"]
fn decode_rate_with_the_read_back_at_1440p144_and_2160p60_per_codec() {
    let _watchdog = Watchdog::new("amf-measure", Duration::from_mins(5));
    let _hardware = hardware();
    let adapters = bsp_gpu::list_adapters().unwrap();
    let adapter = adapters.iter().find(|adapter| adapter.vendor == AMD).expect("an AMD adapter");
    select(Some(&adapter.luid.into()));
    let gpu = process().unwrap();
    assert_eq!(gpu.backend(), Backend::Amf, "{}", gpu.name());
    println!("decoding on {} (driver {:#x})", gpu.name(), gpu.driver());
    for name in ["av1", "hevc", "h264"]
        .iter()
        .flat_map(|codec| ["1440p144", "2160p60"].map(|size| format!("{codec}-{size}")))
    {
        let Some(path) = measure_clip(&name) else {
            println!("{name}: no tmp/amf-measure/{name}.mp4; not measured");
            continue;
        };
        let file = Mp4File::open(&path).unwrap();
        let track = file.video_track().unwrap();
        let config = file.track(track).unwrap().spec.as_video().unwrap().config.clone();
        let samples = file.samples(track).len();
        let before = private_bytes();
        let mut decoder = Decoder::open(&gpu, &config, 8).unwrap();
        let started = QpcClock.now();
        decoder.prime().unwrap();
        let (mut sample, mut frames) = (Vec::new(), 0_usize);
        for index in 0..samples {
            file.read_sample(track, index, &mut sample).unwrap();
            decoder.send(&mut sample, i64::try_from(index).unwrap()).unwrap();
            while let Some(decoded) = decoder.receive().unwrap() {
                drop(decoded.into_host().unwrap());
                frames += 1;
            }
        }
        while let Some(decoded) = decoder.drain().unwrap() {
            drop(decoded.into_host().unwrap());
            frames += 1;
        }
        let elapsed_ms = usize::try_from(QpcClock.now().since(started).as_hns() / 10_000).unwrap();
        let open = private_bytes();
        drop(decoder);
        let fps = (frames * 1000).checked_div(elapsed_ms).unwrap();
        let mib = |bytes: usize| bytes >> 20;
        println!(
            "{name}: {frames}/{samples} frames in {elapsed_ms} ms = {fps} fps with the read-back; \
             private bytes {} MiB before, {} MiB with the clip open (+{} MiB)",
            mib(before),
            mib(open),
            mib(open.saturating_sub(before)),
        );
        assert_eq!(frames, samples, "{name}: every sample's frame");
    }
    select(None);
}
