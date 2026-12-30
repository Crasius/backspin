//! What the desktop composes the window of: a `DirectComposition` tree with the interface's chain
//! (`super::chain`) on top and the films that stand below it (`crate::film`). The window has no picture
//! of its own beside it (`WS_EX_NOREDIRECTIONBITMAP`).
//!
//! A film is two visuals: one that cuts it off where the page does, in the window's pixels, and in it
//! one that holds the picture, scaled into its place. Both edges are the ones the painter's hole has, in
//! whole pixels, so nothing shows between the two.
//!
//! **Two trees.** A window has room for two, one above the other ([`Layer`]). The interface stands in the
//! lower one. The upper one holds a picture of it while there is no device (`super::kept`).
//!
//! **A tree can be lost** ([`Tree::is_lost`]) with the device it was made with, or by the desktop alone.
//! Windows then sends its window a `WM_PAINT` (its documentation of `CheckDeviceState`), and only a new
//! device with a new tree shows anything again.
#![expect(unsafe_code, reason = "DirectComposition calls")]

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCompositionCreateDevice2,
    IDCompositionDesktopDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
    IDCompositionVisual2,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::{IUnknown, Interface as _};
use windows_numerics::Matrix3x2;

use super::Card;
use super::chain::Content;
use crate::error::{CallContext as _, DrawError};

/// Which of the window's two trees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Lower,
    Upper,
}

/// What a visual shows: a chain, or a surface that is drawn once.
pub(crate) trait Picture: Clone + PartialEq {
    fn object(&self) -> windows::core::Result<IUnknown>;
    /// In pixels.
    fn size(&self) -> [u32; 2];
}

impl Picture for Content {
    fn object(&self) -> windows::core::Result<IUnknown> {
        self.chain.cast()
    }

    fn size(&self) -> [u32; 2] {
        self.size
    }
}

/// The tree of one window. It keeps the device it was made with.
pub(crate) struct Tree<P = Content> {
    device: IDCompositionDesktopDevice,
    /// The hold on the window: the tree shows as long as it lives.
    _window: IDCompositionTarget,
    root: IDCompositionVisual2,
    interface: IDCompositionVisual2,
    /// What it shows.
    page: Option<P>,
    films: Vec<Below<P>>,
    /// A test took it away, as the desktop does.
    #[cfg(test)]
    is_taken: bool,
}

/// Where a film stands in a frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Standing<P = Content> {
    pub(crate) content: P,
    /// The whole picture's place in the window's pixels, which may reach beyond the window.
    pub(crate) whole: RECT,
    /// The part of it the page shows.
    pub(crate) area: RECT,
}

struct Below<P> {
    /// Cuts `picture` off.
    frame: IDCompositionVisual2,
    picture: IDCompositionVisual2,
    standing: Standing<P>,
}

impl<P: Picture> Tree<P> {
    /// Hangs a tree that shows nothing yet into `window`.
    pub(crate) fn new(card: &Card, window: HWND, layer: Layer) -> Result<Self, DrawError> {
        let dxgi: IDXGIDevice = card.device.cast().context("QueryInterface(IDXGIDevice)")?;
        // SAFETY: a live device, which the composition device keeps.
        let device: IDCompositionDesktopDevice =
            unsafe { DCompositionCreateDevice2(&dxgi) }.context("DCompositionCreateDevice2")?;
        // SAFETY: a window of this process, which has no children for a tree to stand behind.
        let target = unsafe { device.CreateTargetForHwnd(window, layer == Layer::Upper) }
            .context("CreateTargetForHwnd")?;
        let (root, interface) = (visual(&device)?, visual(&device)?);
        // SAFETY: two visuals of this composition device, the second in no tree yet.
        unsafe { root.AddVisual(&interface, true, None::<&IDCompositionVisual>) }
            .context("IDCompositionVisual::AddVisual")?;
        // SAFETY: a visual of the same composition device.
        unsafe { target.SetRoot(&root) }.context("IDCompositionTarget::SetRoot")?;
        Ok(Self {
            device,
            _window: target,
            root,
            interface,
            page: None,
            films: Vec::new(),
            #[cfg(test)]
            is_taken: false,
        })
    }

