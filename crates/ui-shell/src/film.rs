//! A video in the window ([`Film`]): where the page shows it, and who shows its pictures.
//!
//! - **Two sides.** The page paints [`Film::show`] where the video belongs, once for as long as
//!   nothing else changes. A player's thread shows each picture through its [`Projector`]. Neither
//!   waits for the other.
//! - **[`Place::Below`]**: a layer of its own below the interface, for a large video. The painter leaves
//!   a hole where the page painted the shape, and what the page paints later (a popup, the controls)
//!   stands above it. A new picture needs no frame of the interface. The layer has the video's own size,
//!   and the desktop scales it into its place, so the window's thread alone decides where it stands and
//!   the player's alone what it shows.
//! - **[`Place::Within`]**: a picture the interface draws, for a small one that scrolls, is cut off or
//!   lies between other things. A new one needs the window to draw its moving parts again
//!   ([`Projected::Again`]) and no pass of the page.
//! - **Nothing to see** until the projector's first picture, and again from [`Film::clear`] on: the
//!   pictures of a clip that closed never show in the next one's place, however late its thread is.
//! - **From clip to clip** it stays on what the last one was shown on, if the size is the same (`spare`).
//! - The device is that of the pictures. On another one than the window's a film below still shows, for
//!   as long as the player needs to follow the window to its card. One within cannot be drawn then, and
//!   says so ([`Film::is_showing`]): Windows' software renderer draws the window, or its card takes no
//!   clip and another decodes it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_gpu::{Fence, GpuDevice, PictureLease};
use bsp_model::time::{Clock as _, QpcClock, TimeSpan, Timestamp};
use egui::epaint::RectShape;
use egui::{Color32, CornerRadius, PaintCallback, Painter, Rect, TextureId, pos2};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11ShaderResourceView};
use windows::core::Interface as _;

use crate::error::DrawError;
use crate::ledger;
use crate::platform::Card;
use crate::platform::chain::{Alpha, Chain, Content, Seen, Shown, When};
use crate::platform::pipeline::Slot;
use crate::platform::press::{Press, Sheet};

pub use crate::platform::bell::{Bell, Rang};

pub(crate) mod spare;

/// How a film stands in the page (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Below,
    Within,
}

/// How samples become RGB: what the clip says of its colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    /// Luma black, luma range, chroma centre and chroma range in code values.
    pub range: [f32; 4],
    /// R from V, G from U, G from V, B from U.
    pub weights: [f32; 4],
}

/// The page's side of a video.
#[derive(Clone)]
pub struct Film(Arc<Shared>);

struct Shared {
    number: u64,
    place: Place,
    state: Mutex<State>,
}

struct State {
    /// Whose pictures count: each projector has the number of its time, and [`Film::clear`] ends it.
    reel: u64,
    showing: Option<Showing>,
    /// The size in pixels the page showed it in last.
    room: [u32; 2],
    /// The address of the device that page was drawn with; no hold on it, because a window that sleeps
    /// gives it back.
    window: usize,
    bell: Option<Arc<Bell>>,
}

/// What there is to see.
#[derive(Clone)]
pub(crate) enum Showing {
    Below(Content),
    Within { view: Slot<ID3D11ShaderResourceView>, card: Card },
}

