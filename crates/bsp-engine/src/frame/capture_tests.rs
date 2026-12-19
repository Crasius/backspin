//! The WGC callback's copy on the GPU (`super`): the capture pool follows the format of the
//! frames, so a session rebuilt on an HDR display goes on with FP16 frames and their levels. It
//! needs a D3D11 device, so the default test run skips it; run it when no game runs:
//! `cargo test -p bsp-engine -- --ignored capture_pool --nocapture`.

use std::sync::atomic::Ordering;
use std::time::Duration;

use bsp_model::units::HdrLevels;
use bsp_testkit::Watchdog;

use super::*;
use crate::platform::surface::{bgra_surface, scrgb_surface};

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn the_capture_pool_follows_the_format_of_the_frames() {
    let _watchdog = Watchdog::new("capture pool format", Duration::from_secs(60));
    let device = Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).expect("a D3D11 device"));
    let out = Arc::new(CaptureHandOff::new());
    let counters = Arc::new(StageCounters::default());
    let mut sink = CaptureSink::new(Arc::clone(&device), Arc::clone(&out), Arc::clone(&counters));
    let size = FrameSize::new(64, 32);
    let sdr = bgra_surface(&device, size, &vec![0; 64 * 32 * 4]);
    let hdr = scrgb_surface(&device, size);
    let bright = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };
    let dim = HdrLevels { sdr_white_nits: 120, peak_nits: 600 };
    // SDR, then HDR after a rebuild, another white level, and SDR again.
    let frames = [
        (&sdr, CaptureFormat::Bgra8),
        (&hdr, CaptureFormat::Rgba16Float(bright)),
        (&hdr, CaptureFormat::Rgba16Float(dim)),
        (&sdr, CaptureFormat::Bgra8),
    ];
    for (n, (texture, format)) in (1_i64..).zip(frames) {
        let time = Timestamp::from_hns(n);
        sink.on_frame(&CapturedFrame { texture, size, format, time });
        let (lease, at) = out.pop().expect("the frame was copied");
        assert_eq!((lease.texture().format(), at), (format, time));
    }
    let read = |counter: &std::sync::atomic::AtomicU64| counter.load(Ordering::Relaxed);
    assert_eq!((read(&counters.captured), read(&counters.dropped)), (4, 0));
}
