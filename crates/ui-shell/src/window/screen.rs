//! The device with all that hangs on it ([`Screen`]): the painter, the chain it draws into and the
//! tree the desktop takes it from. It is made and dropped as one.
//!
//! **The last frame once more** ([`Screen::draw`] of the same [`Drawn`]) draws only what its moving parts
//! cover (`crate::live`), once both buffers of the chain hold the page: the first time after a page the
//! other buffer still has the page before. While a clip plays that is a strip of the window, 35 times a
//! second.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use bsp_gpu::GpuDevice;
use windows::Win32::Foundation::{HWND, RECT};

use super::page::Drawn;
use crate::canvas::Canvas;
use crate::error::DrawError;
use crate::films::Films;
use crate::painter::Painter;
use crate::platform::Card;
use crate::platform::chain::{Alpha, BUFFERS, Chain, Shown, When};
use crate::platform::kept::Last;
use crate::platform::tree::{Layer, Standing, Tree};

/// What draws the window's pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardInfo {
    pub name: String,
    /// Its number while Windows runs (`bsp_gpu::AdapterInfo::luid`).
    pub luid: u64,
    /// Windows' software renderer, for want of a graphics card.
    pub is_software: bool,
}

impl fmt::Display for CardInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let by = if self.is_software { " (software)" } else { "" };
        write!(f, "Direct3D 11, {}{by}", self.name)
    }
}

/// What can draw the window, made on a thread of its own (`super::make`).
pub(crate) struct Drawer {
    gpu: Arc<GpuDevice>,
    painter: Painter,
    info: CardInfo,
}

impl Drawer {
    pub(crate) fn new(gpu: Arc<GpuDevice>, is_software: bool) -> Result<Self, DrawError> {
        let painter = Painter::new(Card::of(&gpu))?;
        let info = CardInfo { name: gpu.adapter_name().to_owned(), luid: gpu.luid(), is_software };
        Ok(Self { gpu, painter, info })
    }

    pub(crate) fn luid(&self) -> u64 {
        self.gpu.luid()
    }
}

/// Which frame is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    New,
    /// The last one, with its moving parts as they are now.
    Again,
}

pub(crate) struct Screen {
    drawer: Drawer,
    card: Card,
    chain: Chain,
    alpha: Alpha,
    /// The films below the frame drawn last.
    films: Vec<Standing>,
    /// That frame has a film without a picture.
    lacks_film: bool,
    /// How many of the chain's buffers hold the page drawn last, its moving parts wherever they were.
    copies: u32,
    /// What the frame drawn last differs in from the one before it; none for all of it.
    area: Option<RECT>,
    /// The interface has a chain the desktop does not know yet.
    is_new_chain: bool,
    tree: Tree,
}

/// The largest side of a picture (Direct3D 11's own limit for feature level 11,
/// `D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION`), which every device of ours has.
pub(crate) const LARGEST: usize = 16_384;

impl Screen {
    /// The screen of `window`, which shows nothing until the first frame.
    pub(crate) fn new(drawer: Drawer, window: HWND, size: [u32; 2]) -> Result<Self, DrawError> {
        let card = Card::of(&drawer.gpu);
        let alpha = Alpha::Opaque;
        let chain = Chain::new(&card, size, alpha)?;
        let tree = Tree::new(&card, window, Layer::Lower)?;
        tree.show(&chain.content())?;
        Ok(Self {
            drawer,
            card,
            chain,
            alpha,
            films: Vec::new(),
            lacks_film: false,
            copies: 0,
            area: None,
            is_new_chain: false,
            tree,
        })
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

    pub(crate) fn lacks_film(&self) -> bool {
        self.lacks_film
    }

    /// How many pictures the interface and each film below it have shown: the same twice when nothing
    /// changed in the window between.
    pub(crate) fn counts(&self) -> Result<Vec<u32>, DrawError> {
        let films = self.films.iter().map(|film| film.content.count());
        std::iter::once(self.chain.content().count()).chain(films).collect()
    }

    /// What stands in `window` now, for a picture that takes its place.
    pub(crate) fn last(&self, window: HWND) -> Last {
        Last {
            gpu: Arc::clone(&self.drawer.gpu),
            window: window.0 as isize,
            interface: self.chain.content(),
            alpha: self.alpha,
            films: self.films.clone(),
        }
    }

    /// The chain, for a wait for its slot (`crate::platform::bell`).
    pub(crate) fn chain(&mut self) -> &mut Chain {
        &mut self.chain
    }

    pub(crate) fn has_slot_within(&mut self, most: Duration) -> bool {
        self.chain.has_slot_within(most)
    }

    /// The pixels of the frame shown last, and whether only an area of it was drawn.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> (Vec<u8>, bool) {
        let _held = self.drawer.gpu.hold();
        (self.chain.shown(&self.card), self.area.is_some())
    }

    #[cfg(test)]
    pub(crate) fn stall(&mut self) {
        self.chain.stall();
    }

    /// Draws a frame of `size` pixels, for [`Self::show`]: a new one, or the last one once more.
    pub(crate) fn draw(
        &mut self,
        drawn: &Drawn,
        size: [u32; 2],
        turn: Turn,
    ) -> Result<(), DrawError> {
        let canvas = Canvas { size, pixels_per_point: drawn.pixels_per_point };
        // It asks others what they show, so nobody waits for the device meanwhile.
        let mut films = Films::of(&self.card, canvas, &drawn.jobs);
        // Whoever else draws with the device waits until the pass is whole.
        let _held = self.drawer.gpu.hold();
        let painter = &mut self.drawer.painter;
        painter.take(&drawn.pictures)?;
        let alpha = if films.below.is_empty() { Alpha::Opaque } else { Alpha::Premultiplied };
        if alpha != self.alpha {
            // A chain keeps its alpha for life. The new one gets this frame, and the desktop takes it
            // with the films (`Self::show`).
            self.chain = Chain::new(&self.card, size, alpha)?;
            self.chain.has_slot_within(Duration::ZERO);
            self.tree.show(&self.chain.content())?;
            self.alpha = alpha;
            self.is_new_chain = true;
        }
        if turn == Turn::New || self.is_new_chain || films.below != self.films {
            self.copies = 0;
        }
        self.area = films.moving.filter(|_| self.copies >= BUFFERS);
        let target = self.chain.target(&self.card, size)?;
        painter.paint(&target, canvas, (&drawn.jobs, &films), self.area)?;
        painter.free(&drawn.pictures);
        self.films = std::mem::take(&mut films.below);
        self.lacks_film = films.lacks_one;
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

    /// Shows the frame drawn last, and the films below it where it left them room.
    ///
    /// A film that comes stands there before the interface has its hole, and one that goes stays until the
    /// interface has closed it, so nobody looks through the window. A frame at once and the tree reach the
    /// desktop together, in this order (`crate::platform::edge`).
    pub(crate) fn show(&mut self, when: When) -> Result<Shown, DrawError> {
        let when = if std::mem::take(&mut self.is_new_chain) { When::AtOnce } else { when };
        let is_leaving = self.films.len() < self.tree.films();
        if !is_leaving && self.tree.stand(&self.films)? && when == When::NextRefresh {
            self.tree.commit()?;
        }
        let held = self.drawer.gpu.hold();
        let shown = self.chain.show(when, self.area)?;
        drop(held);
        self.copies = BUFFERS.min(self.copies + u32::from(shown == Shown::Yes));
        let has_left = is_leaving && self.tree.stand(&self.films)?;
        if when == When::AtOnce || has_left {
            self.tree.commit()?;
        }
        Ok(shown)
    }
}
