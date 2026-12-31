//! The open window ([`Open`]): its frames, in winit's loop and in Windows' own. What its device's life
//! means for them is in [`device`].
//!
//! - **One frame a turn.** winit's loop comes round between two frames, so input is taken before the
//!   next one is drawn, however long frames take. When nothing is due the turn sleeps
//!   (`crate::platform::bell`), never winit.
//! - **A frame needs a slot** of the chain (`crate::platform::chain`). When none comes, because the
//!   display is off or the PC is locked, the app's logic still runs for whoever asked, and the frame is
//!   owed until a slot comes. A frame of a new size waits for one like any other.
//! - **A frame the desktop refuses** changed nothing, not even whether the window is there. It is shown
//!   again as it is ([`Open::insist`]), unless another one is due.
//! - **Nobody sees a minimized window**: it draws nothing. The app's logic runs when somebody asks, at
//!   most ten times a second ([`TICK`]).
//! - **A window nobody uses sleeps**: without focus, and without a change for a while, it shows a picture
//!   of itself and has no device (`super::life`). Whatever wants a frame wakes it, the pointer over it
//!   first of all.
//! - **The last frame once more** ([`Open::draw_again`]) is what a playhead costs that moves on a page
//!   where nothing else does (`crate::live`): no pass of the page, the same meshes and one new.
//! - **A frame of a new size** is drawn before the window has it (`crate::platform::edge`).
//! - **Pictures** that never reached the device, or went with it, start over before the next frame
//!   (`Page::start_over`). One that a worker still brings from before then is missed by the painter
//!   when it is drawn, and they start over once more.

pub(crate) mod device;

use std::sync::Arc;
use std::time::Duration;

use bsp_model::time::{Clock, TimeSpan, Timestamp};
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::platform::windows::MonitorHandleExtWindows as _;
use winit::window::Window;

use super::Event;
use super::calm::Calm;
use super::cover::Cover;
use super::due::{Due, Next};
use super::icon;
use super::life::Life;
use super::make::Ahead;
use super::pace::Pace;
use super::page::{Drawn, Facts, Page, Unseen};
use super::screen::{LARGEST, Screen, Turn};
use crate::ledger::{self, Step, Story};
use crate::platform::bell::{Bell, Rang, Woke};
use crate::platform::chain::{Shown, When};
use crate::platform::edge::{self, Edge};
use crate::platform::kept::Kept;

/// How long a due frame waits for a slot before the app's logic runs without one.
const LATE: Duration = Duration::from_millis(100);
/// The same inside a message Windows waits for: two pictures of a slow display.
const LATE_INSIDE: Duration = Duration::from_millis(34);
/// How long the desktop gets that gave a slot and then refused the frame, which its documentation allows
/// and no driver here does.
const AGAIN: Duration = Duration::from_millis(1);
/// The time between two passes of a window nobody sees.
const TICK: TimeSpan = TimeSpan::from_millis(100);

/// Why a device that did not fail in a call is made anew.
const LOST: &str = "the driver or the desktop took it away";

