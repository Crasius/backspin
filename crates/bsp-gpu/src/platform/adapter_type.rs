//! What kind of adapter the kernel says one is (`D3DKMT_ADAPTERTYPE` \[docs\]). A virtual display's
//! driver (Parsec, Apollo) is an adapter of its own to DXGI, which gives it the name, the vendor and
//! the memory of the card that renders for it: one RTX 5090 with two of them listed as three
//! \[measured\]. DXGI's own flags do not tell them apart, the kernel's do. The query opens the
//! adapter, no process (rule `anticheat`, AC-01).
//!
//! Windows' own display driver, on a PC without a card's driver or a virtual machine, is one too:
//! DXGI calls it "Microsoft Basic Render Driver" without the software flag, the kernel says that it
//! does not render (0x10a) \[measured\].
#![expect(unsafe_code, reason = "the D3DKMT thunks that read an adapter's type")]

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERTYPE,
};
use windows::Win32::Foundation::LUID;

use super::byte_size_of;
use crate::error::{CallContext, GpuError};

/// `D3DKMT_ADAPTERTYPE::RenderSupported`, the first bit.
const RENDERS: u32 = 1;
/// `D3DKMT_ADAPTERTYPE::IndirectDisplayDevice`, the seventh bit.
const INDIRECT_DISPLAY: u32 = 1 << 6;

/// Whether the adapter only shows a display and is no card that renders (module doc).
pub(super) fn is_display_only(luid: LUID) -> Result<bool, GpuError> {
    adapter_type(luid).map(only_shows)
}

/// The decision of [`is_display_only`] from the adapter's type.
const fn only_shows(kind: u32) -> bool {
    kind & RENDERS == 0 || kind & INDIRECT_DISPLAY != 0
}

/// The bits of the adapter's `D3DKMT_ADAPTERTYPE`.
pub(super) fn adapter_type(luid: LUID) -> Result<u32, GpuError> {
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
    // SAFETY: a valid local with the LUID set; the call writes the handle, closed below.
    unsafe { D3DKMTOpenAdapterFromLuid(&raw mut open) }
        .ok()
        .context("D3DKMTOpenAdapterFromLuid")?;
    let mut kind = D3DKMT_ADAPTERTYPE::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_ADAPTERTYPE,
        pPrivateDriverData: (&raw mut kind).cast(),
        PrivateDriverDataSize: byte_size_of::<D3DKMT_ADAPTERTYPE>(),
    };
    // SAFETY: the open handle and a buffer of the struct this query type fills, with its size.
    let queried = unsafe { D3DKMTQueryAdapterInfo(&raw mut query) };
    let close = D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter };
    // SAFETY: the handle opened above, closed once.
    let closed = unsafe { D3DKMTCloseAdapter(&raw const close) };
    queried.ok().context("D3DKMTQueryAdapterInfo")?;
    closed.ok().context("D3DKMTCloseAdapter")?;
    // SAFETY: every bit pattern is a valid `u32`, and the union is as large as one.
    Ok(unsafe { kind.Anonymous.Value })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: a PC without a card's driver listed Windows' own display driver as a card.
    #[test]
    fn a_display_driver_that_does_not_render_is_no_card() {
        assert!(only_shows(0x10a), "Windows' own display driver");
        assert!(only_shows(RENDERS | INDIRECT_DISPLAY), "a virtual display");
        assert!(!only_shows(RENDERS), "a card without a display");
        assert!(!only_shows(0x10a | RENDERS), "a card with one");
    }
}