    /// Whether the desktop shows it no more, whatever is drawn (module doc).
    pub(crate) fn is_lost(&self) -> bool {
        #[cfg(test)]
        if self.is_taken {
            return true;
        }
        match self.is_valid() {
            Ok(is_valid) => !is_valid,
            Err(why) => {
                tracing::debug!("the composition does not say how it is: {why}");
                false
            }
        }
    }

    fn is_valid(&self) -> Result<bool, DrawError> {
        let device: IDCompositionDevice =
            self.device.cast().context("QueryInterface(IDCompositionDevice)")?;
        // SAFETY: a live composition device.
        let is_valid = unsafe { device.CheckDeviceState() }.context("CheckDeviceState")?;
        Ok(is_valid.as_bool())
    }

    /// Takes it away, as the desktop does.
    #[cfg(test)]
    pub(crate) fn take(&mut self) {
        // The desktop's own word can be had, or the product would never hear of it.
        assert!(self.is_valid().expect("the composition says how it is"));
        self.is_taken = true;
    }

    /// Shows the interface from `content`, from the next [`Self::commit`] on.
    pub(crate) fn show(&mut self, content: P) -> Result<(), DrawError> {
        show(&self.interface, &content)?;
        self.page = Some(content);
        Ok(())
    }

    /// What the interface is shown from.
    pub(crate) fn page(&self) -> Option<&P> {
        self.page.as_ref()
    }

    /// The films as they stand.
    pub(crate) fn standing(&self) -> impl Iterator<Item = &Standing<P>> {
        self.films.iter().map(|film| &film.standing)
    }

    /// Has the films stand as `standing` says and no other, from the next [`Self::commit`] on.
    pub(crate) fn stand(&mut self, standing: &[Standing<P>]) -> Result<(), DrawError> {
        while self.films.len() > standing.len()
            && let Some(gone) = self.films.pop()
        {
            // SAFETY: a child of the root's.
            unsafe { self.root.RemoveVisual(&gone.frame) }
                .context("IDCompositionVisual::RemoveVisual")?;
        }
        while self.films.len() < standing.len() {
            self.films.push(self.below(&standing[self.films.len()])?);
        }
        for (film, standing) in self.films.iter_mut().zip(standing) {
            film.stand(standing)?;
        }
        Ok(())
    }

    /// A film's visuals, directly below the interface.
    fn below(&self, standing: &Standing<P>) -> Result<Below<P>, DrawError> {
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
        let film = Below { frame, picture, standing: standing.clone() };
        film.place()?;
        Ok(film)
    }

    /// Lets the desktop take what changed in the tree since the last time.
    pub(crate) fn commit(&self) -> Result<(), DrawError> {
        // SAFETY: a live composition device.
        unsafe { self.device.Commit() }.context("IDCompositionDevice::Commit")
    }

    /// Blocks until the desktop took the last [`Self::commit`].
    pub(crate) fn arrive(&self) -> Result<(), DrawError> {
        // SAFETY: a live composition device.
        unsafe { self.device.WaitForCommitCompletion() }.context("WaitForCommitCompletion")
    }

    /// The device its surfaces are made with.
    pub(crate) fn device(&self) -> &IDCompositionDesktopDevice {
        &self.device
    }
}

impl<P: Picture> Below<P> {
    fn stand(&mut self, standing: &Standing<P>) -> Result<(), DrawError> {
        if self.standing.content != standing.content {
            show(&self.picture, &standing.content)?;
        }
        self.standing.clone_from(standing);
        self.place()
    }

    fn place(&self) -> Result<(), DrawError> {
        let Standing { content, whole, area } = &self.standing;
        let [width, height] = content.size().map(|side| pixels(side.cast_signed()));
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

fn show(visual: &IDCompositionVisual2, content: &impl Picture) -> Result<(), DrawError> {
    let content = content.object().context("QueryInterface(IUnknown)")?;
    // SAFETY: a chain made for composition or a surface of the visual's device; the visual keeps it.
    unsafe { visual.SetContent(&content) }.context("IDCompositionVisual::SetContent")
}

#[expect(clippy::cast_precision_loss, reason = "a place of a few thousand pixels")]
fn pixels(count: i32) -> f32 {
    count as f32
}
