//! The window thread (`bsp-shell`): hotkeys, mouse buttons and the tray icon on one hidden
//! window (`crate::platform`, window). It turns presses and menu choices into
//! [`ControlMsg`]s and takes tray views and hotkey settings from the control thread through a
//! mailbox of [`MAILBOX`] messages (our own limit; tray views are only sent when they change, so
//! it never fills in practice; a full mailbox drops the newest message and counts it).
//!
//! Bindings (submodule `bindings`): on every hotkey change, every change of the running game's
//! process ([`ShellMail::Game`]), every change of what its session records of the input
//! ([`ShellMail::Input`]) and every change of the foreground the poll sees, the thread
//! plans the bindings ([`crate::hotkeys::plan_bindings`]) and makes them with `RegisterHotKey`
//! and Raw Input. Game actions act only while the game is in front. It reports the
//! actions it could not bind (`ControlMsg::HotkeysTaken`) when that list changed, so the control
//! thread can show them as [`HealthIssue::HotkeyTaken`](bsp_model::stats::HealthIssue).
//!
//! Recorded input (`crate::input`): the thread owns the input log's writer. Every Raw
//! Input mouse and keyboard report goes into it, and the bindings tell it what the session
//! records and whether the game is in front; the engine reads the log on its own threads and
//! never waits for this one. While input is kept, the thread does not wake for each report: it
//! reads its Raw Input queue once per drain period (`crate::input`, submodule `drain`),
//! and a bound mouse button comes through the same read. When a session's input recording
//! ends, the thread logs its counts, the drain's and its own CPU time as one line.
//!
//! The tray: one icon per state, drawn once at the system DPI ([`icon_size`]); a double click
//! or "Open Backspin" starts the app from the recorder's folder, and a balloon says so when
//! it cannot ([`open_app_balloon`]); the menu's recording commands go to the control thread
//! stamped with the moment of the choice, "Don't record" with the game its menu showed. The icon
//! is added again after Explorer restarts (`TaskbarCreated`) and removed when the thread ends.
//!
//! The tray menu is the recorder's own window on this thread (`crate::platform`,
//! menu), opened on the user's click and closed by a choice, a click elsewhere or Escape.
//! It runs no modal loop: its inputs come through the same loop as everything else, so hotkeys
//! and the mailbox are served while it is open. It shows the view it opened with; a new view
//! shows at the next opening. The log says what closed it, next to the window's own two lines
//! about what was in front (`crate::platform`, menu, The overflow flyout).
//!
//! Closing: a `WM_CLOSE` to the window (the Restart Manager, `taskkill` without `/F`; the
//! window module's doc) is the tray's Quit: the control thread stops the pipeline, which finishes
//! a running long recording, and then drops the [`Shell`], which ends this thread and destroys
//! the window.
//!
//! The end of the Windows session: inside `WM_ENDSESSION` this thread asks the control thread to
//! quit and holds Windows until the pipeline has stopped, within a bound (submodule
//! `session_end`).
//!
//! Sleep, resume, lock and unlock reach the window as `WM_POWERBROADCAST` and
//! `WM_WTSSESSION_CHANGE` and go to the control thread as they are, which stops and starts the
//! pipeline (`crate::control`, submodule `presence`). So does the news that a device came or
//! went (`WM_DEVICECHANGE`), for which the `bsp-analog` thread looks for its keyboard again
//! (`crate::analog`).

use std::convert::Infallible;
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_input::Capture;
use bsp_model::settings::{HotkeyAction, HotkeySettings};
use bsp_model::time::Clock;
use tracing::{debug, info, warn};

use crate::input::InputCapture;
use crate::platform::{
    self, HiddenWindow, Icon, MenuWindow, NotifyIcon, WindowEvent, WindowHandle,
};
use crate::queue::{ActionSource, ControlMsg, ControlQueue};
use crate::tray::menu::{Menu, MenuInput, MenuOutcome};
use crate::tray::{
    GameSwitch, MenuCommand, TrayIcon, TrayView, icon_pixels, icon_size, open_app_balloon,
};

mod bindings;
mod session_end;

