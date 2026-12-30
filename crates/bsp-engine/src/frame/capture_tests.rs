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
    /// The video thread's.
    copies: Copies,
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
        let copies = Copies::new(Arc::clone(&device), Arc::clone(&newest));
        Self { device, out, newest, counters, sink, copies, frames: 0 }
    }

    fn deliver(&mut self, texture: &ID3D11Texture2D, size: FrameSize, format: CaptureFormat) {
        self.deliver_in(CaptureBuffer::of(texture.clone()), size, format);
    }

    fn deliver_in(&mut self, buffer: CaptureBuffer, size: FrameSize, format: CaptureFormat) {
        self.frames += 1;
        let time = Timestamp::from_hns(self.frames);
        self.sink.on_frame(CapturedFrame { buffer, size, format, time });
    }

    fn arrived(&mut self) -> CaptureLease {
        let arrival = self.out.pop().expect("the frame was handed on");
        assert_eq!(arrival.time(), Timestamp::from_hns(self.frames), "with its stamp");
        self.copies.lease(arrival).expect("a texture the passes read")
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
        assert_eq!((lease.texture().size(), lease.texture().format()), (size, format));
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
    assert_eq!(callback.copies.textures.len(), 3);
    let readable = bgra_surface(&callback.device, FrameSize::new(48, 32), &vec![0; 48 * 32 * 4]);
    callback.deliver(&readable, FrameSize::new(48, 32), CaptureFormat::Bgra8);
    assert_eq!(callback.arrived().texture().texture(), &readable);
    assert!(callback.copies.textures.is_empty());
}

/// Regression: the copy was queued in the callback, so a frame that was pushed out of the hand-off
/// went back while the card was still to read it. It is queued for a frame the video thread takes,
/// and that one waits until the card ran it.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter"]
fn captured_surfaces_are_read_by_nothing_before_the_video_thread_takes_them() {
    let mut callback = Callback::new();
    let size = FrameSize::new(64, 32);
    let surface = copy_only_surface(&callback.device, size, &vec![0; 64 * 32 * 4]);
    let mut backs = Vec::new();
    for _ in 0..=CAPTURE_DEPTH {
        let (tells, back) = std::sync::mpsc::channel();
        callback.deliver_in(
            CaptureBuffer::telling(surface.clone(), tells),
            size,
            CaptureFormat::Bgra8,
        );
        backs.push(back);
    }
    let is_back = |back: &std::sync::mpsc::Receiver<()>| {
        back.try_recv() == Err(std::sync::mpsc::TryRecvError::Disconnected)
    };
    assert!(is_back(&backs[0]), "pushed out, and read by nothing");
    assert_eq!(callback.newest.get(), None, "nobody knows yet whether it can be read");
    let mut held = Held::new(Arc::clone(&callback.device)).unwrap();
    let arrival = callback.out.pop().expect("the frame was handed on");
    let taken = callback.copies.lease(arrival).expect("a copy");
    assert_eq!(callback.newest.get(), Some(Timestamp::from_hns(2)));
    // The pacer leaves it out.
    held.done(taken, false);
    held.give_back();
    assert!(!is_back(&backs[1]), "nothing was sent to the card yet");
    // An encoder that takes a picture sends it, and the thread that sleeps then has to wake for it.
    callback.device.sent_by_reader();
    assert!(held.ask(), "one is out");
    held.finish();
    assert!(is_back(&backs[1]));
    assert!(!held.ask(), "none is out");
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
