//! The buffers the interface is drawn into and the desktop reads: a flip-model swap chain of two for
//! a `DirectComposition` visual (`super::tree`).
//!
//! - **A frame needs a slot.** The chain holds one finished frame at most and gives a slot when the
//!   desktop took it ([`Chain::wait`]), for the first frame too. So a frame is drawn as late as it can
//!   be, with the latest input, and nothing blocks when it is shown. A slot stays taken until a frame
//!   is shown with it.
//! - **A display that is off gives no slots**, and neither does a locked PC. A wait ends then without
//!   one ([`Woke::Late`]), which is no slot.
//! - The slot's handle belongs to the chain and is closed with it.
#![expect(unsafe_code, reason = "DXGI swap chain calls and the wait for its slot")]

use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11DepthStencilView, ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_WAS_STILL_DRAWING, DXGI_PRESENT_DO_NOT_WAIT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIDevice,
    IDXGIFactory2, IDXGIOutput, IDXGISwapChain2,
};
#[cfg(test)]
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT,
};
use windows::core::{Interface as _, Owned};

use super::Card;
use crate::error::{CallContext as _, DrawError, created};

/// What ended a wait for a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Woke {
    Slot,
    /// The window has a message to take.
    Message,
    /// The time was up.
    Late,
}

/// Whether the desktop took a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    Yes,
    /// It still works on the one before; the frame has to be drawn again.
    NotYet,
}

pub(crate) struct Chain {
    buffers: IDXGISwapChain2,
    slot: Owned<HANDLE>,
    has_slot: bool,
    size: [u32; 2],
    /// The view of the buffer the next frame is drawn into, made once for a size.
    target: Option<ID3D11RenderTargetView>,
}

impl Chain {
    pub(crate) fn new(card: &Card, size: [u32; 2]) -> Result<Self, DrawError> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            // Gamma space, as egui's colours are (`crate::painter`).
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: FLAGS.0.cast_unsigned(),
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        let factory = factory(&card.device)?;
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
        Ok(Self { buffers: chain, slot, has_slot: false, size, target: None })
    }

    /// The chain as a visual's content.
    pub(crate) fn content(&self) -> &IDXGISwapChain2 {
        &self.buffers
    }

    pub(crate) fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Waits until a frame may be drawn, a message comes or `most` is over; none waits as long as it
    /// takes. Messages that came before count.
    pub(crate) fn wait(&mut self, most: Option<Duration>) -> Woke {
        if self.has_slot {
            return Woke::Slot;
        }
        // SAFETY: a live handle of ours; the call takes no message out of the queue.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&[*self.slot]),
                millis(most),
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        self.has_slot = woke == WAIT_OBJECT_0;
        match woke {
            WAIT_OBJECT_0 => Woke::Slot,
            WAIT_TIMEOUT => Woke::Late,
            _ => Woke::Message,
        }
    }

    /// Whether a frame may be drawn within `most`, whatever messages wait: for a frame Windows itself
    /// asks for.
    pub(crate) fn has_slot_within(&mut self, most: Duration) -> bool {
        if !self.has_slot {
            // SAFETY: a live handle of ours.
            let woke = unsafe { WaitForSingleObject(*self.slot, millis(Some(most))) };
            self.has_slot = woke == WAIT_OBJECT_0;
        }
        self.has_slot
    }

    /// Gives no slot any more, as for a display that is off.
    #[cfg(test)]
    pub(crate) fn stall(&mut self) {
        // SAFETY: an event of ours that nobody signals; the call gives a handle to close.
        let never = unsafe { CreateEventW(None, true, false, None) }.expect("an event");
        // SAFETY: as above.
        self.slot = unsafe { Owned::new(never) };
        self.has_slot = false;
    }

    /// The buffer for the next frame, of `size` pixels.
    pub(crate) fn target(
        &mut self,
        card: &Card,
        size: [u32; 2],
    ) -> Result<ID3D11RenderTargetView, DrawError> {
        if size != self.size {
            self.resize(card, size)?;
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

    fn resize(&mut self, card: &Card, size: [u32; 2]) -> Result<(), DrawError> {
        // Nothing may hold a buffer that goes.
        self.target = None;
        let none = None::<&ID3D11DepthStencilView>;
        // SAFETY: unbinds every target.
        unsafe { card.context.OMSetRenderTargets(None, none) };
        // SAFETY: no reference to a buffer is left (above); 0 and UNKNOWN keep their count and format.
        unsafe { self.buffers.ResizeBuffers(0, size[0], size[1], DXGI_FORMAT_UNKNOWN, FLAGS) }
            .context("IDXGISwapChain::ResizeBuffers")?;
        self.size = size;
        Ok(())
    }

    /// Hands the frame just drawn to the desktop. It never waits.
    pub(crate) fn show(&mut self, when: When) -> Result<Shown, DrawError> {
        let interval = match when {
            When::NextRefresh => 1,
            When::AtOnce => 0,
        };
        // SAFETY: a live chain; no parameters beyond the interval and the flag.
        let shown = unsafe { self.buffers.Present(interval, DXGI_PRESENT_DO_NOT_WAIT) };
        if shown == DXGI_ERROR_WAS_STILL_DRAWING {
            return Ok(Shown::NotYet);
        }
        self.has_slot = false;
        shown.ok().context("IDXGISwapChain::Present")?;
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

/// `most` as Windows' waits take it: whole milliseconds, none for as long as it takes.
fn millis(most: Option<Duration>) -> u32 {
    let whole = |most: Duration| u32::try_from(most.as_micros().div_ceil(1000)).unwrap_or(INFINITE);
    most.map_or(INFINITE, whole)
}