use bindings::{Bindings, WindowInput};
pub use session_end::SESSION_END_WAIT;
use session_end::SessionEnd;

/// Messages queued for the window thread.
pub const MAILBOX: usize = 16;

/// What the control thread sends the window thread.
#[derive(Debug)]
pub enum ShellMail {
    Tray(TrayView),
    Hotkeys(HotkeySettings),
    /// The process id of the game the pipeline runs for, on every change; `None` while no game
    /// runs (`PipelineStatus::game_pid`).
    Game(Option<u32>),
    /// What the running game's session records of the input, on every change; `Capture::OFF`
    /// while no session records input.
    Input(Capture),
    Quit,
}

/// The running window thread; dropping it closes the tray menu, removes the tray icon,
/// unregisters the hotkeys and joins the thread.
pub struct Shell {
    mail: SyncSender<ShellMail>,
    window: WindowHandle,
    thread: Option<JoinHandle<()>>,
    dropped: AtomicU64,
    /// Never sends; dropping it ends a session end's wait on the window thread
    /// (`session_end`).
    stopped: Option<Sender<Infallible>>,
}

impl Shell {
    /// Starts the window thread and waits until its window exists. `input` is the input
    /// overlay's capture, which the thread feeds from then on; without one no input is kept.
    pub fn start(
        queue: ControlQueue,
        clock: Arc<dyn Clock>,
        input: Option<InputCapture>,
    ) -> io::Result<Self> {
        Self::start_with(queue, clock, input, SESSION_END_WAIT)
    }

    /// [`Self::start`] with the session end's bound; the tests hold it beyond their watchdog.
    fn start_with(
        queue: ControlQueue,
        clock: Arc<dyn Clock>,
        input: Option<InputCapture>,
        session_end_wait: Duration,
    ) -> io::Result<Self> {
        let (mail, inbox) = sync_channel(MAILBOX);
        let (ready, created) = sync_channel(1);
        let (session_end, stopped) = SessionEnd::new(queue.clone(), session_end_wait);
        let thread = thread::Builder::new()
            .name("bsp-shell".to_owned())
            .spawn(move || window_thread(queue, clock, input, inbox, session_end, &ready))?;
        let window = match created.recv() {
            Ok(Ok(window)) => window,
            Ok(Err(e)) => {
                join(thread);
                return Err(e);
            }
            Err(_) => {
                join(thread);
                return Err(io::Error::other("the window thread ended before its window existed"));
            }
        };
        let dropped = AtomicU64::new(0);
        Ok(Self { mail, window, thread: Some(thread), dropped, stopped: Some(stopped) })
    }

