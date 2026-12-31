//! The window: winit's, with a loop, a painter and a graphics device of our own. [`run`] opens it and
//! runs it to its close; here winit's events find their way to the parts:
//!
//! - `open` the open window: when it draws and what,
//! - `page` the app and egui, between the window's input and their commands to it,
//! - `due` when the next frame is due, asked by any thread; `pace` the display's rhythm,
//! - `life` whether there is a device, `make` how there comes one, `cover` what stands there meanwhile,
//! - `screen` the device with the painter and what the desktop takes,
//! - `icon` the window's icons.
//!
//! **Why not eframe.** It draws with OpenGL, whose frames go through a copy of the driver's, and the
//! desktop composes the window as a whole. Here the interface and a video are two layers the desktop
//! takes as they are, a frame of a new size is there before the window has it
//! (`crate::platform::edge`), and a window nobody uses gives the device back.

mod calm;
mod cover;
mod due;
mod icon;
mod life;
mod make;
mod open;
#[cfg(test)]
mod os_bound;
mod pace;
mod page;
mod screen;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::time::Clock;
use egui::{ViewportBuilder, ViewportId};
use egui_winit::accesskit_winit;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, DeviceEvents, EventLoop, EventLoopProxy};
use winit::platform::windows::WindowAttributesExtWindows as _;
use winit::window::{Window, WindowId};

use self::due::Due;
use self::make::Outcome;
use self::open::{Open, Parts, device};
use self::page::Page;
use self::screen::LARGEST;
use crate::App;
use crate::live::Again;
use crate::platform::bell::Bell;
use crate::platform::edge::{Edge, News};
use crate::platform::kept::{KeepError, Kept};
use crate::platform::second;

pub use self::make::Ahead;
pub use self::open::Problem;
pub(crate) use self::open::handle_of;
pub use self::screen::CardInfo;

/// What a window is opened with.
pub struct Setup<'a> {
    pub viewport: ViewportBuilder,
    pub clock: Arc<dyn Clock>,
    /// The device begun before there was a window.
    pub ahead: Ahead,
    /// Makes the app in the window, which is not shown yet.
    pub app: MakeApp<'a>,
}

/// Makes the app with egui's context in the window.
pub type MakeApp<'a> = Box<dyn FnOnce(&egui::Context, &Window) -> Box<dyn App> + 'a>;

/// What reaches the window's thread from elsewhere.
pub(crate) enum Event {
    /// Somebody asked for a frame while a loop of Windows' own ran, which hears no bell.
    Wake,
    /// The making of a device ended.
    Made(u64, Outcome),
    /// The making of a picture to stand in for it did.
    Kept(u64, Result<Box<Kept>, KeepError>),
    News(News),
    Access(accesskit_winit::Event),
    /// A test does something to the window that only the system or a driver does otherwise.
    #[cfg(test)]
    Meddle(Box<dyn FnOnce(&mut Open) + Send>),
}

impl From<accesskit_winit::Event> for Event {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

/// Opens the window of `setup` and runs it to its close.
///
/// # Errors
///
/// Why the window could not be opened, or stopped.
pub fn run(setup: Setup<'_>) -> Result<(), Problem> {
    run_on(EventLoop::<Event>::with_user_event().build()?, setup)
}

fn run_on(events: EventLoop<Event>, setup: Setup<'_>) -> Result<(), Problem> {
    events.set_control_flow(ControlFlow::Poll);
    let mut shell = Shell::new(setup, &events)?;
    if let Err(why) = second::set_aside() {
        tracing::warn!("a close from outside may miss the window: {why}");
    }
    events.run_app(&mut shell)?;
    shell.problem.map_or(Ok(()), Err)
}

/// Sends events to the window's thread from any other.
#[derive(Clone)]
struct Tell(Arc<Mutex<EventLoopProxy<Event>>>);

impl Tell {
    fn to(events: &EventLoop<Event>) -> Self {
        Self(Arc::new(Mutex::new(events.create_proxy())))
    }

    fn tell(&self, event: Event) {
        let proxy = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // A loop that ended needs to hear nothing.
        let _is_over = proxy.send_event(event);
    }