/// Why the window stops.
#[derive(Debug, thiserror::Error)]
pub enum Problem {
    #[error("the window could not be opened: {0}")]
    Window(#[from] winit::error::OsError),
    #[error("the event loop failed: {0}")]
    Loop(#[from] winit::error::EventLoopError),
    #[error("the window has no handle")]
    Handle,
    #[error("nothing can draw the window: {0}")]
    Drawing(String),
}

pub(crate) struct Open {
    // In the order they go: the page with the app before the window it draws in.
    page: Page,
    screen: Option<Screen>,
    edge: Edge,
    handle: HWND,
    window: Window,
    life: Life,
    calm: Calm,
    ahead: Ahead,
    pace: Pace,
    due: Arc<Due>,
    bell: Arc<Bell>,
    clock: Arc<dyn Clock>,
    tell: Arc<dyn Fn(Event) + Send + Sync>,
    /// The display the window stands on (`HMONITOR`).
    display: Option<isize>,
    cpu: Option<Duration>,
    /// When a pass nobody sees ran last.
    ticked_at: Option<Timestamp>,
    sight: Sight,
    /// A picture is on no device (module doc).
    is_missing_pictures: bool,
    /// The frame drawn last brought the device new pictures, so the page may still be loading.
    brought_pictures: bool,
    /// A frame was due and found no slot.
    owes_frame: bool,
    /// The size of a frame that is drawn and waits for the window to get it.
    held: Option<[u32; 2]>,
    /// The last frame, while parts of it move by themselves.
    moving: Option<Drawn>,
    /// What the window had shown when nobody needed its device any more (`Screen::counts`).
    counts: Option<Vec<u32>>,
    cover: Cover<Box<Kept>>,
    /// How the time of the frame drawn last went.
    story: Story,
    /// When a frame waited for the desktop below other windows, since the last one it took.
    covered_at: Option<Timestamp>,
}

/// Whether anybody can see the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sight {
    /// It is shown with its first frame.
    NotYet,
    There,
    Minimized,
}

/// What the window is opened with.
pub(crate) struct Parts {
    pub(crate) window: Window,
    pub(crate) page: Page,
    pub(crate) edge: Edge,
    pub(crate) ahead: Ahead,
    pub(crate) due: Arc<Due>,
    pub(crate) bell: Arc<Bell>,
    pub(crate) clock: Arc<dyn Clock>,
    /// Tells the window's thread from whatever other.
    pub(crate) tell: Arc<dyn Fn(Event) + Send + Sync>,
}

impl Open {
    pub(crate) fn new(parts: Parts) -> Result<Self, Problem> {
        let Parts { window, page, edge, ahead, due, bell, clock, tell } = parts;
        let handle = handle_of(&window).ok_or(Problem::Handle)?;
        let story = Story::begin(&clock, None, None);
        let mut open = Self {
            page,
            screen: None,
            edge,
            handle,
            window,
            life: Life::default(),
            calm: Calm::default(),
            ahead,
            pace: Pace::default(),
            due,
            bell,
            clock,
            tell,
            display: None,
            cpu: None,
            ticked_at: None,
            sight: Sight::NotYet,
            is_missing_pictures: false,
            brought_pictures: false,
            owes_frame: false,
            held: None,
            moving: None,
            counts: None,
            cover: Cover::default(),
            story,
            covered_at: None,
        };
        open.stand();
        let first = open.life.open();
        device::make(&mut open, first);
        Ok(open)
    }

    pub(crate) fn page(&mut self) -> &mut Page {
        &mut self.page
    }

    /// Hands an event of the window to the page.
    pub(crate) fn event(&mut self, event: &WindowEvent) {
        let is_hand = matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
                | WindowEvent::Touch(_)
        );
        if is_hand || matches!(event, WindowEvent::Resized(_)) {
            self.cover.touch();
        }
        self.page.event(&self.window, event);
    }

    /// One turn of winit's loop: at most one frame, or a sleep until there may be one.
    pub(crate) fn turn(&mut self, events: &ActiveEventLoop) -> Result<(), Problem> {
        self.due.woke();
        self.notice_sight();
        let now = self.clock.now();
        if let Some(number) = self.life.give_back(now) {
            device::fall_asleep(self, number);
        }
        if self.sight == Sight::Minimized {
            return self.turn_unseen(now, events);
        }
        let next = self.due.next(self.pace.floor());
        let Some(screen) = &mut self.screen else {
            self.sleep(now, next);
            return Ok(());
        };
        if let Next::Rest(at) = next
            && screen.is_refused()
        {
            return self.insist(at.map(|at| length(at - now)));
        }
        let most = match next {
            // The frame that is owed has the parts that move.
            Next::Again if self.owes_frame => {
                self.due.begin_again();
                return Ok(());
            }
            Next::Frame | Next::Again => (!has_time(screen)).then_some(LATE),
            Next::Rest(at) if self.owes_frame => at.map(|at| length(at - now)),
            Next::Rest(at) => {
                device::doze(self, now);
                self.rest(now, [at, self.calm.ends_at()].into_iter().flatten().min());
                return Ok(());
            }
        };
        let woke = screen.chain().wait(&self.bell, most);
        if woke != Woke::Rang(Rang::Slot) {
            self.look_up();
        }
        match woke {
            Woke::Rang(Rang::Slot) if next == Next::Again => self.draw_again()?,
            Woke::Rang(Rang::Slot) => {
                self.draw(self.size(), Some(events))?;
                self.show(When::NextRefresh)?;
            }
            Woke::Rang(Rang::Late) if next == Next::Again => self.owes_frame = true,
            Woke::Rang(Rang::Late) if next == Next::Frame => {
                self.owes_frame = true;
                let _nobody_takes_one = self.due.begin();
                self.page.tick(&self.window, Unseen::Late);
            }
            Woke::Rang(_) | Woke::Message => {}
        }
        Ok(())
    }

