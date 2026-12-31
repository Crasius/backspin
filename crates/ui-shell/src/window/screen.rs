//! The device with all that hangs on it ([`Screen`]): the painter, the chain it draws into and the
//! tree the desktop takes it from. It is made and dropped as one.
//!
//! **The last frame once more** ([`Screen::draw`] of the same [`Drawn`]) draws only where its moving parts
//! are or were since the page was drawn (`crate::live`), once both buffers of the chain hold the page: the
//! first time after a page the other buffer still has the page before. Each part has an area of its own: a
//! clip that plays has the playhead below it, up to 35 times a second, and the layers of add-ons in its
//! corners, up to once for each of its pictures.
//!
//! **What the desktop took is what is there** ([`Screen::show`]). Its tree changes after it took the
//! interface's frame, never before: the new chain, the films that come, go or move below, and with them
//! the holes that frame has for them. The frame goes out at once then, and frame and tree reach the
//! desktop together (`crate::platform::edge`). One it refuses changes nothing, and is shown again in the
//! same way.
//!
//! **Opaque again only after a rest** ([`Screen::settle`]). A chain keeps its alpha for life, so a film that
//! comes needs another one, and so did one that went: whoever goes from clip to clip had the window make two
//! chains of its size for each, 3 ms and more of its thread \[measured\].

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use bsp_gpu::GpuDevice;
use windows::Win32::Foundation::{HWND, RECT};

use super::page::Drawn;
use crate::canvas::{Canvas, apart, around};
use crate::error::DrawError;
use crate::film;
use crate::films::Films;
use crate::ledger::{Step, Story};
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
    /// Nothing was drawn for a while since a film was below it.
    has_rested: bool,
    /// The films below the frame drawn last.
    films: Vec<Standing>,
    /// That frame has a film without a picture.
    lacks_film: bool,
    /// How many of the chain's buffers hold the page drawn last, its moving parts wherever they were.
    copies: u32,
    /// Where its moving parts were since then.
    moved: Moved,
    /// What the frame drawn last differs in from the one before it; none for all of it.
    areas: Option<Vec<RECT>>,
    /// How the frame drawn last was to be shown, which the desktop did not take.
    refused: Option<When>,
    /// What the desktop has.
    tree: Tree,
}

/// Where each moving part of a page was since that was drawn, in the page's order: any buffer of the chain
/// may still have it there.
#[derive(Default)]
struct Moved(Vec<Option<RECT>>);