    fn proxy(&self) -> EventLoopProxy<Event> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

struct Shell<'a> {
    /// Until the window is open.
    setup: Option<Setup<'a>>,
    ctx: egui::Context,
    due: Arc<Due>,
    clock: Arc<dyn Clock>,
    tell: Tell,
    /// What the window's thread sleeps on.
    bell: Arc<Bell>,
    /// `Edge::is_looping`.
    is_looping: Arc<AtomicBool>,
    open: Option<Open>,
    problem: Option<Problem>,
}

impl<'a> Shell<'a> {
    fn new(setup: Setup<'a>, events: &EventLoop<Event>) -> Result<Self, Problem> {
        let tell = Tell::to(events);
        let clock = Arc::clone(&setup.clock);
        let bell = Arc::new(Bell::new().map_err(|why| Problem::Drawing(why.to_string()))?);
        let is_looping = Arc::new(AtomicBool::new(false));
        let (waker, ring, loops) = (tell.clone(), Arc::clone(&bell), Arc::clone(&is_looping));
        // A loop of Windows' own that begins while somebody asks looks at what is due anyway
        // (`crate::platform::edge`).
        let wake = move || {
            if loops.load(Ordering::Relaxed) { waker.tell(Event::Wake) } else { ring.ring() }
        };
        let due = Arc::new(Due::new(Arc::clone(&clock), wake));
        let ctx = egui::Context::default();
        // A page that wants another viewport gets it inside the window.
        ctx.set_embed_viewports(true);
        let asked = Arc::clone(&due);
        ctx.set_request_repaint_callback(move |info| asked.ask(info.delay));
        let asked = Arc::clone(&due);
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::NULL, Again(Arc::new(move || asked.ask_again())));
        });
        let setup = Some(setup);
        Ok(Self { setup, ctx, due, clock, tell, bell, is_looping, open: None, problem: None })
    }

    fn open(&mut self, events: &ActiveEventLoop, setup: Setup<'a>) -> Result<Open, Problem> {
        // The window hears of its own input only, not of every movement of the mouse.
        events.listen_device_events(DeviceEvents::Never);
        // Shown with its first frame, never empty.
        let viewport = setup.viewport.with_visible(false);
        let wanted = egui_winit::create_winit_window_attributes(&self.ctx, viewport.clone())
            .with_no_redirection_bitmap(true);
        let window = events.create_window(wanted)?;
        egui_winit::apply_viewport_builder_to_window(&self.ctx, &window, &viewport);
        let mut state = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            events,
            Some(scale_of(&window)),
            window.theme(),
            Some(LARGEST),
        );
        state.init_accesskit(events, &window, self.tell.proxy());
        let page = Page::new((setup.app)(&self.ctx, &window), state);
        let handle = handle_of(&window).ok_or(Problem::Handle)?;
        let (news, tell) = (self.tell.clone(), self.tell.clone());
        let is_looping = Arc::clone(&self.is_looping);
        let news = Box::new(move |heard| news.tell(Event::News(heard)));
        let edge = Edge::watch(handle, is_looping, news)
            .map_err(|why| Problem::Drawing(why.to_string()))?;
        Open::new(Parts {
            window,
            page,
            edge,
            ahead: setup.ahead,
            due: Arc::clone(&self.due),
            bell: Arc::clone(&self.bell),
            clock: Arc::clone(&self.clock),
            tell: Arc::new(move |event| tell.tell(event)),
        })
    }

    /// Ends the loop when the app let the window close or nothing can draw it. The window goes when the
    /// loop has ended, never inside one of its own messages.
    fn after<T>(&mut self, events: &ActiveEventLoop, done: Result<T, Problem>) -> Option<T> {
        let is_closing = self.open.as_mut().is_some_and(|open| open.page().is_closing());
        if is_closing {
            events.exit();
        }
        done.map_err(|why| {
            tracing::error!("the window stops: {why}");
            self.problem = Some(why);
            events.exit();
        })
        .ok()
    }
}

impl ApplicationHandler<Event> for Shell<'_> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let Some(setup) = self.setup.take() else { return };
        let opened = self.open(events, setup);
        self.open = self.after(events, opened);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        let Some(open) = &mut self.open else { return };
        let mut done = Ok(());
        match event {
            Event::Wake => open.wake(),
            Event::Made(number, outcome) => done = device::take(open, number, outcome),
            Event::Kept(number, kept) => device::keep(open, number, kept),
            Event::News(News::Displays) => done = open.displays_changed(),
            Event::News(News::Returns) => device::come_back(open),
            Event::Access(event) => open.page().access(event.window_event),
            #[cfg(test)]
            Event::Meddle(deed) => deed(open),
        }
        self.after(events, done);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _window: WindowId, event: WindowEvent) {
        if events.exiting() {
            return;
        }
        let Some(open) = &mut self.open else { return };
        // A wish to paint is no news for the page. egui takes it for some, and in a loop of Windows' own
        // each frame wishes for the next look.
        if event != WindowEvent::RedrawRequested {
            open.event(&event);
        }
        let mut done = Ok(());
        match event {
            WindowEvent::RedrawRequested => done = open.paint(),
            WindowEvent::Resized(size) => done = open.resize([size.width, size.height]),
            WindowEvent::Moved(_) => open.stand(),
            WindowEvent::ScaleFactorChanged { .. } => open.rescale(),
            // Somebody else ended it.
            WindowEvent::Destroyed => events.exit(),
            _ => {}
        }
        self.after(events, done);
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if events.exiting() {
            return;
        }
        let Some(open) = &mut self.open else { return };
        let turned = open.turn(events);
        self.after(events, turned);
    }

    fn exiting(&mut self, _events: &ActiveEventLoop) {
        self.open = None;
    }
}

#[expect(clippy::cast_possible_truncation, reason = "a display's scale is a few hundredths")]
fn scale_of(window: &Window) -> f32 {
    window.scale_factor() as f32
}
