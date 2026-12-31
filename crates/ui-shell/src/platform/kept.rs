//! The picture of the window that stands in it while there is no device ([`Kept`]), so a window nobody
//! uses can give its device back and still be looked at (`crate::window`, life).
//!
//! - **Nothing is drawn for it.** It is a copy of the interface's last buffer and of each film's, as
//!   surfaces in a tree of their own above the window's (`super::tree`), put together by the same
//!   desktop from the same places. So it differs in no pixel, and what comes and goes below it shows
//!   to nobody.
//! - **Its device is Windows' software renderer**, which has no threads and no timers at rest. A surface
//!   is one buffer in place of a chain's two: 5 MB for a window of 1440 by 900 pixels.
#![expect(unsafe_code, reason = "DirectComposition surfaces and a copy into them")]

use std::sync::Arc;

use bsp_gpu::{Fence, GpuDevice, GpuError};
use bsp_model::time::TimeSpan;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionDesktopDevice, IDCompositionSurface,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_R8G8B8A8_UNORM,
};
use windows::core::{IUnknown, Interface as _};

use super::Card;
use super::chain::{Alpha, Content};
use super::readback::Readback;
use super::tree::{Layer, Picture, Standing, Tree};
use crate::error::{CallContext as _, DrawError};

/// How long the card may take for the copies. Windows itself takes a card away that does not answer for
/// two seconds (`TdrDelay`).
const PATIENCE: TimeSpan = TimeSpan::from_secs(3);

/// What stands in the window now, for [`Kept::of`].
pub(crate) struct Last {
    pub(crate) gpu: Arc<GpuDevice>,
    /// The window's `HWND`, which names it on any thread.
    pub(crate) window: isize,
    pub(crate) interface: Content,
    pub(crate) alpha: Alpha,
    pub(crate) films: Vec<Standing>,
}

/// Why there is no picture to keep.
#[derive(Debug, thiserror::Error)]
pub(crate) enum KeepError {
    #[error(transparent)]
    Gpu(#[from] GpuError),
    #[error(transparent)]
    Draw(#[from] DrawError),
    #[error("no thread to make it on: {0}")]
    Thread(#[from] std::io::Error),
}

/// It stands as long as this lives.
pub(crate) struct Kept {
    _tree: Tree<Surface>,
}

// SAFETY: DirectComposition's interfaces may be called from any thread at any time (its documentation,
// Application library), and one thread at a time has this.
unsafe impl Send for Kept {}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Surface {
    surface: IDCompositionSurface,
    size: [u32; 2],
}

// SAFETY: as for `Kept`; one thread at a time has it.
unsafe impl Send for Surface {}

impl Picture for Surface {
    fn object(&self) -> windows::core::Result<IUnknown> {
        self.surface.cast()
    }

    fn size(&self) -> [u32; 2] {
        self.size
    }
}

impl Kept {
    /// Copies what stands in the window and stands above it when this returns. It waits for the card and
    /// for the desktop, so it runs on a thread of its own.
    pub(crate) fn of(last: &Last) -> Result<Self, KeepError> {
        let Last { gpu, window, interface, alpha, films } = last;
        let from = Card::of(gpu);
        let copy = |content: &Content| Readback::of(&from, &content.last()?);
        let page = copy(interface)?;
        let pictures =
            films.iter().map(|film| copy(&film.content)).collect::<Result<Vec<_>, _>>()?;
        Fence::new(gpu)?.catch_up(gpu, PATIENCE)?;
        let software = Card::of(&*bsp_gpu::software_device()?);
        let mut tree = Tree::new(&software, HWND(*window as *mut _), Layer::Upper)?;
        let surface = |copy: &Readback, alpha| surface(tree.device(), &software, copy, alpha);
        let page = surface(&page, *alpha)?;
        let films = films.iter().zip(&pictures).map(|(film, copy)| {
            let content = surface(copy, Alpha::Opaque)?;
            Ok(Standing { content, whole: film.whole, area: film.area })
        });
        let films = films.collect::<Result<Vec<_>, DrawError>>()?;
        tree.show(page)?;
        tree.stand(&films)?;
        tree.commit()?;
        tree.arrive()?;
        Ok(Self { _tree: tree })
    }
}

/// A surface of `on` with the pixels of `copy`.
fn surface(
    on: &IDCompositionDesktopDevice,
    card: &Card,
    copy: &Readback,
    alpha: Alpha,
) -> Result<Surface, DrawError> {
    let size @ [width, height] = copy.size;
    let alpha = match alpha {
        Alpha::Opaque => DXGI_ALPHA_MODE_IGNORE,
        Alpha::Premultiplied => DXGI_ALPHA_MODE_PREMULTIPLIED,
    };
    // SAFETY: a live composition device.
    let surface = unsafe { on.CreateSurface(width, height, DXGI_FORMAT_R8G8B8A8_UNORM, alpha) }
        .context("IDCompositionDevice::CreateSurface")?;
    let mut at = POINT::default();
    // SAFETY: a surface nobody draws on; no rect takes the whole of it; the out pointer is a valid
    // local.
    let into: ID3D11Texture2D = unsafe { surface.BeginDraw(None, &raw mut at) }
        .context("IDCompositionSurface::BeginDraw")?;
    let [left, top] = [at.x, at.y].map(i32::cast_unsigned);
    let place =
        D3D11_BOX { left, top, front: 0, right: left + width, bottom: top + height, back: 1 };
    let rows = copy.rows()?;
    let (from, pitch) = (rows.mapped.pData, rows.mapped.RowPitch);
    // SAFETY: the box is the part of the texture the surface gave to draw on; the memory holds as many
    // rows of as many pixels, `pitch` bytes apart, and stays until `rows` goes.
    unsafe { card.context.UpdateSubresource(&into, 0, Some(&raw const place), from, pitch, 0) };
    // SAFETY: begun above.
    unsafe { surface.EndDraw() }.context("IDCompositionSurface::EndDraw")?;
    Ok(Surface { surface, size })
}