    /// The device or what the desktop shows of it is gone. Nobody says so but for a paint message, so the
    /// window asks whenever it may be.
    fn is_lost(&self) -> bool {
        self.screen.as_ref().is_some_and(Screen::is_lost)
    }

    /// The desktop refused the last frame, and nothing else is due before `most` is over.
    fn insist(&mut self, most: Option<Duration>) -> Result<(), Problem> {
        let Some(screen) = &mut self.screen else { return Ok(()) };
        let woke = if screen.chain().has_slot() {
            self.bell.attend(None, Some(AGAIN))
        } else {
            screen.chain().wait(&self.bell, most)
        };
        match woke {
            Woke::Rang(Rang::Slot | Rang::Late) if screen.chain().has_slot() => {
                self.show(When::NextRefresh)
            }
            Woke::Rang(_) | Woke::Message => Ok(()),
        }
    }

    /// Rests until `at`, or until the device goes, somebody rings or sends the window a message.
    fn rest(&self, now: Timestamp, at: Option<Timestamp>) {
        let at = [at, self.life.gives_back_at()].into_iter().flatten().min();
        self.bell.attend(None, at.map(|at| length(at - now)));
    }

    /// A rest without a device.
    fn sleep(&mut self, now: Timestamp, next: Next) {
        match next {
            Next::Rest(at) if self.life.is_asleep() => self.rest(now, at),
            _ => {
                device::wake_up(self);
                // The arrival of the device is a message.
                self.bell.attend(None, None);
            }
        }
    }

    /// [`Self::turn`] of a minimized window.
    fn turn_unseen(&mut self, now: Timestamp, events: &ActiveEventLoop) -> Result<(), Problem> {
        match self.due.next(self.ticked_at.map(|at| at + TICK)) {
            Next::Frame => {
                self.ticked_at = Some(now);
                let _nobody_sees_it = self.due.begin();
                if self.page.is_wanted() {
                    self.pass_unseen(events)?;
                } else {
                    self.page.tick(&self.window, Unseen::Minimized);
                }
            }
            Next::Again => self.due.begin_again(),
            Next::Rest(at) => self.rest(now, at),
        }
        Ok(())
    }

    /// A pass of the page nobody sees, because the app asked for one.
    fn pass_unseen(&mut self, events: &ActiveEventLoop) -> Result<(), Problem> {
        let size = self.screen.as_ref().map_or([1, 1], Screen::size);
        let drawn = self.page.draw(&self.window, Some(events), facts(size, self.cpu, None));
        let taken = if let Some(screen) = &mut self.screen {
            screen.take(&drawn)
        } else {
            self.is_missing_pictures = true;
            Ok(())
        };
        drop(drawn);
        taken.or_else(|why| device::lose(self, &why))
    }

