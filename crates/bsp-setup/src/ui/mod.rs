//! The setup's window, one small page at a time on the app's theme and widgets:
//!
//! - **First run**: the install folder and the add-ons in the groups of the app's Add-ons page, a
//!   switch for each group and each add-on, all of them on, Install.
//! - **Maintenance** (an install was found): its folder and version, and the add-ons an update ends
//!   with (`crate::plan::usual`) switched on; Apply places the switched-on ones, removes the
//!   switched-off ones and updates the base to this setup's version; Uninstall asks first.
//! - **A storage that goes off** asks when clips are nowhere else (`leaving`). They are
//!   counted as soon as the payload is read; Apply waits for that once a storage goes off.
//! - **Working**: what happens in words and a bar; **Done**: Start Backspin; **Failed**: the
//!   reason, Back.
//!
//! The page is [`Setup`], plain state with a `show` over an `egui::Ui`; the work runs on a worker
//! thread behind [`Runner`], which wakes the window once per message. The walkthrough runs the
//! work inline on a fake runner (`tests`).

mod leaving;
mod view;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use bsp_i18n::t;
use bsp_store::packages::groups::Group;
use egui::Context;

use crate::install::{Progress, Request};
use crate::payload::{AddonPackage, Contents};
use crate::plan;
use crate::session::Existing;

use leaving::Leaving;
pub use leaving::only_there;

/// What the window learns before it shows a page.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub contents: Contents,
    pub existing: Option<Existing>,
    /// Where a first install goes unless the user changes it.
    pub default_dir: PathBuf,
}

/// The work behind the buttons.
pub trait Runner: Send + Sync + 'static {
    /// Reads the payload and finds the existing install.
    fn load(&self) -> Result<Loaded, Unread>;
    /// How many clips are only at a storage, by its add-on ([`only_there`]).
    fn only_there(&self) -> BTreeMap<String, u32>;
    fn install(&self, request: &Request, progress: &mut dyn FnMut(Progress)) -> io::Result<()>;
    fn uninstall(&self, dir: &Path) -> io::Result<()>;
    /// Starts the installed app.
    fn start_app(&self, dir: &Path) -> io::Result<()>;
}

/// What a start of the setup could not read.
#[derive(Debug)]
pub enum Unread {
    /// Its own payload.
    Setup(io::Error),
    /// The Backspin that is installed.
    Installed(io::Error),
}

/// What the worker reports.
enum Message {
    Loaded(Result<Loaded, Unread>),
    Counted(BTreeMap<String, u32>),
    Progress(Progress),
    Finished(io::Result<()>),
}

/// The operation running or done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Install,
    Change,
    Uninstall,
}

/// The page shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Loading,
    /// The payload could not be read.
    Broken,
    /// The Backspin that is installed could not be read, and why.
    Unread(String),
    Choose,
    ConfirmUninstall,
    Working(Work, Progress),
    Done(Work),
    Failed(Work, String),
}

/// One add-on's row: the package and whether it is switched on.
#[derive(Clone, Debug)]
pub struct Row {
    pub package: AddonPackage,
    pub is_on: bool,
}

/// The window's state.
pub struct Setup {
    runner: Arc<dyn Runner>,
    page: Page,
    loaded: Option<Loaded>,
    dir_text: String,
    /// The add-ons, by their groups and names.
    rows: Vec<Row>,
    leaving: Leaving,
    /// The start asked for the uninstall question (Apps & Features' Uninstall).
    asked_uninstall: bool,
    /// Runs the work on the calling thread (the walkthrough).
    is_inline: bool,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    /// The window to wake when a message arrives.
    ctx: Option<Context>,
    /// The window should close.
    pub wants_close: bool,
}

impl Setup {
    /// The window's state in `ctx`; the payload is read at once on a worker.
    pub fn new(runner: Arc<dyn Runner>, asked_uninstall: bool, ctx: &Context) -> Self {
        Self::with(runner, asked_uninstall, Some(ctx.clone()))
    }

