//! The device with all that hangs on it ([`Screen`]): the painter, the chain it draws into and the
//! tree the desktop takes it from. It is made and dropped as one.

use std::sync::Arc;
use std::time::Duration;

use bsp_gpu::GpuDevice;
use windows::Win32::Foundation::HWND;

use super::page::Drawn;
use crate::error::DrawError;
use crate::painter::{Canvas, Painter};
use crate::platform::Card;
use crate::platform::chain::{Chain, Shown, When, Woke};
use crate::platform::tree::Tree;

/// What draws the window's pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardInfo {
    pub name: String,
    /// Windows' software renderer, for want of a graphics card.
    pub is_software: bool,
}

/// What can draw the window, made on a thread of its own (`super::make`).
pub(crate) struct Drawer {
    gpu: Arc<GpuDevice>,
    painter: Painter,
    info: CardInfo,
}

impl Drawer {
    pub(crate) fn new(gpu: Arc<GpuDevice>, is_software: bool) -> Result<Self, DrawError> {
        let painter = Painter::new(card(&gpu))?;
        let info = CardInfo { name: gpu.adapter_name().to_owned(), is_software };
        Ok(Self { gpu, painter, info })
    }

    pub(crate) fn luid(&self) -> u64 {
        self.gpu.luid()
    }
}

pub(crate) struct Screen {
    drawer: Drawer,
    card: Card,
    chain: Chain,
    tree: Tree,
}

/// The largest side of a picture (Direct3D 11's own limit for feature level 11,
/// `D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION`), which every device of ours has.
pub(crate) const LARGEST: usize = 16_384;

impl Screen {
    /// The screen of `window`, which shows nothing until the first frame.
    pub(crate) fn new(drawer: Drawer, window: HWND, size: [u32; 2]) -> Result<Self, DrawError> {
        let card = card(&drawer.gpu);
        let chain = Chain::new(&card, size)?;
        let tree = Tree::new(&card, window, &chain)?;
        Ok(Self { drawer, card, chain, tree })
    }

    pub(crate) fn info(&self) -> &CardInfo {
        &self.drawer.info
    }

    pub(crate) fn luid(&self) -> u64 {
        self.drawer.luid()
    }

    /// The size of the last frame drawn.
    pub(crate) fn size(&self) -> [u32; 2] {
        self.chain.size()
    }

    /// Whether the driver took the device away.
    pub(crate) fn is_lost(&self) -> bool {
        self.drawer.gpu.removal().is_some()
    }

    /// Waits for a slot or a message (`crate::platform::chain`).
    pub(crate) fn wait(&mut self, most: Option<Duration>) -> Woke {
        self.chain.wait(most)
    }

    pub(crate) fn has_slot_within(&mut self, most: Duration) -> bool {
        self.chain.has_slot_within(most)
    }

    #[cfg(test)]
    pub(crate) fn stall(&mut self) {
        self.chain.stall();
    }

    /// Draws a frame of `size` pixels, for [`Self::show`].
    pub(crate) fn draw(&mut self, drawn: &Drawn, size: [u32; 2]) -> Result<(), DrawError> {
        let canvas = Canvas { size, pixels_per_point: drawn.pixels_per_point };
        // Whoever else draws with the device waits until the pass is whole.
        let _held = self.drawer.gpu.hold();
        let painter = &mut self.drawer.painter;
        painter.take(&drawn.pictures)?;
        let target = self.chain.target(&self.card, size)?;
        painter.paint(&target, canvas, &drawn.jobs)?;
        painter.free(&drawn.pictures);
        Ok(())
    }

    /// Whether a frame since the last call lacked a picture (`Painter::missed_one`).
    pub(crate) fn missed_one(&mut self) -> bool {
        self.drawer.painter.missed_one()
    }

    /// Takes the pictures of a pass nobody sees.
    pub(crate) fn take(&mut self, drawn: &Drawn) -> Result<(), DrawError> {
        let _held = self.drawer.gpu.hold();
        self.drawer.painter.take(&drawn.pictures)?;
        self.drawer.painter.free(&drawn.pictures);
        Ok(())
    }

    /// Shows the frame drawn last.
    pub(crate) fn show(&mut self, when: When) -> Result<Shown, DrawError> {
        let held = self.drawer.gpu.hold();
        let shown = self.chain.show(when)?;
        drop(held);
        if when == When::AtOnce {
            // The first frame, or one of a new size: the desktop takes the tree with it.
            self.tree.commit()?;
        }
        Ok(shown)
    }
}

fn card(gpu: &GpuDevice) -> Card {
    Card { device: gpu.device().clone(), context: gpu.context().clone() }
}