    /// winit was asked to redraw: Windows wants the window painted, or the edge moves, or a loop of
    /// Windows' own runs and a frame may be due.
    pub(crate) fn paint(&mut self) -> Result<(), Problem> {
        if let Some(size) = self.edge.next_size() {
            return self.draw_ahead(size);
        }
        // Windows asks for a paint when the desktop lost what it shows (`crate::platform::tree`).
        if self.is_lost() {
            return device::lose(self, &LOST);
        }
        if !self.edge.is_looping() || self.sight == Sight::Minimized {
            return Ok(());
        }
        let now = self.clock.now();
        let next = self.due.next(self.pace.floor());
        match next {
            // The device draws the frame when it comes.
            Next::Frame | Next::Again if self.screen.is_none() => device::wake_up(self),
            Next::Rest(_) if self.screen.as_ref().is_some_and(Screen::is_refused) => {
                self.show(When::NextRefresh)?;
                self.window.request_redraw();
            }
            Next::Frame | Next::Again => {
                match self.has_slot_inside() {
                    true if next == Next::Again => self.draw_again()?,
                    true => {
                        self.draw(self.size(), None)?;
                        self.show(When::NextRefresh)?;
                    }
                    false => {}
                }
                self.window.request_redraw();
            }
            Next::Rest(Some(at)) => {
                if !self.edge.paint_in(length(at - now)) {
                    // Early is better than never.
                    self.window.request_redraw();
                }
            }
            Next::Rest(None) => {}
        }
        Ok(())
    }

    /// Somebody asked for a frame while a loop of Windows' own ran.
    pub(crate) fn wake(&self) {
        // winit's comes round by itself when that is over.
        if self.edge.is_looping() {
            self.window.request_redraw();
        }
    }

    /// Draws the frame of a size the window is about to get (`crate::platform::edge`).
    fn draw_ahead(&mut self, size: [u32; 2]) -> Result<(), Problem> {
        let Some(was) = self.screen.as_ref().map(Screen::size) else { return Ok(()) };
        // Without a slot it is drawn when the window has the size.
        if self.sight == Sight::NotYet || size == was || !self.has_slot_inside() {
            return Ok(());
        }
        self.draw(size, None)?;
        edge::settle();
        if size[0] >= was[0] && size[1] >= was[1] {
            return self.show(When::AtOnce);
        }
        self.held = Some(size);
        Ok(())
    }

    /// The window has another size.
    pub(crate) fn resize(&mut self, size: [u32; 2]) -> Result<(), Problem> {
        self.stand();
        if size.contains(&0) || self.sight == Sight::NotYet {
            return Ok(());
        }
        if self.is_lost() {
            return device::lose(self, &LOST);
        }
        let is_held = self.held.take() == Some(size);
        if !is_held {
            if self.screen.as_ref().is_none_or(|screen| screen.size() == size) {
                return Ok(());
            }
            if !self.has_slot_inside() {
                self.owes_frame = true;
                return Ok(());
            }
            self.draw(size, None)?;
        }
        self.show(When::AtOnce)
    }

    /// Notices on which display the window stands, and what follows from it.
    pub(crate) fn stand(&mut self) {
        let display = self.window.current_monitor();
        let handle = display.as_ref().map(winit::monitor::MonitorHandle::hmonitor);
        if handle == self.display {
            return;
        }
        let is_first = self.display.is_none();
        self.display = handle;
        self.fit_display();
        if !is_first {
            device::look(self);
        }
    }

    /// The displays changed: their modes, their cards or which there are.
    pub(crate) fn displays_changed(&mut self) -> Result<(), Problem> {
        self.display = self.window.current_monitor().map(|display| display.hmonitor());
        self.fit_display();
        if self.is_lost() {
            return device::lose(self, &LOST);
        }
        device::look(self);
        Ok(())
    }

    fn fit_display(&mut self) {
        let rate = |display: winit::monitor::MonitorHandle| display.refresh_rate_millihertz();
        let own = self.window.current_monitor().and_then(rate);
        let fastest = self.window.available_monitors().filter_map(rate).max();
        self.pace = Pace::of(own, fastest);
        self.rescale();
    }

    /// The window has another scale, or may have.
    pub(crate) fn rescale(&mut self) {
        icon::dress(&self.window);
        self.due.ask(Duration::ZERO);
    }

    /// Notices whether anybody can see the window.
    fn notice_sight(&mut self) {
        let sight = match self.window.is_minimized() {
            _ if self.sight == Sight::NotYet => return,
            Some(true) => Sight::Minimized,
            _ => Sight::There,
        };
        if std::mem::replace(&mut self.sight, sight) == sight {
            return;
        }
        if sight == Sight::Minimized {
            self.life.hide(self.clock.now());
        } else {
            device::come_back(self);
            self.due.ask(Duration::ZERO);
        }
    }