    /// `ctx` `None` runs the work inline on the calling thread (the walkthrough).
    fn with(runner: Arc<dyn Runner>, asked_uninstall: bool, ctx: Option<Context>) -> Self {
        let is_inline = ctx.is_none();
        let (sender, receiver) = channel();
        let setup = Self {
            runner,
            page: Page::Loading,
            loaded: None,
            dir_text: String::new(),
            rows: Vec::new(),
            leaving: Leaving::default(),
            asked_uninstall,
            is_inline,
            sender,
            receiver,
            ctx,
            wants_close: false,
        };
        setup.spawn(|runner, sender, ctx| {
            let _window_gone = sender.send(Message::Loaded(runner.load()));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        setup
    }

    pub const fn page(&self) -> &Page {
        &self.page
    }

    /// Runs `job` on a worker (or inline), waking the window after each message.
    fn spawn(
        &self,
        job: impl FnOnce(&dyn Runner, &Sender<Message>, Option<&Context>) + Send + 'static,
    ) {
        let runner = Arc::clone(&self.runner);
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        if self.is_inline {
            job(runner.as_ref(), &sender, ctx.as_ref());
            return;
        }
        std::thread::spawn(move || job(runner.as_ref(), &sender, ctx.as_ref()));
    }

    /// Takes the worker's messages; called at the start of each pass.
    fn receive(&mut self) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Loaded(Ok(loaded)) => self.take_loaded(loaded),
                Message::Loaded(Err(Unread::Setup(_))) => self.page = Page::Broken,
                Message::Loaded(Err(Unread::Installed(error))) => {
                    self.page = Page::Unread(t!("broken.unread", error = error.to_string()));
                }
                Message::Counted(counts) => self.leaving.counted(counts),
                Message::Progress(progress) => {
                    if let Page::Working(work, _) = self.page {
                        self.page = Page::Working(work, progress);
                    }
                }
                Message::Finished(result) => {
                    let Page::Working(work, _) = self.page else { continue };
                    self.page = match result {
                        Ok(()) => Page::Done(work),
                        Err(error) => Page::Failed(work, error.to_string()),
                    };
                    self.refresh_existing();
                }
            }
        }
    }

    fn take_loaded(&mut self, loaded: Loaded) {
        let dir = loaded.existing.as_ref().map_or(&loaded.default_dir, |existing| &existing.dir);
        self.dir_text = dir.display().to_string();
        let existing = loaded.existing.as_ref();
        let (installed, offered) =
            (existing.map(|own| &own.addons), existing.and_then(|own| own.offered.as_ref()));
        let on = plan::usual(&loaded.contents, installed, offered);
        let packages = loaded.contents.addons.values().cloned();
        self.rows = packages.map(|own| Row { is_on: on.contains(&own.id), package: own }).collect();
        self.rows.sort_by_key(|row| (row.package.group, row.package.name.to_lowercase()));
        self.spawn(|runner, sender, ctx| {
            let _window_gone = sender.send(Message::Counted(runner.only_there()));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        let is_installed = loaded.existing.is_some();
        self.loaded = Some(loaded);
        self.page = if self.asked_uninstall && is_installed {
            Page::ConfirmUninstall
        } else {
            Page::Choose
        };
    }

    /// After a change the install on disk is what the next page shows.
    fn refresh_existing(&mut self) {
        let Some(loaded) = &mut self.loaded else { return };
        match self.page {
            Page::Done(Work::Uninstall) => loaded.existing = None,
            Page::Done(_) => {
                let addons = wanted(&self.rows, loaded);
                let version = Some(env!("CARGO_PKG_VERSION").to_owned());
                let offered = Some(loaded.contents.addons.keys().cloned().collect());
                let dir = PathBuf::from(self.dir_text.trim());
                loaded.existing = Some(Existing { dir, version, addons, offered });
            }
            _ => {}
        }
    }

    /// The existing install, if any.
    fn existing(&self) -> Option<&Existing> {
        self.loaded.as_ref()?.existing.as_ref()
    }

    /// Switches the add-ons in `rows` on or off.
    fn switch(&mut self, rows: Range<usize>, is_on: bool) {
        for row in self.rows.get_mut(rows).into_iter().flatten().filter(|row| row.is_on != is_on) {
            row.is_on = is_on;
            if row.package.group == Group::Storages {
                self.leaving.goes(&row.package.id, !is_on);
            }
        }
    }

    /// The user's word to the question that stands: whether the storage goes.
    fn answer(&mut self, goes: bool) {
        let id = self.leaving.answered();
        if let Some(row) = self.rows.iter_mut().find(|row| Some(&row.package.id) == id.as_ref()) {
            row.is_on = !goes;
        }
    }

    /// Starts the install or the change the page shows.
    fn start_install(&mut self) {
        let work = if self.existing().is_some() { Work::Change } else { Work::Install };
        let Some(loaded) = &self.loaded else { return };
        let addons = wanted(&self.rows, loaded);
        let request = Request { dir: PathBuf::from(self.dir_text.trim()), addons };
        self.page = Page::Working(work, Progress::Stopping);
        self.spawn(move |runner, sender, ctx| {
            let wake = |ctx: Option<&Context>| ctx.inspect(|ctx| ctx.request_repaint()).map(drop);
            let result = runner.install(&request, &mut |progress| {
                let _window_gone = sender.send(Message::Progress(progress));
                wake(ctx);
            });
            let _window_gone = sender.send(Message::Finished(result));
            wake(ctx);
        });
    }

    fn start_uninstall(&mut self) {
        let Some(dir) = self.existing().map(|existing| existing.dir.clone()) else { return };
        self.page = Page::Working(Work::Uninstall, Progress::Stopping);
        self.spawn(move |runner, sender, ctx| {
            let result = runner.uninstall(&dir);
            let _window_gone = sender.send(Message::Finished(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    fn start_app(&mut self) {
        let dir = PathBuf::from(self.dir_text.trim());
        match self.runner.start_app(&dir) {
            Ok(()) => self.wants_close = true,
            Err(error) => {
                self.page = Page::Failed(
                    Work::Install,
                    t!("failed.not_started", error = error.to_string()),
                );
            }
        }
    }
}

/// The add-ons that are there after a run: those switched on in `rows`, and the installed ones this
/// setup does not carry, about which nobody was asked.
fn wanted(rows: &[Row], loaded: &Loaded) -> BTreeSet<String> {
    let installed = loaded.existing.iter().flat_map(|own| &own.addons);
    let others = installed.filter(|id| !loaded.contents.addons.contains_key(*id));
    let on = rows.iter().filter(|row| row.is_on).map(|row| &row.package.id);
    on.chain(others).cloned().collect()
}

/// The eframe app around [`Setup`].
struct Window {
    setup: Setup,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        view::show(&mut self.setup, ui);
        if self.setup.wants_close {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// The window icon; the PNG is compiled in, so a decode failure is a build mistake.
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon/backspin-64.png");

/// Opens the window on `runner`, with the focus or without, and runs it until it closes.
pub fn run(runner: Arc<dyn Runner>, asked_uninstall: bool, has_focus: bool) -> Result<(), String> {
    let icon =
        eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG).map_err(|error| error.to_string())?;
    let viewport = egui::ViewportBuilder::default()
        .with_title("Backspin Setup")
        .with_icon(icon)
        .with_inner_size(view::SIZE)
        .with_min_inner_size(view::SIZE)
        .with_resizable(false)
        .with_active(has_focus);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "Backspin Setup",
        options,
        Box::new(move |cc| {
            ui_theme::theme::install(&cc.egui_ctx, bsp_model::settings::Theme::System, false);
            ui_widgets::install(&cc.egui_ctx);
            Ok(Box::new(Window { setup: Setup::new(runner, asked_uninstall, &cc.egui_ctx) }))
        }),
    )
    .map_err(|error| error.to_string())
}