impl Film {
    pub fn new(place: Place) -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        let state = State { reel: 0, showing: None, room: [0; 2], window: 0, bell: None };
        Self(Arc::new(Shared { number, place, state: Mutex::new(state) }))
    }

    pub fn place(&self) -> Place {
        self.0.place
    }

    /// Paints the film at `rect`: the whole picture there, cut at the painter's clip. `corners` round one
    /// within the interface.
    pub fn show(&self, painter: &Painter, rect: Rect, corners: CornerRadius) {
        // Also for a rect of no place, whose sides are no numbers.
        let is_there = rect.width() >= 1.0 && rect.height() >= 1.0;
        if !is_there {
            return;
        }
        // Tells this crate's painter of the film before what is drawn with it.
        painter.add(PaintCallback { rect, callback: Arc::new(self.clone()) });
        if self.0.place == Place::Within {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let picture = RectShape::filled(rect, corners, Color32::WHITE);
            painter.add(picture.with_texture(self.id(), whole));
        }
    }

    /// Under what the painter finds the picture of a film within the interface.
    pub(crate) fn id(&self) -> TextureId {
        TextureId::User(self.0.number)
    }

    /// Whether there is a picture to see, which the window can draw (module doc).
    pub fn is_showing(&self) -> bool {
        let state = self.0.lock();
        match &state.showing {
            Some(Showing::Below(_)) => true,
            Some(Showing::Within { card, .. }) => state.window == address(&card.device),
            None => false,
        }
    }

    /// Nothing to see until the first picture of a new projector; the last one's sleep ends.
    pub fn clear(&self) {
        let mut state = self.0.lock();
        state.reel += 1;
        state.showing = None;
        if let Some(bell) = state.bell.take() {
            bell.ring();
        }
    }

    /// Who shows the next clip's pictures, instead of whoever did.
    ///
    /// # Errors
    ///
    /// Windows gave no event or timer to sleep on.
    pub fn projector(&self) -> Result<Projector, DrawError> {
        self.clear();
        let bell = Arc::new(Bell::new()?);
        let mut state = self.0.lock();
        state.bell = Some(Arc::clone(&bell));
        let (film, displayed) = (Arc::clone(&self.0), Displayed::default());
        ledger::with(|ledger| ledger.opened(self.0.place));
        let opened_at = Some(QpcClock.now());
        Ok(Projector { film, reel: state.reel, bell, screen: None, displayed, opened_at })
    }

    /// Ends the projector's sleep.
    pub fn ring(&self) {
        if let Some(bell) = &self.0.lock().bell {
            bell.ring();
        }
    }

    /// What there is to see, for a frame of `card` that shows it `room` pixels large.
    pub(crate) fn seen(&self, card: &Card, room: [u32; 2]) -> Option<Showing> {
        let mut state = self.0.lock();
        (state.room, state.window) = (room, address(&card.device));
        state.showing.clone()
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Whoever panicked left a film with a picture or without.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The player's side of a video, on the player's thread.
pub struct Projector {
    film: Arc<Shared>,
    reel: u64,
    bell: Arc<Bell>,
    screen: Option<Screen>,
    displayed: Displayed,
    /// Until its first picture showed.
    opened_at: Option<Timestamp>,
}

/// The log hears of a clip at `place` that closed: `shown` of its pictures came, `passed` were left out.
pub fn closed(place: Place, shown: u64, passed: u64) {
    ledger::with(|ledger| ledger.closed(place, shown, passed));
}

/// How many pictures were on a display.
#[derive(Debug, Default)]
struct Displayed {
    count: Option<u64>,
    /// What the chain of now said last.
    last: Option<Seen>,
}

impl Displayed {
    /// The chain says `seen`. Of several pictures taken since the last word, no more were on the display than
    /// it was drawn anew.
    fn hear(&mut self, seen: Seen) {
        let new = self.last.replace(seen).map_or(1, |last| {
            let pictures = seen.pictures.wrapping_sub(last.pictures);
            pictures.min(seen.refreshes.wrapping_sub(last.refreshes))
        });
        *self.count.get_or_insert(0) += u64::from(new);
    }
}

/// What the pictures of one device are shown on.
struct Screen {
    card: Card,
    press: Press,
    on: On,
    /// The film shows it.
    is_known: bool,
    /// Its last picture is one of another clip.
    has_anothers: bool,
}

enum On {
    Chain(Chain),
    Sheet(Sheet),
}

/// What became of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projected {
    /// It shows; the page has to be drawn, because there was none before.
    New,
    /// It shows once the window draws its moving parts again (`crate::live::redraws`).
    Again,
    /// It shows instead of the one before, without the page.
    Next,
    /// The desktop still works on the one before.
    NotYet,
    /// The film shows another clip or nothing now.
    Gone,
}

impl Projector {
    /// Rings the bell the thread sleeps on, from any other.
    pub fn bell(&self) -> Arc<dyn Fn() + Send + Sync> {
        let bell = Arc::clone(&self.bell);
        Arc::new(move || bell.ring())
    }

    /// Sleeps until somebody rings or `most` is over.
    pub fn rest(&self, most: Option<Duration>) {
        self.bell.rest(most);
    }

    /// Sleeps until the next picture may be shown, somebody rings or `most` is over.
    pub fn wait(&mut self, most: Option<Duration>) -> Rang {
        let Some(Screen { on: On::Chain(chain), .. }) = &mut self.screen else { return Rang::Slot };
        if chain.has_slot() {
            return Rang::Slot;
        }
        let rang = self.bell.listen(Some(chain.slot()), most);
        if rang == Rang::Slot {
            chain.take_slot();
        }
        rang
    }