    /// Queues `mail` and wakes the window thread; never waits.
    pub fn send(&self, mail: ShellMail) {
        if let Err(e) = self.mail.try_send(mail) {
            let dropped = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            warn!("the window thread's mailbox refused a message ({dropped} so far): {e}");
            return;
        }
        if let Err(e) = self.window.post_mail() {
            debug!("the window thread was not woken: {e}");
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        // First: a session end that waits on the window thread returns, so the thread reads its
        // mailbox again before the send below waits for room (`session_end`).
        drop(self.stopped.take());
        // Waits for room: the window thread drains its mailbox at once, and Quit must arrive.
        if self.mail.send(ShellMail::Quit).is_ok()
            && let Err(e) = self.window.post_mail()
        {
            debug!("the window thread was not woken to quit: {e}");
        }
        if let Some(thread) = self.thread.take() {
            join(thread);
        }
    }
}

fn join(thread: JoinHandle<()>) {
    if thread.join().is_err() {
        warn!("the window thread panicked");
    }
}

fn window_thread(
    queue: ControlQueue,
    clock: Arc<dyn Clock>,
    input: Option<InputCapture>,
    mail: Receiver<ShellMail>,
    session_end: SessionEnd,
    ready: &SyncSender<io::Result<WindowHandle>>,
) {
    platform::set_dpi_awareness();
    let on_session_end = move || {
        // The outcome is in the log; only the tests read the returned one.
        session_end.run();
    };
    let window = match HiddenWindow::create(Arc::clone(&clock), on_session_end, input) {
        Ok(window) => window,
        Err(e) => {
            // The starter waits for this answer; it is gone only if it gave up.
            let _starter_gone = ready.send(Err(e));
            return;
        }
    };
    if ready.send(Ok(window.handle())).is_err() {
        return;
    }
    let mut state = ShellState::new(queue, clock, mail);
    window.run(|window, event| state.handle(window, event));
    state.close(&window);
}

struct ShellState {
    queue: ControlQueue,
    clock: Arc<dyn Clock>,
    mail: Receiver<ShellMail>,
    icons: Vec<(TrayIcon, Icon)>,
    notify: NotifyIcon,
    view: Option<TrayView>,
    /// The tray menu while it is open.
    menu: Option<OpenMenu>,
    bindings: Bindings,
    app_dir: Option<PathBuf>,
}

/// The open tray menu: its window, its layout and the game its switch names.
struct OpenMenu {
    window: MenuWindow,
    menu: Menu,
    game_switch: Option<GameSwitch>,
}

impl ShellState {
    fn new(queue: ControlQueue, clock: Arc<dyn Clock>, mail: Receiver<ShellMail>) -> Self {
        let size = icon_size(platform::system_dpi());
        let icons = TrayIcon::ALL
            .into_iter()
            .filter_map(|state| match Icon::from_bgra(&icon_pixels(state, size), size) {
                Ok(icon) => Some((state, icon)),
                Err(e) => {
                    warn!("the {state:?} tray icon was not created: {e}");
                    None
                }
            })
            .collect();
        let app_dir =
            std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        Self {
            queue,
            clock,
            mail,
            icons,
            notify: NotifyIcon::new(),
            view: None,
            menu: None,
            bindings: Bindings::new(),
            app_dir,
        }
    }

    fn handle(&mut self, window: &HiddenWindow, event: WindowEvent) -> ControlFlow<()> {
        match event {
            WindowEvent::Hotkey { id, at } => {
                if let Some(action) = self.bindings.hotkey(&WindowInput(window), id, at) {
                    self.push(ControlMsg::Action { action, at, source: ActionSource::Hotkey });
                }
            }
            WindowEvent::MouseButtons { flags, at } => {
                for action in self.bindings.mouse_buttons(&WindowInput(window), flags, at) {
                    self.push(ControlMsg::Action { action, at, source: ActionSource::Hotkey });
                }
            }
            WindowEvent::Key { vkey, make_code, flags } => {
                self.bindings.key(vkey, make_code, flags);
            }
            WindowEvent::Poll => {
                let taken = self.bindings.poll(&mut WindowInput(window));
                self.report_taken(taken);
            }
            WindowEvent::TrayMenu { x, y } => self.open_menu(window, x, y),
            WindowEvent::Menu { menu, input } => self.menu_input(window, menu, input),
            WindowEvent::TrayOpen => self.open_app(window),
            WindowEvent::TaskbarCreated => {
                self.notify.forget();
                self.show(window);
            }
            WindowEvent::Mail => return self.read_mail(window),
            WindowEvent::Close => {
                info!("asked to close (WM_CLOSE): quitting as from the tray");
                self.push(ControlMsg::Quit);
            }
            WindowEvent::Presence(event) => self.push(ControlMsg::Presence(event)),
            WindowEvent::Devices => self.push(ControlMsg::DevicesChanged),
        }
        ControlFlow::Continue(())
    }

    fn read_mail(&mut self, window: &HiddenWindow) -> ControlFlow<()> {
        let mut new_view = false;
        let flow = loop {
            match self.mail.try_recv() {
                Ok(ShellMail::Tray(view)) => {
                    self.view = Some(view);
                    new_view = true;
                }
                Ok(ShellMail::Hotkeys(hotkeys)) => {
                    let taken = self.bindings.bind(&mut WindowInput(window), hotkeys);
                    self.report_taken(taken);
                }
                Ok(ShellMail::Game(game)) => {
                    let taken = self.bindings.follow_game(&mut WindowInput(window), game);
                    self.report_taken(taken);
                }
                Ok(ShellMail::Input(capture)) => {
                    let taken = self.bindings.follow_input(&mut WindowInput(window), capture);
                    self.report_taken(taken);
                }
                Ok(ShellMail::Quit) | Err(TryRecvError::Disconnected) => {
                    break ControlFlow::Break(());
                }
                Err(TryRecvError::Empty) => break ControlFlow::Continue(()),
            }
        };
        if new_view && flow.is_continue() {
            self.show(window);
        }
        flow
    }