impl Moved {
    /// The parts are at `moving` now: all that has to be drawn anew, in areas that share no pixel.
    fn with(&mut self, moving: &[Option<RECT>]) -> Vec<RECT> {
        // The same page has the same parts.
        self.0.resize(moving.len(), None);
        for (all, own) in self.0.iter_mut().zip(moving) {
            *all = own.map(|own| around(*all, own)).or(*all);
        }
        apart(self.0.iter().copied().flatten())
    }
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
        Ok(Self {
            drawer,
            card,
            chain,
            alpha,
            has_rested: false,
            films: Vec::new(),
            lacks_film: false,
            copies: 0,
            moved: Moved::default(),
            areas: None,
            refused: None,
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

    /// Whether the driver took the device away, or the desktop the tree on it.
    pub(crate) fn is_lost(&self) -> bool {
        self.drawer.gpu.removal().is_some() || self.tree.is_lost()
    }

    #[cfg(test)]
    pub(crate) fn gpu(&self) -> &Arc<GpuDevice> {
        &self.drawer.gpu
    }

    /// Takes the tree away, as the desktop does.
    #[cfg(test)]
    pub(crate) fn take_tree(&mut self) {
        self.tree.take();
    }

    /// The window has drawn nothing for a while: gives back what is kept of videos that are gone. Whether
    /// it wants a frame, which makes the interface opaque again (module doc).
    pub(crate) fn settle(&mut self) -> bool {
        film::spare::forget();
        if let Err(why) = self.drawer.gpu.tidy() {
            tracing::debug!("the driver keeps its memory: {why}");
        }
        self.has_rested = self.films.is_empty() && self.alpha != Alpha::Opaque;
        self.has_rested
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

    /// The pixels of the frame shown last, and how many areas of it were drawn; none for all of it.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> (Vec<u8>, Option<usize>) {
        let _held = self.drawer.gpu.hold();
        (self.chain.shown(&self.card), self.areas.as_ref().map(Vec::len))
    }

    /// Draws a frame of `size` pixels, for [`Self::show`]: a new one, or the last one once more.
    pub(crate) fn draw(
        &mut self,
        drawn: &Drawn,
        size: [u32; 2],
        (turn, story): (Turn, &mut Story),
    ) -> Result<(), DrawError> {
        let canvas = Canvas { size, pixels_per_point: drawn.pixels_per_point };
        // It asks others what they show, so nobody waits for the device meanwhile.
        let mut films = Films::of(&self.card, canvas, &drawn.jobs);
        let alpha = match (films.below.is_empty(), self.has_rested) {
            (false, _) => Alpha::Premultiplied,
            (true, true) => Alpha::Opaque,
            (true, false) => self.alpha,
        };
        self.has_rested = false;
        let is_new_chain = alpha != self.alpha || self.is_new_chain();
        story.end(Step::Drawing);
        // Whoever else draws with the device waits until the pass is whole.
        let _held = self.drawer.gpu.hold();
        story.end(Step::Device);
        let painter = &mut self.drawer.painter;
        painter.take(&drawn.pictures)?;
        if alpha != self.alpha {
            // A chain keeps its alpha for life. The new one gets this frame, and the desktop takes it
            // with the films (`Self::show`).
            self.chain = Chain::new(&self.card, size, alpha)?;
            self.alpha = alpha;
        }
        if turn == Turn::New || is_new_chain || films.below != self.films {
            self.copies = 0;
            self.moved = Moved::default();
        }
        let areas = self.moved.with(&films.moving);
        self.areas = Some(areas).filter(|areas| self.copies >= BUFFERS && !areas.is_empty());
        let target = self.chain.target(&self.card, size)?;
        painter.paint(&target, canvas, (&drawn.jobs, &films), self.areas.as_deref())?;
        painter.free(&drawn.pictures);
        self.films = std::mem::take(&mut films.below);
        self.lacks_film = films.lacks_one;
        story.end(Step::Drawing);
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

    /// Shows the frame drawn last, and the films below it where it left them room (module doc).
    pub(crate) fn show(&mut self, when: When, story: &mut Story) -> Result<Shown, DrawError> {
        let is_new_chain = self.is_new_chain();
        let is_rebuilt = is_new_chain || !self.tree.standing().eq(&self.films);
        let is_at_once = is_rebuilt || self.refused == Some(When::AtOnce);
        let when = if is_at_once { When::AtOnce } else { when };
        // A chain that is new has the slot nobody waited for yet.
        self.chain.has_slot_within(Duration::ZERO);
        story.end(Step::Desktop);
        let held = self.drawer.gpu.hold();
        story.end(Step::Device);
        let shown = self.chain.show(when, self.areas.as_deref())?;
        drop(held);
        if shown == Shown::NotYet {
            self.refused = Some(when);
            return Ok(shown);
        }
        self.refused = None;
        self.copies = BUFFERS.min(self.copies + 1);
        if is_new_chain {
            self.tree.show(self.chain.content())?;
        }
        if is_rebuilt {
            self.tree.stand(&self.films)?;
        }
        if when == When::AtOnce {
            self.tree.commit()?;
        }
        story.end(Step::Showing);
        Ok(shown)
    }

    /// Whether the interface has a chain the desktop does not know yet.
    fn is_new_chain(&self) -> bool {
        let content = self.chain.content();
        self.tree.page().is_none_or(|page| page.chain != content.chain)
    }

    /// Whether the frame drawn last is to be shown again.
    pub(crate) fn is_refused(&self) -> bool {
        self.refused.is_some()
    }

    /// Where the films stand that the desktop has, and whether it has the interface's chain.
    #[cfg(test)]
    pub(crate) fn has(&self) -> (Vec<[i32; 4]>, bool) {
        let place = |film: &Standing| {
            let RECT { left, top, right, bottom } = film.whole;
            [left, top, right, bottom]
        };
        (self.tree.standing().map(place).collect(), !self.is_new_chain())
    }
}
