//! What the desktop composes the window of: a `DirectComposition` tree with the interface's chain
//! (`super::chain`). The window has no picture of its own beside it (`WS_EX_NOREDIRECTIONBITMAP`).
#![expect(unsafe_code, reason = "DirectComposition calls")]

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionTarget,
    IDCompositionVisual2,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::{IUnknown, Interface as _};

use super::Card;
use super::chain::Chain;
use crate::error::{CallContext as _, DrawError};

/// The tree of one window. It keeps the device it was made with.
pub(crate) struct Tree {
    device: IDCompositionDesktopDevice,
    /// The hold on the window: the tree shows as long as it lives.
    _window: IDCompositionTarget,
    _interface: IDCompositionVisual2,
}

impl Tree {
    /// Hangs `chain` into `window`; to be seen after [`Self::commit`].
    pub(crate) fn new(card: &Card, window: HWND, chain: &Chain) -> Result<Self, DrawError> {
        let dxgi: IDXGIDevice = card.device.cast().context("QueryInterface(IDXGIDevice)")?;
        // SAFETY: a live device, which the composition device keeps.
        let device: IDCompositionDesktopDevice =
            unsafe { DCompositionCreateDevice2(&dxgi) }.context("DCompositionCreateDevice2")?;
        // SAFETY: a window of this process; the tree stands above what its children draw.
        let target =
            unsafe { device.CreateTargetForHwnd(window, true) }.context("CreateTargetForHwnd")?;
        // SAFETY: a live composition device.
        let interface = unsafe { device.CreateVisual() }.context("CreateVisual")?;
        let content: IUnknown = chain.content().cast().context("QueryInterface(IUnknown)")?;
        // SAFETY: a chain made for composition, which the visual keeps.
        unsafe { interface.SetContent(&content) }.context("IDCompositionVisual::SetContent")?;
        // SAFETY: a visual of the same composition device.
        unsafe { target.SetRoot(&interface) }.context("IDCompositionTarget::SetRoot")?;
        Ok(Self { device, _window: target, _interface: interface })
    }

    /// Lets the desktop take what changed in the tree since the last time.
    pub(crate) fn commit(&self) -> Result<(), DrawError> {
        // SAFETY: a live composition device.
        unsafe { self.device.Commit() }.context("IDCompositionDevice::Commit")
    }
}
