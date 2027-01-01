//! The app's exports: the queue of preset exports, its card at the window's lower right on every
//! page, the Explorer window at a batch's end, the close question, and the editor's "Save with
//! overlay".
//!
//! # Asking
//! [`ask`] takes the clips or kept parts the user asked to export ([`ExportAsk`]) as one batch.
//! Each is resolved at once: the preset's values of that moment (a later edit in the settings
//! changes no export that waits), the Exports folder, the clip's title for the card and, where the
//! preset burns the overlay in, that overlay and the clip's films, as far as it shows any; what add-ons
//! draw and the films' files are taken when the export starts ([`layers`]). An ask whose preset is gone
//! fails on the card with the way to the presets.
//!
//! # Parts
//! - [`queue`]: the queue as a state machine without a process, a clock or a window.
//! - [`worker`]: the worker process and its supervisor, behind a trait the tests fake.
//! - [`words`]: the card's words for each state, and a failure's sentence and ways out.
//! - [`acts`]: what the card's buttons do.
//! - [`entries`]: the clip menu's and the editor's Export picks as asks.
//! - [`close`]: the question when the window closes while exports run or wait.
//! - [`layers`]: what add-ons draw over the clip, gathered for the worker.
//! - [`overlay`]: "Save with overlay", which runs through the same worker program and is not a
//!   job of the queue.
//! - `platform`: which program is in front.
//!
//! # Each pass
//! [`every_pass`] runs in every pass's logic, also while the window is minimized: it says which game
//! is in front, takes what the workers told and carries out what the queue asks for. It reads
//! the foreground only while exports run or wait, or a batch's Explorer window waits, and asks
//! for the next pass itself then ([`LOOK`], [`LOOK_WAITING`]); an idle queue costs nothing.
//!
//! # A game in front
//! A game is in front when the window in front belongs to a process the recorder's status
//! lists as a running game (its `running` list with their process ids; no recorder means no
//! game). The status does not say which window is in front, so the app asks Windows
//! (`platform`). While one is, no export starts, the running one waits and no Explorer window
//! opens; in the background of a game exports run, at the worker's low priority.
//!
//! # The card
//! [`Exports::show_with`] draws it at the lower right of the room the page leaves for toasts
//! (UL-14), and the toasts in the room above it, each with what add-ons have at it
//! ([`super::host::saved`]). What the user took on it is carried out after the page drew ([`run`]).
//!
//! The re-encodes' card (`super::recodes`) stands above the export card, drawn here so both stand
//! in the same corner on every page, and above it those of the uploads and the downloads
//! (`super::addons::transfers`).
//!
//! [`LOOK`] and [`LOOK_WAITING`] are our own numbers.

mod acts;
mod close;
pub mod entries;
pub(super) mod layers;
pub mod overlay;
mod platform;
mod queue;
#[cfg(test)]
mod walkthrough;
mod words;
pub(super) mod worker;

use std::io;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_i18n::t;
use bsp_ipc::{SoundAsk, VideoAsk};
use bsp_model::clip::Trim;
use bsp_model::settings::{PresetId, Settings};
use bsp_model::time::Clock;
use bsp_store::library::ClipEntry;
use egui::{Context, Rect, Ui};
use ui_library::Library;
use ui_theme::theme::tokens;
use ui_theme::toasts::Toasts;
use ui_widgets::feedback::job_card::{self, Act};
use ui_widgets::feedback::toast;

use self::close::Close;
pub(super) use self::queue::Word;
use self::queue::{Effect, Event, JobId, Make, Order, Queue, Told};
use self::worker::{Processes, Tell, Worker, Workers};
use super::App;
use super::addons::transfers::{self, batch::Way};
use super::host::saved::Notes;
use super::link::Status;

/// Seconds between two looks at the foreground while an export runs (module doc). The worker's
/// own progress wakes the window more often than this.
const LOOK: f32 = 0.5;
/// Seconds between two looks while everything waits for the game in front to leave.
const LOOK_WAITING: f32 = 1.0;

/// One clip, or one kept part of a clip, the user asked to export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportAsk {
    /// The clip's video.
    pub source: PathBuf,
    /// What the export's file name starts with: the clip's file stem.
    pub stem: String,
    /// The kept part; `None` is everything the file presents.
    pub range: Option<Trim>,
    pub preset: PresetId,
    /// The sound as the place it was asked from plays or keeps it.
    pub sound: SoundAsk,
}