    fn show(&mut self, window: &HiddenWindow) {
        let Some(view) = &self.view else { return };
        let Some((_, icon)) = self.icons.iter().find(|(state, _)| *state == view.icon) else {
            return;
        };
        if !self.notify.show(window, icon, &view.tooltip) {
            debug!("the notification area is not there yet; the icon follows when it starts");
        }
    }

    /// Opens the tray menu at the user's click; one that is still open closes first.
    fn open_menu(&mut self, window: &HiddenWindow, x: i32, y: i32) {
        self.menu = None;
        let Some(view) = &self.view else { return };
        match MenuWindow::open(&view.menu, x, y, window.hwnd()) {
            Ok((window, menu)) => {
                let game_switch = view.game_switch.clone();
                self.menu = Some(OpenMenu { window, menu, game_switch });
            }
            Err(e) => warn!("the tray menu did not open: {e}"),
        }
    }

    /// One input of the open menu's window; an input of a menu that closed meanwhile is dropped.
    fn menu_input(&mut self, window: &HiddenWindow, generation: u32, input: MenuInput) {
        let Some(open) = self.menu.as_mut().filter(|open| open.window.generation() == generation)
        else {
            return;
        };
        match open.menu.handle(input) {
            MenuOutcome::Unchanged => {}
            MenuOutcome::Redraw => {
                if let Err(e) = open.window.paint(&open.menu) {
                    warn!("the tray menu was not drawn: {e}");
                }
            }
            MenuOutcome::Close => {
                info!("the tray menu closes on {input:?}");
                self.menu = None;
            }
            MenuOutcome::Chosen(command) => {
                info!("the tray menu closes on the choice {command:?}");
                let game_switch = self.menu.take().and_then(|open| open.game_switch);
                self.run_command(window, command, game_switch);
            }
        }
    }

    /// Runs a command the user chose in the menu; `game_switch` is the game the menu named.
    fn run_command(
        &self,
        window: &HiddenWindow,
        command: MenuCommand,
        game_switch: Option<GameSwitch>,
    ) {
        let at = self.clock.now();
        match command {
            MenuCommand::OpenApp => self.open_app(window),
            MenuCommand::Quit => self.push(ControlMsg::Quit),
            MenuCommand::GameSwitch => {
                if let Some(GameSwitch { game, record }) = game_switch {
                    self.push(ControlMsg::SetGameRecording { game, record });
                }
            }
            MenuCommand::SaveClip
            | MenuCommand::ToggleReplayBuffer
            | MenuCommand::ToggleRecording => {
                if let Some(action) = command.action() {
                    self.push(ControlMsg::Action { action, at, source: ActionSource::Tray });
                }
            }
        }
    }

    fn open_app(&self, window: &HiddenWindow) {
        let started = match &self.app_dir {
            Some(dir) => platform::open_app(dir),
            None => {
                Err(io::Error::new(io::ErrorKind::NotFound, "the recorder's folder is unknown"))
            }
        };
        // The folder is outside the app's data folders, so the log does not name it.
        if let Err(e) = &started {
            warn!("Backspin was not started from the recorder's folder: {e}");
        }
        if let Some(balloon) = open_app_balloon(&started)
            && !self.notify.balloon(window, &balloon)
        {
            debug!("the balloon about the app did not show");
        }
    }

    /// Tells the control thread which bindings are taken, when that changed.
    fn report_taken(&self, taken: Option<Vec<HotkeyAction>>) {
        if let Some(taken) = taken {
            self.push(ControlMsg::HotkeysTaken(taken));
        }
    }

