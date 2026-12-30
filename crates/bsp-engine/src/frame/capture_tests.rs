//! The WGC callback's hand-over (`super`): the frames' formats and sizes reach the video thread, a
//! surface no shader may read as a copy, and one nobody can read is no newest frame. It needs a
//! D3D11 device, so the default test run skips it; run it when no game runs:
//! `cargo test -p bsp-engine -- --ignored captured_surfaces --nocapture`.

use std::sync::atomic::Ordering;

use bsp_model::units::{CaptureFormat, HdrLevels};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use super::*;
use crate::platform::surface::{bgra_surface, copy_only_surface, read_bgra, scrgb_surface};

/// The callback with the hand-off's other end; its frames are stamped 1, 2, 3 and so on.
struct Callback {
    device: Arc<GpuDevice>,
    out: Arc<CaptureHandOff>,
    newest: Arc<NewestFrame>,
    counters: Arc<StageCounters>,
    sink: CaptureSink,
    frames: i64,
}

impl Callback {
    fn new() -> Self {
        let device = Arc::new(GpuDevice::new(crate::e2e_gpu::adapter()).expect("a D3D11 device"));
        let (out, counters) = (Arc::new(CaptureHandOff::new()), Arc::new(StageCounters::default()));
        let newest = Arc::new(NewestFrame::default());
        let sink = CaptureSink::new(
            Arc::clone(&device),
            Arc::clone(&out),
            Arc::clone(&newest),
            Arc::clone(&counters),
        );
        Self { device, out, newest, counters, sink, frames: 0 }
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

/// Regression: the frame was lost, and every one after it, when a pool's surfaces were not made for
/// a shader. The copies are as many as are out at once, and a readable pool after it needs none.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn captured_surfaces_no_shader_may_read_arrive_as_copies() {
    let mut callback = Callback::new();
    let size = FrameSize::new(64, 32);
    let picture = |shade: u8| vec![shade; 64 * 32 * 4];
    let mut out = std::collections::VecDeque::new();
    for shade in 1..=9 {
        let surface = copy_only_surface(&callback.device, size, &picture(shade));
        callback.deliver(&surface, size, CaptureFormat::Bgra8);
        let lease = callback.arrived();
        assert_ne!(lease.texture().texture(), &surface);
        out.push_back((lease, shade));
        if out.len() == 3 {
            let (oldest, shade) = out.pop_front().expect("three are out");
            let texture = oldest.texture().texture();
            assert_eq!(read_bgra(&callback.device, texture, size), picture(shade), "its own copy");
        }
    }
    assert_eq!(callback.sink.copies.len(), 3);
    let readable = bgra_surface(&callback.device, FrameSize::new(48, 32), &vec![0; 48 * 32 * 4]);
    callback.deliver(&readable, FrameSize::new(48, 32), CaptureFormat::Bgra8);
    assert_eq!(callback.arrived().texture().texture(), &readable);
    assert!(callback.sink.copies.is_empty());
}

/// Regression: the stuck check saw frames nobody could read and left the capture as it was.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn captured_surfaces_nobody_can_read_are_not_the_newest_frame() {
    let mut callback = Callback::new();
    let size = FrameSize::new(64, 32);
    let surface = bgra_surface(&callback.device, size, &vec![0; 64 * 32 * 4]);
    let hdr = CaptureFormat::Rgba16Float(HdrLevels { sdr_white_nits: 200, peak_nits: 1000 });
    callback.deliver(&surface, size, hdr);
    assert!(callback.out.pop().is_none());
    assert_eq!(callback.newest.get(), None);
    assert_eq!(callback.counters.dropped.load(Ordering::Relaxed), 1, "it is counted");
    callback.deliver(&surface, size, CaptureFormat::Bgra8);
    assert_eq!(callback.newest.get(), Some(Timestamp::from_hns(2)));
}