/// Opens one Explorer window on a folder with these files selected.
pub type Reveal = dyn Fn(&Path, &[PathBuf]) -> io::Result<()>;

/// What reaches outside the app for the queue; a walkthrough replaces both.
pub struct Shell {
    /// The process id of the window in front.
    pub foreground: Box<dyn Fn() -> Option<u32>>,
    pub reveal: Box<Reveal>,
}

/// The queue with its worker and its card (module doc).
pub struct Exports {
    queue: Queue,
    workers: Box<dyn Workers>,
    /// The worker of the running export, until it is gone.
    worker: Option<(JobId, Box<dyn Worker>)>,
    gatherer: layers::Gatherer,
    tell: Sender<(JobId, Told)>,
    told: Receiver<(JobId, Told)>,
    pub(super) shell: Shell,
    clock: Arc<dyn Clock>,
    /// Wakes the window when a worker told something.
    ctx: Context,
    /// What the user took on the card this frame.
    took: Option<Act>,
    /// A note about a saved clip stood in the last frame.
    has_note: bool,
    close: Close,
    /// The re-encodes' card this pass (`super::recodes`), and what the user took on it.
    pub(super) recode_card: Option<super::recodes::words::Standing>,
    pub(super) recode_took: Option<Act>,
    /// The cards of the uploads and the downloads this pass (`super::addons::transfers`), and what
    /// the user took on one.
    pub(super) transfer_cards: [Option<(Way, transfers::words::Standing)>; 2],
    transfer_took: Option<(Way, Act)>,
    /// The add-ons' jobs, on the card above them (`super::host::jobs`).
    pub(super) addon_jobs: super::host::jobs::Jobs,
}

impl Exports {
    /// An empty queue; every export's thread asks for the layers of add-ons through `layers`, which come
    /// in a file in `dir`.
    pub fn new(ctx: &Context, clock: &Arc<dyn Clock>, dir: &Path, layers: layers::Layers) -> Self {
        let (tell, told) = mpsc::channel();
        layers.wake_with(ctx);
        Self {
            queue: Queue::default(),
            workers: Box::new(Processes::new(dir.to_path_buf(), layers.clone())),
            worker: None,
            gatherer: layers::Gatherer::new(layers),
            tell,
            told,
            shell: Shell {
                foreground: Box::new(platform::foreground_pid),
                reveal: Box::new(ui_base::platform::show_selected),
            },
            clock: Arc::clone(clock),
            ctx: ctx.clone(),
            took: None,
            has_note: false,
            close: Close::default(),
            recode_card: None,
            recode_took: None,
            transfer_cards: [None, None],
            transfer_took: None,
            addon_jobs: super::host::jobs::Jobs::default(),
        }
    }

    /// The host waits no longer for the layers it asked for with the number `ask`.
    pub(super) fn stop_drawing(&mut self, ask: u64) {
        self.gatherer.stop(ask);
    }

    /// The host is gone: what is drawn for it is cancelled, and an X the user pressed on a job of
    /// its add-ons says nothing to the next one.
    pub(super) fn forget_host(&mut self) {
        self.gatherer.forget_host();
        self.addon_jobs = super::host::jobs::Jobs::default();
    }

    /// Waits until what the host asked for is drawn; the next pass takes it.
    #[cfg(test)]
    pub(super) fn wait_for_drawing(&mut self) {
        self.gatherer.wait_for_drawing();
    }

    /// The clips whose layers were asked for so far.
    #[cfg(test)]
    pub(super) const fn layers_taken(&self) -> usize {
        self.gatherer.taken
    }

    /// How a thread asks for the layers of add-ons.
    #[cfg(test)]
    pub(super) fn layers(&self) -> layers::Layers {
        self.gatherer.layers.clone()
    }

