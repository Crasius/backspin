//! The buffers a layer of the window is drawn into and the desktop reads, the interface's or a film's:
//! a flip-model swap chain of two for a `DirectComposition` visual (`super::tree`).
//!
//! - **A frame needs a slot.** The chain holds one finished frame at most and gives a slot when the
//!   desktop took it ([`Chain::slot`]). So a frame is drawn as late as it can be, with the latest input,
//!   and nothing blocks when it is shown. A slot stays taken until a frame is shown with it.
//! - **The first frame needs one too**, which the chain has from the start. One that was shown without
//!   it would leave the chain a slot too many for good, and each frame after would wait behind another.
//! - **The desktop may refuse a frame** ([`Shown::NotYet`]), which then never was: whatever goes with it
//!   stays as it is, and the same frame is shown again.
//! - **A display that is off gives no slots**, and neither does a locked PC. A wait ends then without
//!   one.
//! - **Alpha.** The interface has it only while a film stands below it: the desktop puts an opaque
//!   layer on the screen without mixing it with anything.
//! - The slot's handle belongs to the chain and is closed with it.
//! - **The desktop may wait for whoever makes one, gives it another size or lets go of it**, so each does it
//!   before all others get a turn (`crate::leaving`).
#![expect(unsafe_code, reason = "DXGI swap chain calls and the wait for its slot")]

use std::sync::Arc;
use std::time::Duration;

use bsp_gpu::Turn;
use windows::Win32::Foundation::{HANDLE, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_WAS_STILL_DRAWING, DXGI_FRAME_STATISTICS, DXGI_PRESENT_DO_NOT_WAIT,
    DXGI_PRESENT_PARAMETERS, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGIOutput,
    IDXGISwapChain2,
};
#[cfg(test)]
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::core::{Interface as _, Owned};

use super::Card;
use super::bell::{Bell, Rang, Woke};
#[cfg(test)]
use super::stuck::{self, Stuck};
use crate::error::{CallContext as _, DrawError, created};
use crate::leaving::Swift;

/// How many buffers a chain has. The desktop reads one while the next is drawn, and each keeps what was
/// drawn into it last.
pub(crate) const BUFFERS: u32 = 2;

/// Whether the desktop took a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    Yes,
    /// There is no slot, or it still works on the one before: the frame is to be shown again.
    NotYet,
}

/// Whether what lies below a chain's layer shows through it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Alpha {
    Opaque,
    /// With colours multiplied by it.
    Premultiplied,
}

/// What a visual shows of a chain, and how large its pictures are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Content {
    pub(crate) chain: Arc<Swift<IDXGISwapChain2>>,
    pub(crate) size: [u32; 2],
}

impl Content {
    /// The picture shown last, which may be read.
    pub(crate) fn last(&self) -> Result<ID3D11Texture2D, DrawError> {
        // SAFETY: the buffer behind the one to draw into.
        unsafe { self.chain.GetBuffer(BUFFERS - 1) }.context("IDXGISwapChain::GetBuffer")
    }

    /// How many pictures were shown so far.
    pub(crate) fn count(&self) -> Result<u32, DrawError> {
        // SAFETY: a live chain.
        unsafe { self.chain.GetLastPresentCount() }.context("GetLastPresentCount")
    }
}

/// What a display had of a chain's frames when the desktop said so last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The number of the frame.
    pub(crate) pictures: u32,
    /// The refresh of the display it came with.
    pub(crate) refreshes: u32,
}

pub(crate) struct Chain {
    buffers: Arc<Swift<IDXGISwapChain2>>,
    slot: Owned<HANDLE>,
    has_slot: bool,
    size: [u32; 2],
    /// The view of the buffer the next frame is drawn into, made once for a size.
    target: Option<ID3D11RenderTargetView>,
    /// A test has the slots ([`Self::stall`]).
    #[cfg(test)]
    is_stalled: bool,
}

// SAFETY: one thread at a time has the chain, and calls it while it holds the device
// (`bsp_gpu::GpuDevice::hold`); the slot's handle is the process's, whatever thread waits for it.
unsafe impl Send for Chain {}