    /// Shows `picture`, for which [`Self::wait`] gave a slot. It waits for nothing but the card, once, with
    /// the first picture of a clip.
    ///
    /// # Errors
    ///
    /// Direct3D refused, which it does from a device's loss on; the next picture may lie on a new one.
    pub fn show(
        &mut self,
        picture: &PictureLease,
        colours: &Colours,
    ) -> Result<Projected, DrawError> {
        let gpu = picture.device();
        let size = [picture.shown().width, picture.shown().height];
        let size = match self.film.place {
            Place::Below => size,
            Place::Within => within(size, self.film.lock().room),
        };
        let screen = match self.screen.take() {
            Some(screen) if screen.fits(gpu, size) => screen,
            _ => {
                let spare = spare::take(self.film.place, gpu, size);
                // Its pictures so far were not of this clip.
                self.displayed.last = spare.as_ref().and_then(Screen::seen);
                spare.map_or_else(|| Screen::new(gpu, self.film.place, size), Ok)?
            }
        };
        let screen = self.screen.insert(screen);
        // Nobody could wait for the first slot of a chain that is new.
        if let On::Chain(chain) = &mut screen.on
            && !chain.has_slot_within(Duration::ZERO)
        {
            return Ok(Projected::NotYet);
        }
        let held = gpu.hold();
        let is_shown = screen.show((picture, colours), size)?;
        drop(held);
        if !is_shown {
            return Ok(Projected::NotYet);
        }
        if std::mem::take(&mut screen.has_anothers) {
            wait_for(gpu);
        }
        let mut state = self.film.lock();
        if state.reel != self.reel {
            return Ok(Projected::Gone);
        }
        if let Some(at) = self.opened_at.take() {
            ledger::with(|ledger| ledger.first(self.film.place, QpcClock.now() - at));
        }
        let is_new = !std::mem::replace(&mut screen.is_known, true) || state.showing.is_none();
        if is_new {
            state.showing = Some(screen.showing());
        }
        Ok(match self.film.place {
            _ if is_new => Projected::New,
            Place::Below => Projected::Next,
            Place::Within => Projected::Again,
        })
    }

    /// How many pictures were on a display so far, as far as the desktop says by now; none when it never did.
    /// The last ones are still on their way there.
    pub fn displayed(&mut self) -> Option<u64> {
        if let Some(seen) = self.screen.as_ref().and_then(Screen::seen) {
            self.displayed.hear(seen);
        }
        self.displayed.count
    }

    /// Lets go of what the pictures were shown on: the device is gone, or the clip closes.
    pub fn let_go(&mut self) {
        (self.screen, self.displayed.last) = (None, None);
        let mut state = self.film.lock();
        if state.reel == self.reel {
            state.showing = None;
        }
    }
}

impl Drop for Projector {
    fn drop(&mut self) {
        if let Some(screen) = self.screen.take() {
            spare::keep(self.film.place, screen);
        }
    }
}

/// How long the first picture of a clip may take on the card. Ours: a hundred times what it does.
const DRAWN: TimeSpan = TimeSpan::from_millis(100);

/// Waits until the card is done with what was drawn. The desktop shows the picture before it as long as it
/// is not, and that is one of another clip.
fn wait_for(gpu: &GpuDevice) {
    let is_drawn = Fence::new(gpu).and_then(|mut fence| fence.catch_up(gpu, DRAWN));
    if let Err(why) = is_drawn {
        tracing::debug!("the first picture of a clip shows before it is drawn: {why}");
    }
}

impl Screen {
    fn new(gpu: &GpuDevice, place: Place, size: [u32; 2]) -> Result<Self, DrawError> {
        let card = Card::of(gpu);
        let on = match place {
            Place::Below => On::Chain(Chain::new(&card, size, Alpha::Opaque)?),
            Place::Within => On::Sheet(Sheet::new(&card, size)?),
        };
        Ok(Self { press: Press::new(&card)?, card, on, is_known: false, has_anothers: false })
    }

    /// What the desktop says of its pictures.
    fn seen(&self) -> Option<Seen> {
        match &self.on {
            On::Chain(chain) => chain.seen(),
            On::Sheet(_) => None,
        }
    }

    /// Whether a picture of `gpu` can be shown on it, `size` pixels large.
    fn fits(&self, gpu: &GpuDevice, size: [u32; 2]) -> bool {
        let own = match &self.on {
            On::Chain(chain) => chain.size(),
            On::Sheet(sheet) => sheet.size,
        };
        self.card.device == *gpu.device() && own == size
    }

    /// Draws a picture and shows it; false when the desktop does not take it yet.
    fn show(
        &mut self,
        picture: (&PictureLease, &Colours),
        size: [u32; 2],
    ) -> Result<bool, DrawError> {
        match &mut self.on {
            On::Chain(chain) => {
                let target = [Some(chain.target(&self.card, size)?)];
                self.press.draw(&self.card, picture, (&target, size));
                Ok(chain.show(When::NextRefresh, None)? == Shown::Yes)
            }
            On::Sheet(sheet) => {
                self.press.draw(&self.card, picture, (&sheet.target, size));
                Ok(true)
            }
        }
    }