    /// Draws the card at the lower right of `free`, the room the page leaves for toasts, and
    /// `toasts` above it, as `notes` draws them.
    pub fn show_with(
        &mut self,
        ui: &Ui,
        (toasts, mut notes): (&mut Toasts, Notes<'_>),
        free: Rect,
    ) {
        let above = self.show(ui.ctx(), free);
        toast::show(ui, toasts, above, &mut notes);
        let has_note = toasts.standing().any(|toast| toast.clip().is_some());
        if std::mem::replace(&mut self.has_note, has_note) && !has_note {
            notes.left();
        }
    }

    /// Draws the card at the lower right of `free`, the others above it (module doc, The card); the
    /// room above them.
    fn show(&mut self, ctx: &Context, free: Rect) -> Rect {
        let mut free = free;
        if let Some(card) = words::card(&self.queue) {
            let shown = card.show(ctx, free);
            self.took = self.took.or(shown.act);
            free = above(free, shown.rect);
        }
        if let Some(standing) = &self.recode_card {
            let lines = super::recodes::words::card(standing);
            let shown = job_card::show_lines(ctx, t!("recode.name"), &lines, free);
            self.recode_took = self.recode_took.or(shown.act);
            free = above(free, shown.rect);
        }
        for (way, standing) in self.transfer_cards.iter().flatten() {
            let lines = transfers::words::card(standing);
            let shown = job_card::show_lines(ctx, transfers::words::name(*way), &lines, free);
            self.transfer_took = self.transfer_took.or_else(|| Some((*way, shown.act?)));
            free = above(free, shown.rect);
        }
        if let Some(card) = self.addon_jobs.show(ctx, free) {
            free = above(free, card);
        }
        free
    }

    /// Names the queue's clips again, in the language in use now.
    pub fn retitle(&mut self, library: &Library) {
        self.queue.retitle(|video| {
            let mut entries = library.entries().iter();
            let entry = entries.find(|entry| entry.video_path == video)?;
            Some(ui_library::logic::words::title(&entry.sidecar))
        });
    }

    fn start(&mut self, id: JobId, order: Order) {
        let (tell, ctx) = (self.tell.clone(), self.ctx.clone());
        let tell: Tell = Arc::new(move |told| {
            // The queue is gone with the app.
            if tell.send((id, told)).is_ok() {
                ctx.request_repaint();
            }
        });
        self.worker = Some((id, self.workers.start(order, tell)));
    }
}

/// The room of `free` above a card drawn at `card`.
fn above(free: Rect, card: Rect) -> Rect {
    if card.is_negative() {
        return free;
    }
    // The toasts keep their own distance to the room's edge: the rest is the gap.
    free.with_max_y(card.top() + tokens::SPACE_L - tokens::SPACE_S)
}

/// The name of the game in front, while a game runs whose process owns the window in front
/// (module doc, A game in front).
pub(super) fn game_in_front(app: &App) -> Option<String> {
    let foreground = (app.exports.shell.foreground)();
    in_front(app.link.status(), foreground).map(|id| app.words.games.name_of(id).to_owned())
}

/// Adds `asks` to the queue as one batch (module doc, Asking).
pub fn ask(app: &mut App, asks: Vec<ExportAsk>) {
    let settings = app.settings.settings();
    let folder = settings.export.exports_folder(app.sources.paths.clips_dir());
    let orders = asks.into_iter().map(|ask| order(ask, settings, &app.library, &folder));
    let orders = orders.collect();
    feed(app, Event::Add(orders));
}

fn entry_of<'a>(library: &'a Library, source: &Path) -> Option<&'a ClipEntry> {
    library.entries().iter().map(AsRef::as_ref).find(|entry| entry.video_path == source)
}

/// `ask` resolved against the settings and the library (module doc, Asking).
fn order(ask: ExportAsk, settings: &Settings, library: &Library, folder: &Path) -> Order {
    let entry = entry_of(library, &ask.source);
    let preset = settings.export.presets.iter().find(|preset| preset.id == ask.preset);
    let burnt = entry.filter(|_| preset.is_some_and(|preset| preset.overlay));
    let over = burnt.map(|entry| layers::ForClip::of(entry, ask.range, &settings.overlay));
    let make = preset.map(|preset| Make {
        video: VideoAsk::Preset {
            codec: preset.codec,
            limit: preset.limit,
            picture: preset.picture,
            frame_rate: preset.frame_rate,
        },
        sound: ask.sound,
        over: over.filter(layers::ForClip::has_any),
    });
    let whole = entry.map(|entry| entry.sidecar.duration);
    Order {
        clip: entry.map_or_else(
            || ask.stem.clone(),
            |entry| ui_library::logic::words::title(&entry.sidecar),
        ),
        source: ask.source,
        stem: ask.stem,
        folder: folder.to_path_buf(),
        length: ask.range.map(|range| range.end - range.start).or(whole),
        range: ask.range,
        preset_name: preset.map_or_default(|preset| preset.label().to_owned()),
        preset: ask.preset,
        make,
    }
}