    fn close(&mut self, window: &HiddenWindow) {
        self.menu = None;
        self.bindings.release(&mut WindowInput(window));
        self.notify.remove(window);
    }

    fn push(&self, msg: ControlMsg) {
        if let Err(dropped) = self.queue.push(msg) {
            warn!(?dropped, "the control queue is full; a press was dropped");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use bsp_input::{InputLog, Track};
    use bsp_model::settings::{Hotkey, Modifiers, RecordingSettings};
    use bsp_model::time::{QpcClock, TimeSpan, Timestamp};
    use bsp_testkit::Watchdog;

    use super::*;
    use crate::hotkeys::FOCUS_POLL;
    use crate::input::{DRAIN_PERIOD, RawBatch, RawMouse, RawQueue, RawReport, SessionSummary};

    /// The recorder has one window per process (its class is registered once), so the tests that
    /// create it take turns.
    static ONE_WINDOW: Mutex<()> = Mutex::new(());

    fn window_turn() -> MutexGuard<'static, ()> {
        ONE_WINDOW.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(queue: &ControlQueue) -> ControlMsg {
        std::iter::repeat_with(|| queue.recv(None)).flatten().next().unwrap()
    }

    #[test]
    #[ignore = "display: creates the recorder's hidden window and sends it WM_ENDSESSION"]
    fn the_session_end_holds_windows_until_the_shell_drops_even_with_a_full_mailbox() {
        let _turn = window_turn();
        let _watchdog = Watchdog::new("session end on the window", Duration::from_secs(20));
        let queue = ControlQueue::new();
        // A bound beyond the watchdog: only the shell's drop can end the wait.
        let wait = Duration::from_secs(3600);
        let shell = Shell::start_with(queue.clone(), Arc::new(QpcClock), None, wait).unwrap();
        let window = shell.window.clone();
        let windows_side = thread::spawn(move || window.send_end_session());
        assert!(matches!(next(&queue), ControlMsg::Quit), "asked from inside WM_ENDSESSION");
        // Mail the stopping control thread may send meanwhile (Quit: it shows nothing).
        for _ in 0..MAILBOX {
            shell.send(ShellMail::Quit);
        }
        assert!(!windows_side.is_finished(), "Windows waits for the stop");
        drop(shell);
        assert_eq!(windows_side.join().unwrap(), 0, "WM_ENDSESSION answered");
    }

    #[test]
    #[ignore = "display: creates the recorder's hidden window and posts it WM_CLOSE"]
    fn a_close_request_quits_like_the_tray_and_leaves_the_window_to_the_recorder() {
        let _turn = window_turn();
        let _watchdog = Watchdog::new("close request", Duration::from_secs(20));
        let queue = ControlQueue::new();
        let shell = Shell::start(queue.clone(), Arc::new(QpcClock), None).unwrap();
        shell.window.post_close().unwrap();
        assert!(matches!(next(&queue), ControlMsg::Quit));
        assert!(shell.window.exists(), "only the recorder destroys its window");
        let window = shell.window.clone();
        drop(shell);
        assert!(!window.exists(), "gone with the shell");
    }

    #[test]
    #[ignore = "display: registers and unregisters one global hotkey on the interactive desktop"]
    fn a_free_hotkey_registers_and_unregisters() {
        let _turn = window_turn();
        let window = HiddenWindow::create(Arc::new(QpcClock), || {}, None).unwrap();
        // Ctrl+Alt+Shift+F24: no keyboard has the key, so nobody else owns the binding.
        let all = Modifiers::CTRL.union(Modifiers::ALT).union(Modifiers::SHIFT);
        let hotkey = Hotkey::key(all, 0x87);
        platform::register_hotkey(&window, 1, hotkey).unwrap();
        assert!(platform::register_hotkey(&window, 2, hotkey).is_err(), "taken by ourselves now");
        platform::unregister_hotkey(&window, 1).unwrap();
    }

    /// How long each rate of the feed runs.
    const FEED: Duration = Duration::from_secs(10);
    /// How far apart the feeder posts the window a `WM_CLOSE`, a message like any other.
    const MESSAGE_EVERY: i64 = 100;

    /// What a session with the default settings records.
    fn recorded() -> Capture {
        Capture::of(&RecordingSettings::default())
    }

    /// The Raw Input queue of the feed: what the feeder thread put into a channel, in place
    /// of what Windows queues for a real mouse. No input is synthesised (AC-03).
    struct FedQueue(Receiver<RawReport>);

    impl RawQueue for FedQueue {
        fn capacity(&self) -> usize {
            512
        }

        fn read(&mut self, batch: &mut RawBatch) -> io::Result<bool> {
            while !batch.is_full() {
                let Ok(report) = self.0.try_recv() else { return Ok(false) };
                batch.push(report);
            }
            Ok(true)
        }
    }

    /// What one rate of the feed left behind.
    struct Fed {
        summary: SessionSummary,
        /// The summed movement the log holds.
        sum: (i64, i64),
        /// The longest time between two bins in a row, in milliseconds.
        widest_gap: u32,
        /// The `WM_CLOSE` messages the loop handled meanwhile.
        messages: i64,
    }

    /// Runs the recorder's window on a thread named like the recorder's, with the drain
    /// running as in a session whose game is in front, and feeds its queue `rate` made-up
    /// mouse movements a second for [`FEED`], each one count right and two up; a `WM_CLOSE`
    /// goes to the window every [`MESSAGE_EVERY`] ms beside them. A movement takes the way of
    /// a drained report from the queue's read to the capture, without `GetRawInputBuffer`;
    /// the wait, the timer and the loop are the recorder's. The foreground poll's timer runs
    /// as in a session.
    fn feed(rate: u32) -> Fed {
        let clock: Arc<dyn Clock> = Arc::new(QpcClock);
        let started = clock.now();
        let (writer, reader) = InputLog::start(started, TimeSpan::from_secs(120));
        let capture = InputCapture::new(writer, reader.clone());
        let (ready, created) = sync_channel(1);
        let (feeder, queue) = sync_channel(1 << 16);
        let window_clock = Arc::clone(&clock);
        let window_thread = move || {
            let window = HiddenWindow::create(window_clock, || {}, Some(capture)).unwrap();
            window.drain_from(Box::new(FedQueue(queue))).unwrap();
            window.set_poll(Some(FOCUS_POLL)).unwrap();
            assert_eq!(HiddenWindow::keep_input(recorded(), true), None);
            window.set_drain(Some(DRAIN_PERIOD)).unwrap();
            ready.send(window.handle()).unwrap();
            let (mut summary, mut messages) = (None, 0);
            window.run(|_, event| match event {
                WindowEvent::Poll => {
                    assert_eq!(HiddenWindow::keep_input(recorded(), true), None);
                    ControlFlow::Continue(())
                }
                WindowEvent::Close => {
                    messages += 1;
                    ControlFlow::Continue(())
                }
                WindowEvent::Mail => {
                    summary = HiddenWindow::keep_input(Capture::OFF, false);
                    ControlFlow::Break(())
                }
                _ => ControlFlow::Continue(()),
            });
            window.set_drain(None).unwrap();
            (summary.unwrap(), messages)
        };
        let thread = thread::Builder::new().name("bsp-shell".to_owned()).spawn(window_thread);
        let thread = thread.unwrap();
        let window = created.recv().unwrap();
        // The feeder spins to its next due time: a sleep is far coarser than 125 µs.
        let spin_to = |due: Timestamp| {
            while clock.now() < due {
                std::hint::spin_loop();
            }
        };
        let period = TimeSpan::from_hns(10_000_000 / i64::from(rate));
        let reports = i64::from(rate) * i64::try_from(FEED.as_secs()).unwrap();
        let moved = RawReport::Mouse(RawMouse { last_x: 1, last_y: -2, ..RawMouse::default() });
        let start = clock.now();
        for report in 0..reports {
            spin_to(start + period.mul(report));
            feeder.try_send(moved).unwrap();
            if report % (i64::from(rate) * MESSAGE_EVERY / 1000) == 0 {
                window.post_close().unwrap();
            }
        }
        // Ten drains pass before the session ends, so the last movements are read.
        spin_to(clock.now() + TimeSpan::from_millis(20));
        window.post_mail().unwrap();
        let (summary, messages) = thread.join().unwrap();
        let mut track = Track::default();
        reader.copy(started, started, clock.now(), &mut track);
        let sum = track
            .mouse
            .iter()
            .fold((0, 0), |(x, y), sample| (x + i64::from(sample.dx), y + i64::from(sample.dy)));
        let gaps = track.mouse.windows(2).map(|pair| pair[1].t_ms - pair[0].t_ms);
        Fed { summary, sum, widest_gap: gaps.max().unwrap_or(0), messages }
    }

    /// The numbers for the input capture: the window thread's CPU, the bins and the widest gap
    /// between two of them at 1 kHz and 8 kHz, and the capture's own time for one report. Run it
    /// in a release build with `--ignored --nocapture`.
    #[test]
    #[ignore = "display and timing: creates the recorder's hidden window and feeds its drain made-up mouse movements for 20 s"]
    fn the_window_thread_keeps_a_feed_of_one_and_of_eight_kilohertz() {
        let _turn = window_turn();
        let _watchdog = Watchdog::new("input feed", Duration::from_secs(120));
        for rate in [1000_u32, 8000] {
            let Fed { summary, sum, widest_gap, messages } = feed(rate);
            println!(
                "input feed at {rate} Hz for {} s: {summary}; widest gap between two bins \
                 {widest_gap} ms; {messages} other messages handled",
                FEED.as_secs()
            );
            let reports = u64::from(rate) * FEED.as_secs();
            assert_eq!(summary.reports, reports, "every fed movement reached the capture");
            assert_eq!(summary.drain.by_message, 0, "all of them through the drain");
            let moved = i64::from(rate) * i64::try_from(FEED.as_secs()).unwrap();
            assert_eq!(sum, (moved, -2 * moved), "the bins hold every count");
            let bins = FEED.as_secs() * 1000;
            // The feed's last movement may open one more millisecond than whole seconds hold,
            // and the last drain's stamps may reach one period past it.
            let late = u64::try_from(DRAIN_PERIOD.as_millis()).unwrap();
            let range = bins * 9 / 10..=bins + 1 + late;
            assert!(range.contains(&summary.log.mouse_samples), "{summary:?}");
            assert_eq!(summary.log.saturated_bins, 0);
            let seconds = i64::try_from(FEED.as_secs()).unwrap();
            assert_eq!(messages, seconds * 1000 / MESSAGE_EVERY, "no message waits for the feed");
            // One drain per period, give or take the ticks a busy host held back.
            let drains = FEED.as_millis() / DRAIN_PERIOD.as_millis();
            let drains = u64::try_from(drains).unwrap();
            assert!((drains * 8 / 10..=drains + 20).contains(&summary.drain.drains), "{summary:?}");
            let bound = u32::try_from(DRAIN_PERIOD.as_millis()).unwrap() + 1;
            assert!(widest_gap <= bound, "a gap of {widest_gap} ms between two bins");
        }

        // The capture's own work for one report, without a window: 8 kHz stamps, 4 s of them.
        let start = Timestamp::from_hns(1_000_000_000);
        let (writer, reader) = InputLog::start(start, TimeSpan::from_secs(120));
        let mut capture = InputCapture::new(writer, reader);
        assert_eq!(capture.keep(start, recorded(), true, || Duration::ZERO), None);
        let raw = RawMouse { last_x: 1, last_y: -2, ..RawMouse::default() };
        let reports = 32_000_i64;
        let mut best = i64::MAX;
        for pass in 0..5 {
            let first = pass * reports;
            let timer = QpcClock.now();
            for report in first..first + reports {
                capture.mouse(start + TimeSpan::from_hns(report * 1250), raw);
            }
            best = best.min(QpcClock.now().since(timer).as_hns());
        }
        let per_report = best * 100 / reports;
        println!("the capture's own work: {per_report} ns per report (best of 5 passes)");
    }
}