    fn showing(&self) -> Showing {
        match &self.on {
            On::Chain(chain) => Showing::Below(chain.content()),
            On::Sheet(sheet) => {
                Showing::Within { view: sheet.view.clone(), card: self.card.clone() }
            }
        }
    }
}

fn address(device: &ID3D11Device) -> usize {
    device.as_raw() as usize
}

/// The size a picture of `size` is drawn in for a room of the page: no larger than either.
fn within(size: [u32; 2], room: [u32; 2]) -> [u32; 2] {
    let is_smaller = room.iter().zip(size).all(|(room, own)| *room < own);
    let is_known = !room.contains(&0);
    if is_smaller && is_known { room } else { size }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::films;
    use crate::platform::stuck::{self, Stuck};

    #[test]
    fn a_small_film_is_drawn_no_larger_than_its_place_or_its_video() {
        let video = [2560, 1440];
        assert_eq!(within(video, [400, 225]), [400, 225]);
        assert_eq!(within(video, [4000, 2250]), video);
        assert_eq!(within(video, [0, 0]), video, "the page has not shown it yet");
    }

    #[test]
    fn a_picture_that_was_replaced_before_the_display_was_drawn_anew_does_not_count() {
        let mut displayed = Displayed::default();
        for (pictures, refreshes, count) in [
            (1, 100, 1),
            (1, 100, 1),
            (3, 104, 3),
            // Three more in the time of two.
            (6, 106, 5),
        ] {
            displayed.hear(Seen { pictures, refreshes });
            assert_eq!(displayed.count, Some(count), "{pictures} at {refreshes}");
        }
        // Another chain counts from its own start.
        displayed.last = None;
        displayed.hear(Seen { pictures: 1, refreshes: 107 });
        assert_eq!(displayed.count, Some(6));
    }

    /// A frame that took none left its chain a slot too many, and each one after it waited behind another
    /// for the clip's whole life.
    #[test]
    fn the_first_picture_of_a_chain_waits_for_its_slot_like_every_other() {
        let film = Film::new(Place::Below);
        let mut projector = film.projector().expect("a bell");
        let gpu = films::tests::gpu();
        stuck::be(Stuck::Slotless);
        assert_eq!(films::tests::show(&mut projector, &gpu, [128; 3]), Projected::NotYet);
        assert!(!film.is_showing());
        stuck::be(Stuck::Not);
        let Some(Screen { on: On::Chain(chain), .. }) = &projector.screen else {
            unreachable!("the chain is there")
        };
        chain.give_slot();
        assert_eq!(projector.wait(None), Rang::Slot);
        assert_eq!(films::tests::show(&mut projector, &gpu, [128; 3]), Projected::New);
    }

    /// Regression: the desktop made a chain for every clip a pointer rested on or an arrow key opened, and
    /// the whole desktop stood still for it when the PC was busy.
    #[test]
    fn the_next_clip_shows_on_the_chain_of_the_one_that_closed() {
        let (film, gpu) = (Film::new(Place::Below), films::tests::gpu());
        let chain = |projector: &Projector| match &projector.screen {
            Some(Screen { on: On::Chain(chain), .. }) => chain.content(),
            _ => unreachable!("a picture showed"),
        };
        let shown = |projector: &mut Projector| {
            let is = films::tests::show(projector, &gpu, [128; 3]);
            assert_eq!(is, Projected::New, "the page hears of each clip's first picture");
            assert!(film.is_showing());
            // The desktop is done with it, as it is long before somebody closes the clip.
            assert_eq!(projector.wait(None), Rang::Slot);
            chain(projector)
        };
        let mut first = film.projector().expect("a bell");
        let own = shown(&mut first);
        let mut second = film.projector().expect("a bell");
        assert!(!film.is_showing(), "the clip before is gone");
        drop(first);
        assert_eq!(shown(&mut second), own);
        drop(second);
        spare::forget();
        let mut third = film.projector().expect("a bell");
        assert_ne!(shown(&mut third), own, "the window rested between");
    }

    #[test]
    fn a_cleared_film_shows_nothing_of_the_projector_before() {
        let film = Film::new(Place::Below);
        let first = film.projector().expect("an event");
        let second = film.projector().expect("an event");
        assert_eq!((first.reel, second.reel), (1, 2));
        // The first one's thread must hear that its time is over.
        assert_eq!(first.bell.listen(None, None), Rang::Bell);
    }
}