/// The game in front among the running games of `status`: the one whose process owns the
/// window in front (module doc, A game in front).
fn in_front(status: Option<&Status>, foreground: Option<u32>) -> Option<&bsp_model::game::GameId> {
    let pid = foreground?;
    status?.running.iter().find(|run| run.pid == pid).map(|run| &run.game)
}

/// One step of the queue for `event`, and what it asks for.
fn feed(app: &mut App, event: Event) {
    let now = app.exports.clock.now();
    for effect in app.exports.queue.step(now, event) {
        match effect {
            Effect::Start(id, order) => app.exports.start(id, *order),
            Effect::Say(word) => {
                if let Some((_, worker)) = &app.exports.worker {
                    worker.say(word);
                }
            }
            Effect::Reveal(files) => {
                if app.settings.settings().export.reveal {
                    acts::reveal(app, &files);
                }
            }
        }
    }
}

/// Once per pass, in its logic, also minimized (module doc, Each pass); whether the close
/// question took a close of the window back, which the stage's own hold then does not see
/// (`close`).
pub fn every_pass(app: &mut App, ctx: &Context) -> bool {
    tick(app, ctx);
    layers::follow(app, ctx);
    close::hold(app, ctx)
}

/// What a pass takes in: the game in front and what the workers told.
fn tick(app: &mut App, ctx: &Context) {
    if is_watching(&app.exports.queue) {
        let foreground = (app.exports.shell.foreground)();
        let game = in_front(app.link.status(), foreground).map(|id| app.words.games.name_of(id));
        let changed = (game != app.exports.queue.front()).then(|| game.map(str::to_owned));
        if let Some(game) = changed {
            feed(app, Event::Front(game));
        }
    }
    while let Ok((id, told)) = app.exports.told.try_recv() {
        if told == Told::Gone && app.exports.worker.as_ref().is_some_and(|(of, _)| *of == id) {
            app.exports.worker = None;
        }
        let has_ended = told == Told::Gone;
        feed(app, Event::Told(id, told));
        if has_ended && app.exports.worker.is_none() {
            app.exports.workers.rest();
        }
    }
    let queue = &app.exports.queue;
    if is_watching(queue) {
        let runs = queue.pending() > 0 && queue.front().is_none();
        ctx.request_repaint_after_secs(if runs { LOOK } else { LOOK_WAITING });
    }
}

/// Whether the queue needs to know which game is in front.
fn is_watching(queue: &Queue) -> bool {
    queue.pending() > 0 || queue.reveal_waits()
}

/// After the page drew: the close question while it stands, and what the user took on the card;
/// `window` is the window's `HWND`, the clipboard's owner for Copy file.
pub fn run(app: &mut App, (ctx, window): (&Context, Option<NonZeroIsize>)) {
    close::show(app, ctx);
    if let Some(act) = app.exports.took.take() {
        acts::carry_out(app, (ctx, window), act);
    }
    if let Some(act) = app.exports.recode_took.take() {
        super::recodes::on_act(app, act);
    }
    if let Some(took) = app.exports.transfer_took.take() {
        transfers::on_act(app, ctx, took);
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::control::RunningGame;
    use bsp_model::game::GameId;
    use bsp_model::stats::RecorderState;
    use bsp_model::time::TimeSpan;

    use super::in_front;
    use crate::app::link::Status;

    #[test]
    fn a_game_is_in_front_only_while_its_process_owns_the_window_in_front() {
        let run = |game: &str, pid| RunningGame {
            game: GameId::new(game),
            pid,
            buffering: true,
            parked: false,
        };
        let status = Status {
            state: RecorderState::Buffering { game: GameId::new("thefinals") },
            buffer: TimeSpan::from_secs(90),
            health: Vec::new(),
            version: String::new(),
            running: vec![run("thefinals", 40), run("cs2", 41)],
            switched_off: None,
        };
        let front = |pid| in_front(Some(&status), pid).map(GameId::as_str);
        assert_eq!(front(Some(41)), Some("cs2"), "the game in front, not the one that records");
        assert_eq!(front(Some(7)), None, "a browser in front: the games run in the background");
        assert_eq!(front(None), None, "no window in front");
        assert_eq!(in_front(None, Some(40)), None, "no recorder means no game");
    }
}
