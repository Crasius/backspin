//! The WGC callback's hand-over (`super`): the frames' formats and sizes reach the video thread,
//! and the views are kept for the surfaces that come again and no others. It needs a D3D11 device,
//! so the default test run skips it; run it when no game runs:
//! `cargo test -p bsp-engine -- --ignored captured_surfaces --nocapture`.

use std::sync::atomic::Ordering;

use bsp_model::units::{CaptureFormat, HdrLevels};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use super::*;
use crate::platform::surface::{bgra_surface, scrgb_surface};

/// The callback with the hand-off's other end; its frames are stamped 1, 2, 3 and so on.
struct Callback {
    device: Arc<GpuDevice>,
    out: Arc<CaptureHandOff>,
    counters: Arc<StageCounters>,
    sink: CaptureSink,
    frames: i64,
}

impl Callback {
    fn new() -> Self {
        let device = Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).expect("a D3D11 device"));
        let (out, counters) = (Arc::new(CaptureHandOff::new()), Arc::new(StageCounters::default()));
        let sink = CaptureSink::new(Arc::clone(&device), Arc::clone(&out), Arc::clone(&counters));
        Self { device, out, counters, sink, frames: 0 }
    }

    fn deliver(&mut self, texture: &ID3D11Texture2D, size: FrameSize, format: CaptureFormat) {
        self.frames += 1;
        let (buffer, time) = (CaptureBuffer::of(texture.clone()), Timestamp::from_hns(self.frames));
        self.sink.on_frame(CapturedFrame { buffer, size, format, time });
    }

    fn arrived(&self) -> CaptureLease {
        let (lease, at) = self.out.pop().expect("the frame was handed on");
        assert_eq!(at, Timestamp::from_hns(self.frames), "with its stamp");
        lease
    }
}

/// An SDR display that turns HDR, another white level, and SDR again; then a window that becomes
/// smaller than the surface of a frame on its way.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn captured_surfaces_arrive_in_the_size_and_format_of_their_frame() {
    let mut callback = Callback::new();
    let (size, smaller) = (FrameSize::new(64, 32), FrameSize::new(48, 32));
    let sdr = bgra_surface(&callback.device, size, &vec![0; 64 * 32 * 4]);
    let hdr = scrgb_surface(&callback.device, size);
    let bright = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };
    let dim = HdrLevels { sdr_white_nits: 120, peak_nits: 600 };
    let frames = [
        (&sdr, size, CaptureFormat::Bgra8),
        (&hdr, size, CaptureFormat::Rgba16Float(bright)),
        (&hdr, size, CaptureFormat::Rgba16Float(dim)),
        (&sdr, size, CaptureFormat::Bgra8),
        (&sdr, smaller, CaptureFormat::Bgra8),
    ];
    for (texture, size, format) in frames {
        callback.deliver(texture, size, format);
        let lease = callback.arrived();
        assert_eq!((lease.size(), lease.texture().format()), (size, format));
        assert_eq!(lease.texture().texture(), texture, "the surface itself");
    }
    let read = |counter: &std::sync::atomic::AtomicU64| counter.load(Ordering::Relaxed);
    assert_eq!((read(&callback.counters.captured), read(&callback.counters.dropped)), (5, 0));
}

/// WGC hands out the surfaces of its pool in turn, and those of a new pool after a rebuild.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn captured_surfaces_get_one_view_each_and_old_pools_leave_none() {
    let mut callback = Callback::new();
    let size = FrameSize::new(64, 32);
    let pool = |device: &GpuDevice| -> Vec<_> {
        (0..BUFFERS).map(|_| bgra_surface(device, size, &vec![0; 64 * 32 * 4])).collect()
    };
    for _ in 0..2 {
        let surfaces = pool(&callback.device);
        let mut round = || -> Vec<_> {
            let views = surfaces.iter().map(|surface| {
                callback.deliver(surface, size, CaptureFormat::Bgra8);
                Arc::clone(&callback.arrived().view)
            });
            views.collect()
        };
        let (first, second) = (round(), round());
        assert!(first.iter().zip(&second).all(|(a, b)| Arc::ptr_eq(a, b)), "kept for each");
        assert_eq!(callback.sink.views.len(), BUFFERS, "and for no surface of the pool before");
    }
}