    /// The first frame of a device, and the window with it when it was not shown yet.
    fn show_first(&mut self) -> Result<(), Problem> {
        self.due.ask(Duration::ZERO);
        if self.sight != Sight::Minimized && self.has_slot_inside() {
            self.draw(self.size(), None)?;
            self.show(When::AtOnce)?;
        }
        self.wake();
        Ok(())
    }

    /// Whether a frame may be drawn now, inside a message Windows waits for.
    fn has_slot_inside(&mut self) -> bool {
        self.screen.as_mut().is_some_and(|screen| screen.has_slot_within(LATE_INSIDE))
    }

    /// Runs a pass of the page and draws it, `size` pixels large; [`Self::show`] shows it.
    fn draw(&mut self, size: [u32; 2], events: Option<&ActiveEventLoop>) -> Result<(), Problem> {
        let Some(screen) = &mut self.screen else { return Ok(()) };
        if std::mem::take(&mut self.is_missing_pictures) {
            self.page.start_over();
        }
        let asked = self.due.begin();
        self.owes_frame = false;
        self.life.needed();
        self.calm.drew();
        self.cover.lift();
        let began = self.clock.now();
        self.story = Story::begin(&self.clock, asked, self.pace.floor());
        let mut drawn = self.page.draw(&self.window, events, facts(size, self.cpu, Some(screen)));
        self.story.end(Step::Page);
        let result = screen.draw(&drawn, size, (Turn::New, &mut self.story));
        self.brought_pictures = !drawn.pictures.set.is_empty();
        drawn.pictures.clear();
        self.moving = drawn.moves().then_some(drawn);
        self.cpu = Some(length(self.clock.now() - began));
        self.pace.drew(began);
        if screen.missed_one() {
            self.is_missing_pictures = true;
            self.due.ask(Duration::ZERO);
        }
        result.or_else(|why| device::lose(self, &why))
    }

    /// Draws and shows the last frame once more, with the parts that move as they are now.
    fn draw_again(&mut self) -> Result<(), Problem> {
        self.due.begin_again();
        self.life.needed();
        self.calm.drew();
        let size = self.size();
        let (Some(screen), Some(last)) = (&mut self.screen, &self.moving) else { return Ok(()) };
        if self.is_missing_pictures || screen.size() != size {
            self.due.ask(Duration::ZERO);
            return Ok(());
        }
        self.story = Story::begin(&self.clock, None, None);
        match screen.draw(last, size, (Turn::Again, &mut self.story)) {
            Ok(()) => self.show(When::NextRefresh),
            Err(why) => device::lose(self, &why),
        }
    }

    /// Shows the frame drawn last, and the window with the first one.
    fn show(&mut self, when: When) -> Result<(), Problem> {
        let Some(screen) = &mut self.screen else { return Ok(()) };
        // Only a frame at once reaches a window that shows nothing yet.
        let when = if self.sight == Sight::NotYet { When::AtOnce } else { when };
        match screen.show(when, &mut self.story) {
            Ok(Shown::Yes) => {
                let is_loading = self.brought_pictures || screen.lacks_film();
                let is_whole = !is_loading && self.page.is_whole();
                if let Some(soon) = self.cover.shown(self.clock.now(), is_whole) {
                    // Whether there are more pictures to come, only another frame can say.
                    let soon = if self.brought_pictures { Duration::ZERO } else { length(soon) };
                    self.due.ask(soon);
                }
            }
            Ok(Shown::NotYet) => {
                self.wake();
                return Ok(());
            }
            Err(why) => return device::lose(self, &why),
        }
        if self.sight == Sight::NotYet {
            self.sight = Sight::There;
            self.window.set_visible(true);
        } else {
            // The first frame waited for nothing anybody saw.
            let was_covered = self.covered_at.take().is_some();
            let is_covered = || was_covered || edge::is_covered(self.handle);
            ledger::with(|ledger| ledger.frame(&self.story, self.pace.period(), is_covered));
        }
        self.tell_log();
        Ok(())
    }