impl Chain {
    pub(crate) fn new(card: &Card, size: [u32; 2], alpha: Alpha) -> Result<Self, DrawError> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            // Gamma space, as egui's colours are (`crate::painter`).
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: match alpha {
                Alpha::Opaque => DXGI_ALPHA_MODE_IGNORE,
                Alpha::Premultiplied => DXGI_ALPHA_MODE_PREMULTIPLIED,
            },
            Flags: FLAGS.0.cast_unsigned(),
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        let factory = factory(&card.device)?;
        let _turn = Turn::before_others();
        // SAFETY: a live device and a valid desc; no output restricts the chain.
        let chain = unsafe {
            factory.CreateSwapChainForComposition(
                &card.device,
                &raw const desc,
                None::<&IDXGIOutput>,
            )
        }
        .context("CreateSwapChainForComposition")?;
        let chain: IDXGISwapChain2 = chain.cast().context("QueryInterface(IDXGISwapChain2)")?;
        // SAFETY: the chain was made with the waitable object, which this call needs.
        unsafe { chain.SetMaximumFrameLatency(1) }.context("SetMaximumFrameLatency")?;
        // SAFETY: as above.
        let slot = unsafe { chain.GetFrameLatencyWaitableObject() };
        if slot.is_invalid() {
            return Err(DrawError::Missing("GetFrameLatencyWaitableObject"));
        }
        // SAFETY: the call gives the caller a handle of its own to close.
        let slot = unsafe { Owned::new(slot) };
        #[cfg_attr(not(test), expect(unused_mut, reason = "a test takes its slot"))]
        let mut chain = Self {
            buffers: Arc::new(Swift::new(chain)),
            slot,
            has_slot: false,
            size,
            target: None,
            #[cfg(test)]
            is_stalled: false,
        };
        #[cfg(test)]
        if stuck::is(Stuck::Slotless) {
            chain.stall();
        }
        Ok(chain)
    }

    /// The chain as a visual's content.
    pub(crate) fn content(&self) -> Content {
        Content { chain: Arc::clone(&self.buffers), size: self.size }
    }

    /// What is signalled when a frame may be drawn, for a sleep that ends with it; whoever's did calls
    /// [`Self::take_slot`].
    pub(crate) fn slot(&self) -> HANDLE {
        *self.slot
    }

    pub(crate) fn has_slot(&self) -> bool {
        self.has_slot
    }

    pub(crate) fn take_slot(&mut self) {
        self.has_slot = true;
    }

    /// Sleeps on `bell` until a frame may be drawn ([`Woke::Rang`] with the slot) or anything else ends
    /// the sleep.
    pub(crate) fn wait(&mut self, bell: &Bell, most: Option<Duration>) -> Woke {
        if self.has_slot {
            return Woke::Rang(Rang::Slot);
        }
        let woke = bell.attend(Some(*self.slot), most);
        self.has_slot = woke == Woke::Rang(Rang::Slot);
        woke
    }

    pub(crate) fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The last frame that was on a display; none before the first, or when the desktop cannot say.
    pub(crate) fn seen(&self) -> Option<Seen> {
        let mut said = DXGI_FRAME_STATISTICS::default();
        // SAFETY: a live chain; the out pointer is a valid local.
        unsafe { self.buffers.GetFrameStatistics(&raw mut said) }.ok()?;
        let is_one = said.PresentCount > 0;
        is_one.then_some(Seen { pictures: said.PresentCount, refreshes: said.PresentRefreshCount })
    }

    /// Whether a frame may be drawn within `most`, whatever messages wait: for a frame Windows itself
    /// asks for.
    pub(crate) fn has_slot_within(&mut self, most: Duration) -> bool {
        if !self.has_slot {
            // SAFETY: a live handle of ours.
            let woke = unsafe { WaitForSingleObject(*self.slot, millis(most)) };
            self.has_slot = woke == WAIT_OBJECT_0;
        }
        self.has_slot
    }

    /// The pixels of the frame shown last.
    #[cfg(test)]
    pub(crate) fn shown(&self, card: &Card) -> Vec<u8> {
        let buffer = self.content().last().expect("the last buffer");
        super::readback::pixels(card, &buffer).expect("its pixels")
    }

    /// Gives no slot any more, as for a display that is off, but for [`Self::give_slot`].
    #[cfg(test)]
    pub(crate) fn stall(&mut self) {
        // SAFETY: an event of ours that each wait takes; the call gives a handle to close.
        let never = unsafe { CreateEventW(None, false, false, None) }.expect("an event");
        // SAFETY: as above.
        self.slot = unsafe { Owned::new(never) };
        (self.has_slot, self.is_stalled) = (false, true);
    }

    #[cfg(test)]
    pub(crate) fn is_stalled(&self) -> bool {
        self.is_stalled
    }

    /// One more slot for a chain that is stalled; any other gets its own from the desktop.
    #[cfg(test)]
    pub(crate) fn give_slot(&self) {
        // SAFETY: the event of `Self::stall`, or a live handle the call refuses.
        let _is_its_own = unsafe { SetEvent(*self.slot) };
    }

    /// The buffer for the next frame, of `size` pixels.
    pub(crate) fn target(
        &mut self,
        card: &Card,
        size: [u32; 2],
    ) -> Result<ID3D11RenderTargetView, DrawError> {
        if size != self.size {
            self.resize(size)?;
        }
        if let Some(target) = &self.target {
            return Ok(target.clone());
        }
        // SAFETY: buffer 0 of a flip-model chain is the one to draw into.
        let buffer: ID3D11Texture2D =
            unsafe { self.buffers.GetBuffer(0) }.context("IDXGISwapChain::GetBuffer")?;
        let mut target = None;
        // SAFETY: a buffer of this device made to be drawn on; no desc takes the whole of it; the
        // out pointer is a valid local.
        unsafe { card.device.CreateRenderTargetView(&buffer, None, Some(&raw mut target)) }
            .context("CreateRenderTargetView(window)")?;
        let target = created("CreateRenderTargetView(window)", target)?;
        self.target = Some(target.clone());
        Ok(target)
    }

    fn resize(&mut self, size: [u32; 2]) -> Result<(), DrawError> {
        // Nothing may hold a buffer that goes, and nobody leaves one bound (`super::pipeline::let_go`).
        self.target = None;
        let _turn = Turn::before_others();
        // SAFETY: no reference to a buffer is left (above); 0 and UNKNOWN keep their count and format.
        unsafe { self.buffers.ResizeBuffers(0, size[0], size[1], DXGI_FORMAT_UNKNOWN, FLAGS) }
            .context("IDXGISwapChain::ResizeBuffers")?;
        self.size = size;
        Ok(())
    }

    /// Hands the frame just drawn to the desktop, which differs from the last one only in `areas` if it
    /// has some. It never waits; the caller took a slot before.
    pub(crate) fn show(&mut self, when: When, areas: Option<&[RECT]>) -> Result<Shown, DrawError> {
        #[cfg(test)]
        if stuck::is(Stuck::Refuses) {
            return Ok(Shown::NotYet);
        }
        if !self.has_slot {
            return Ok(Shown::NotYet);
        }
        let interval = match when {
            When::NextRefresh => 1,
            When::AtOnce => 0,
        };
        let mut areas = areas.map(<[RECT]>::to_vec).unwrap_or_default();
        let is_whole = areas.is_empty();
        let what = DXGI_PRESENT_PARAMETERS {
            DirtyRectsCount: u32::try_from(areas.len()).unwrap_or(0),
            pDirtyRects: if is_whole { std::ptr::null_mut() } else { areas.as_mut_ptr() },
            ..DXGI_PRESENT_PARAMETERS::default()
        };
        // SAFETY: a live chain; the parameters point to so many valid locals for the call, or to nothing.
        let shown =
            unsafe { self.buffers.Present1(interval, DXGI_PRESENT_DO_NOT_WAIT, &raw const what) };
        if shown == DXGI_ERROR_WAS_STILL_DRAWING {
            return Ok(Shown::NotYet);
        }
        self.has_slot = false;
        shown.ok().context("IDXGISwapChain::Present")?;
        #[cfg(test)]
        stuck::took();
        Ok(Shown::Yes)
    }
}

/// When a frame is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum When {
    /// After the one before it was.
    NextRefresh,
    /// In place of whatever waits.
    AtOnce,
}

const FLAGS: windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG =
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// The factory the device's adapter came from: only that one makes chains for it.
fn factory(device: &ID3D11Device) -> Result<IDXGIFactory2, DrawError> {
    let device: IDXGIDevice = device.cast().context("QueryInterface(IDXGIDevice)")?;
    // SAFETY: a live device.
    let adapter: IDXGIAdapter =
        unsafe { device.GetAdapter() }.context("IDXGIDevice::GetAdapter")?;
    // SAFETY: a live adapter.
    unsafe { adapter.GetParent() }.context("IDXGIAdapter::GetParent")
}

/// `most` as Windows' waits take it: whole milliseconds.
fn millis(most: Duration) -> u32 {
    u32::try_from(most.as_micros().div_ceil(1000)).unwrap_or(INFINITE)
}
