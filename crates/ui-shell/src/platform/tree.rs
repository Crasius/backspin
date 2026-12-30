//! What the desktop composes the window of: a `DirectComposition` tree with the interface's chain
//! (`super::chain`) on top and the films that stand below it (`crate::film`). The window has no picture
//! of its own beside it (`WS_EX_NOREDIRECTIONBITMAP`).
//!
//! A film is two visuals: one that cuts it off where the page does, in the window's pixels, and in it
//! one that holds the picture, scaled into its place. Both edges are the ones the painter's hole has, in
//! whole pixels, so nothing shows between the two.
#![expect(unsafe_code, reason = "DirectComposition calls")]

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCompositionCreateDevice2,
    IDCompositionDesktopDevice, IDCompositionTarget, IDCompositionVisual, IDCompositionVisual2,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::{IUnknown, Interface as _};
use windows_numerics::Matrix3x2;

use super::Card;
use super::chain::{Chain, Content};
use crate::error::{CallContext as _, DrawError};

/// The tree of one window. It keeps the device it was made with.
pub(crate) struct Tree {
    device: IDCompositionDesktopDevice,
    /// The hold on the window: the tree shows as long as it lives.
    _window: IDCompositionTarget,
    root: IDCompositionVisual2,
    interface: IDCompositionVisual2,
    films: Vec<Layer>,
}

/// Where a film stands in a frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Standing {
    pub(crate) content: Content,
    /// The whole picture's place in the window's pixels, which may reach beyond the window.
    pub(crate) whole: RECT,
    /// The part of it the page shows.
    pub(crate) area: RECT,
}

struct Layer {
    /// Cuts `picture` off.
    frame: IDCompositionVisual2,
    picture: IDCompositionVisual2,
    standing: Standing,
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
        let (root, interface) = (visual(&device)?, visual(&device)?);
        show(&interface, &chain.content())?;
        // SAFETY: two visuals of this composition device, the second in no tree yet.
        unsafe { root.AddVisual(&interface, true, None::<&IDCompositionVisual>) }
            .context("IDCompositionVisual::AddVisual")?;
        // SAFETY: a visual of the same composition device.
        unsafe { target.SetRoot(&root) }.context("IDCompositionTarget::SetRoot")?;
        Ok(Self { device, _window: target, root, interface, films: Vec::new() })
    }

    /// Shows the interface from another chain, from the next [`Self::commit`] on.
    pub(crate) fn change_interface(&self, chain: &Chain) -> Result<(), DrawError> {
        show(&self.interface, &chain.content())
    }

    /// Has the films stand as `standing` says and no other, from the next [`Self::commit`] on; whether
    /// anything changes.
    pub(crate) fn stand(&mut self, standing: &[Standing]) -> Result<bool, DrawError> {
        let is_same = self.films.iter().map(|layer| &layer.standing).eq(standing);
        if is_same {
            return Ok(false);
        }
        while self.films.len() > standing.len()
            && let Some(gone) = self.films.pop()
        {
            // SAFETY: a child of the root's.
            unsafe { self.root.RemoveVisual(&gone.frame) }
                .context("IDCompositionVisual::RemoveVisual")?;
        }
        while self.films.len() < standing.len() {
            self.films.push(self.layer(&standing[self.films.len()])?);
        }
        for (layer, standing) in self.films.iter_mut().zip(standing) {
            layer.stand(standing)?;
        }
        Ok(true)
    }

    /// How many films stand below the interface.
    pub(crate) fn films(&self) -> usize {
        self.films.len()
    }

    /// A film's visuals, directly below the interface.
    fn layer(&self, standing: &Standing) -> Result<Layer, DrawError> {
        let (frame, picture) = (visual(&self.device)?, visual(&self.device)?);
        // SAFETY: a visual of this composition device; the picture is scaled as the painter's are.
        unsafe {
            picture.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)
        }
        .context("IDCompositionVisual::SetBitmapInterpolationMode")?;
        // SAFETY: two visuals of this composition device, the second in no tree yet.
        unsafe { frame.AddVisual(&picture, true, None::<&IDCompositionVisual>) }
            .context("IDCompositionVisual::AddVisual")?;
        // SAFETY: as above; the interface is a child of the root's.
        unsafe { self.root.AddVisual(&frame, false, &self.interface) }
            .context("IDCompositionVisual::AddVisual")?;
        show(&picture, &standing.content)?;
        let layer = Layer { frame, picture, standing: standing.clone() };
        layer.place()?;
        Ok(layer)
    }

    /// Lets the desktop take what changed in the tree since the last time.
    pub(crate) fn commit(&self) -> Result<(), DrawError> {
        // SAFETY: a live composition device.
        unsafe { self.device.Commit() }.context("IDCompositionDevice::Commit")
    }
}

impl Layer {
    fn stand(&mut self, standing: &Standing) -> Result<(), DrawError> {
        if self.standing.content != standing.content {
            show(&self.picture, &standing.content)?;
        }
        self.standing.clone_from(standing);
        self.place()
    }

    fn place(&self) -> Result<(), DrawError> {
        let Standing { content, whole, area } = &self.standing;
        let [width, height] = content.size.map(|side| pixels(side.cast_signed()));
        let into = Matrix3x2 {
            M11: pixels(whole.right - whole.left) / width,
            M22: pixels(whole.bottom - whole.top) / height,
            M31: pixels(whole.left),
            M32: pixels(whole.top),
            ..Matrix3x2::default()
        };
        // SAFETY: a live visual and a valid local the call copies.
        unsafe { self.picture.SetTransform2(&raw const into) }
            .context("IDCompositionVisual::SetTransform")?;
        let clip = D2D_RECT_F {
            left: pixels(area.left),
            top: pixels(area.top),
            right: pixels(area.right),
            bottom: pixels(area.bottom),
        };
        // SAFETY: as above.
        unsafe { self.frame.SetClip2(&raw const clip) }.context("IDCompositionVisual::SetClip")
    }
}

fn visual(device: &IDCompositionDesktopDevice) -> Result<IDCompositionVisual2, DrawError> {
    // SAFETY: a live composition device.
    unsafe { device.CreateVisual() }.context("CreateVisual")
}

fn show(visual: &IDCompositionVisual2, content: &Content) -> Result<(), DrawError> {
    let content: IUnknown = content.chain.cast().context("QueryInterface(IUnknown)")?;
    // SAFETY: a chain made for composition, which the visual keeps.
    unsafe { visual.SetContent(&content) }.context("IDCompositionVisual::SetContent")
}

#[expect(clippy::cast_precision_loss, reason = "a place of a few thousand pixels")]
fn pixels(count: i32) -> f32 {
    count as f32
}
