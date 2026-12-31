//! Makes what draws the window ([`start`]) and the picture that stands there without it ([`keep`]), each
//! on a thread of its own: the driver takes a quarter of a second for a device, the picture waits for
//! the desktop, and the window goes on meanwhile.
//!
//! **Which card.** The one the window's display hangs on, so the desktop takes the frame without a copy
//! between cards. A remote session has displays that hang on none; then the first card there is. A PC
//! without one, or with a driver that fails, draws with Windows' software renderer.

use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_gpu::{GpuDevice, GpuError};

use super::life::{By, Make};
use super::screen::Drawer;
use crate::error::DrawError;
use crate::platform::kept::{KeepError, Kept, Last};

/// Why there is nothing to draw with.
#[derive(Debug, thiserror::Error)]
pub(crate) enum MakeError {
    #[error(transparent)]
    Device(#[from] GpuError),
    #[error(transparent)]
    Painter(#[from] DrawError),
    #[error("no thread to make a device on: {0}")]
    Thread(#[from] std::io::Error),
}

/// How it ended: something to draw with, or none because the window has the right one already.
pub(crate) type Outcome = Result<Option<Box<Drawer>>, MakeError>;

/// A device begun before there is a window, for the display Windows starts on.
pub struct Ahead(Option<JoinHandle<Result<Box<Drawer>, MakeError>>>);

impl Ahead {
    /// Begins it. The first thing a program does, because nothing before its first frame takes longer.
    pub fn begin() -> Self {
        let made = thread(|| on_card(bsp_gpu::card_of_display(None)?));
        // Without the thread the window makes its device itself.
        Self(made.ok())
    }

    /// None begun: the window makes its device when it is there.
    pub fn none() -> Self {
        Self(None)
    }

    fn end(self) -> Option<Box<Drawer>> {
        self.0?.join().ok()?.ok()
    }
}

/// Where the window stands and what it draws with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    /// The display's handle (`HMONITOR`).
    pub(crate) display: Option<isize>,
    /// The card the window draws with now.
    pub(crate) has: Option<u64>,
}

/// Makes `make` for a window at `place`; `tell` hears how it ended, on whatever thread.
pub(crate) fn start(
    make: Make,
    place: Place,
    ahead: Ahead,
    tell: impl Fn(u64, Outcome) + Send + Clone + 'static,
) {
    let on_thread = tell.clone();
    let begun = thread(move || on_thread(make.number, drawer(make.by, place, ahead)));
    if let Err(why) = begun {
        tell(make.number, Err(why.into()));
    }
}

/// Makes the picture of the window that has the `number`; `tell` hears of it, on whatever thread.
pub(crate) fn keep(
    number: u64,
    last: Last,
    tell: impl Fn(u64, Result<Box<Kept>, KeepError>) + Send + Clone + 'static,
) {
    let on_thread = tell.clone();
    let begun = thread(move || on_thread(number, Kept::of(&last).map(Box::new)));
    if let Err(why) = begun {
        tell(number, Err(why.into()));
    }
}

fn drawer(by: By, place: Place, ahead: Ahead) -> Outcome {
    let ahead = ahead.end();
    if by == By::Software || is_test() {
        return Ok(Some(Box::new(Drawer::new(bsp_gpu::software_device()?, true)?)));
    }
    let card = bsp_gpu::card_of_display(place.display)?;
    if place.has == Some(card) {
        return Ok(None);
    }
    match ahead {
        Some(drawer) if drawer.luid() == card => Ok(Some(drawer)),
        _ => on_card(card).map(Some),
    }
}

#[cfg(not(test))]
fn is_test() -> bool {
    false
}

/// A test needs no card and draws with Windows' renderer.
#[cfg(test)]
fn is_test() -> bool {
    !IS_MEASURED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Set by a measurement, which is no test and draws with the card.
#[cfg(test)]
pub(crate) static IS_MEASURED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn on_card(card: u64) -> Result<Box<Drawer>, MakeError> {
    let gpu: Arc<GpuDevice> = GpuDevice::shared(card)?;
    Ok(Box::new(Drawer::new(gpu, false)?))
}

fn thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<JoinHandle<T>> {
    std::thread::Builder::new().name("ui-device".to_owned()).spawn(work)
}