    /// The desktop gives no slot yet for the frame that is due. When that one is late by now, notices
    /// whether others lie over the window: it may lie on top again when the slot comes.
    fn look_up(&mut self) {
        let (now, period) = (self.clock.now(), self.pace.period());
        let is_late = self.due.asked_at().is_some_and(|at| now - at > period + period);
        if is_late && self.covered_at.is_none() && edge::is_covered(self.handle) {
            self.covered_at = Some(now);
        }
    }

    /// The line that is due, if one is (`crate::ledger`).
    fn tell_log(&self) {
        if let Some(line) = ledger::with(|ledger| ledger.line(self.clock.now())) {
            tracing::info!("{line}");
        }
    }

    /// [`Screen::shown`].
    #[cfg(test)]
    pub(crate) fn shown(&self) -> (Vec<u8>, Option<usize>) {
        self.screen.as_ref().expect("the window has its device").shown()
    }

    /// Whether the window has its device, and whether a picture kept of it stands above it.
    #[cfg(test)]
    pub(crate) fn has(&self) -> (bool, bool) {
        (self.screen.is_some(), self.cover.is_there())
    }

    #[cfg(test)]
    pub(crate) fn alpha(&self) -> crate::platform::chain::Alpha {
        self.screen.as_ref().expect("the window has its device").last(self.handle).alpha
    }

    #[cfg(test)]
    pub(crate) fn gpu(&self) -> &Arc<bsp_gpu::GpuDevice> {
        self.screen.as_ref().expect("the window has its device").gpu()
    }

    /// The desktop takes away what it shows of the window.
    #[cfg(test)]
    pub(crate) fn take_tree(&mut self) {
        self.screen.as_mut().expect("the window has a device").take_tree();
    }

    /// The chain of the interface, for a test of what its display does.
    #[cfg(test)]
    pub(crate) fn chain(&mut self) -> &mut crate::platform::chain::Chain {
        self.screen.as_mut().expect("the window has its device").chain()
    }

    /// [`Screen::has`].
    #[cfg(test)]
    pub(crate) fn stands(&self) -> (Vec<[i32; 4]>, bool) {
        self.screen.as_ref().expect("the window has its device").has()
    }

    /// Asks for a frame.
    #[cfg(test)]
    pub(crate) fn ask(&self) {
        self.due.ask(Duration::ZERO);
    }

    /// Nothing is due (`device::doze`).
    #[cfg(test)]
    pub(crate) fn doze(&mut self) {
        device::doze(self, self.clock.now());
    }

    /// What the next turn does, and whether the desktop has the last frame.
    #[cfg(test)]
    pub(crate) fn rests(&self) -> (Next, bool) {
        let floor = match self.sight {
            Sight::Minimized => self.ticked_at.map(|at| at + TICK),
            Sight::NotYet | Sight::There => self.pace.floor(),
        };
        let is_refused = self.screen.as_ref().is_some_and(Screen::is_refused);
        (self.due.next(floor), !self.owes_frame && !is_refused)
    }

    fn size(&self) -> [u32; 2] {
        let size = self.window.inner_size();
        [size.width.max(1), size.height.max(1)]
    }
}

fn facts(size: [u32; 2], cpu: Option<Duration>, screen: Option<&Screen>) -> Facts<'_> {
    Facts { size, cpu, card: screen.map(Screen::info), largest: LARGEST }
}

/// Whether a due frame waits for a slot of `screen` for as long as it takes, and not for [`LATE`].
#[cfg(not(test))]
fn has_time(_screen: &mut Screen) -> bool {
    false
}

/// A test's does, on a busy PC too, unless the test keeps the slots from it.
#[cfg(test)]
fn has_time(screen: &mut Screen) -> bool {
    !screen.chain().is_stalled()
}

/// `span` as the standard library's; nothing for one that is over.
fn length(span: TimeSpan) -> Duration {
    Duration::from_nanos(u64::try_from(span.as_hns()).unwrap_or(0).saturating_mul(100))
}

pub(crate) fn handle_of(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}
