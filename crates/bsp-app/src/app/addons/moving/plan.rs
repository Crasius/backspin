//! The window for the next move ([`Window`]): what it shows ([`shown`], plain data that
//! `super::super::ui::moving` draws) and what the user asks of it ([`run`]).
//!
//! - **The clips** are those the first place as it is set up now has a checked copy of ([`Facts::moves`]),
//!   oldest first, counted once per choice, per place and per change of the library ([`Load`]). Those that are where they go
//!   already count as done at once, and only the others need room. Before a copy is deleted the other
//!   storage gets a new one of its own, so then each of them needs it.
//! - **The room** comes from the place's own word or from the drive (`super::ground`), asked when
//!   the window opens, when the choice changes, and when the app gets the focus back: the user may
//!   have made room meanwhile. The clips' own drive keeps [`RESERVE`] free. A place that says nothing
//!   about its room refuses by itself.
//! - **One line** says what stands in the way, with the button that solves it where there is one;
//!   without an obstacle it says how many clips are there already, or that every copy is checked.
//! - **The space limits** of Storage are no obstacle: clips that come back are marked as brought
//!   back (`super`, To this PC), and no limit takes those.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use bsp_i18n::t;
use bsp_ipc::storage::message::status::Activity;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use bsp_store::library::clip_move::order::{Goes, Out};
use bsp_store::library::clip_move::step::{At, Facts};
use egui::Context;
use ui_base::platform::PickedFolder;
use ui_settings::{Place as Storage, Standing};
use ui_theme::theme::icons::{self, Icon};

use super::super::Standing as Stands;
use super::super::link::LinkState;
use super::super::ui::places::{self, places, size};
use super::gate::{self, free_in, name_of};
use super::ground::{Asks, Ground, Reading, Refused};
use super::{order, view};
use crate::app::App;
use crate::app::actions::navigate;
use crate::app::nav::{Move, Page};

/// What stays free on this PC's drive (our own, as the move has it): the recorder writes there.
const RESERVE: u64 = 1_000_000_000;

/// The window while it is open.
pub struct Window {
    from: AddonId,
    /// `None` for a folder the user has not picked yet.
    to: Option<Goes>,
    /// The folder the user picked last, also while another goal is chosen.
    folder: Option<PathBuf>,
    delete: bool,
    /// The question before a move that deletes stands; whether it is new.
    asking: Option<bool>,
    picking: Option<Receiver<PickedFolder>>,
    load: Load,
    counted: Option<Counted>,
    this_pc: Reading,
    in_folder: Reading,
    is_focused: bool,
}

#[cfg(test)]
impl Window {
    /// Has the window count `clips` of `bytes` in all, as a library that large would, and lead to
    /// `folder` without a look at the disk.
    pub fn weigh(&mut self, (clips, bytes): (u128, u64), folder: Option<PathBuf>) {
        if let Some(folder) = folder {
            self.to = Some(Goes::Out(Out::Folder(folder)));
        }
        if let Some(counted) = &mut self.counted {
            counted.to.clone_from(&self.to);
        }
        let each = bytes / u64::try_from(clips.max(1)).unwrap_or(1);
        self.load.clips = (0..clips).map(|own| (ClipId::from_u128(own), each)).collect();
        (self.load.bytes, self.load.new_bytes, self.load.there) = (bytes, bytes, 0);
    }

    pub fn is_asking_disk(&self) -> bool {
        self.this_pc.is_coming() || self.in_folder.is_coming()
    }
}

/// What a [`Load`] was counted for: the choice, where the two storages lead now and the library's revision.
#[derive(PartialEq, Eq)]
struct Counted {
    from: AddonId,
    to: Option<Goes>,
    delete: bool,
    targets: [Option<String>; 2],
    revision: u64,
}

/// The clips a move takes.
#[derive(Default)]
struct Load {
    /// Each with its bytes.
    clips: Vec<(ClipId, u64)>,
    bytes: u64,
    /// The clips that are recorded where they go.
    there: usize,
    /// The bytes that are not there.
    new_bytes: u64,
    /// The clips that are nowhere else in Backspin than in the first place.
    alone: usize,
}

/// What the user asked of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    From(AddonId),
    To(Goes),
    /// The folder picked before, else the picker.
    Folder,
    PickFolder,
    /// The place is off or not set up: show where the user changes that.
    SetUp(AddonId),
    Delete(bool),
    Start,
    Yes,
    No,
    Close,
    StartAgain(AddonId),
    ShowMove,
}

/// What the window shows.
pub struct Shown {
    pub title: String,
    /// The first place: its icon, its name and how much is there.
    pub from: (Icon, String, String),
    /// The places the user can take instead, this one among them.
    pub sources: Vec<(AddonId, String)>,
    pub tiles: Vec<Tile>,
    pub target: Target,
    pub copies: String,
    pub is_delete: bool,
    pub said: Said,
    /// The main button.
    pub starts: String,
    pub can_start: bool,
    /// The question before a move that deletes, its title first, and whether it is new.
    pub question: Option<(Vec<String>, bool)>,
}

pub struct Tile {
    pub icon: Icon,
    pub name: String,
    pub line: String,
    pub is_picked: bool,
    pub asks: Asked,
}

/// The place the picked tile leads to: a path for this PC and a folder, and how it stands.
pub struct Target {
    pub icon: Icon,
    pub name: String,
    pub line: String,
    /// The button that picks the folder: its label and its accessible name.
    pub button: Option<(&'static str, &'static str)>,
}

/// The one line under the choice.
pub struct Said {
    pub words: String,
    pub is_warning: bool,
    /// The label of its button, its accessible name and what it asks.
    pub fix: Option<(&'static str, String, Asked)>,
}

impl Said {
    fn note(words: impl Into<String>) -> Self {
        Self { words: words.into(), is_warning: false, fix: None }
    }

    fn warning(words: impl Into<String>, fix: Option<(&'static str, Asked)>) -> Self {
        let fix = fix.map(|(label, asked)| (label, label.to_owned(), asked));
        Self { words: words.into(), is_warning: true, fix }
    }
}

/// Opens the window for the clips of `from`.
pub fn open(app: &mut App, from: AddonId) {
    app.moves.window = Some(Window {
        from,
        to: Some(Goes::THIS_PC),
        folder: None,
        delete: false,
        asking: None,
        picking: None,
        load: Load::default(),
        counted: None,
        this_pc: Reading::default(),
        in_folder: Reading::default(),
        is_focused: true,
    });
}

/// Once a pass while the window is open: the picker's answer, the count and the room (module doc).
pub fn follow(app: &mut App, ctx: &Context) {
    let Some(mut window) = app.moves.window.take() else { return };
    take_folder(app, ctx, &mut window);
    let target = |id: &AddonId| app.addons.status(id.as_str())?.target;
    let now = Counted {
        from: window.from.clone(),
        to: window.to.clone(),
        delete: window.delete,
        targets: [target(&window.from), window.to.as_ref().and_then(Goes::place).and_then(target)],
        revision: app.addons_kept.storage.revision(),
    };
    let is_new = window.counted.as_ref() != Some(&now) && !app.library.is_loading();
    if is_new {
        window.load = load(app, &now);
        window.counted = Some(now);
    }
    let is_focused = ctx.input(|input| input.focused);
    let came_back = !std::mem::replace(&mut window.is_focused, is_focused) && is_focused;
    if is_new || came_back {
        ask_ground(app, ctx, &mut window, came_back);
    }
    app.moves.window = Some(window);
}

fn take_folder(app: &mut App, ctx: &Context, window: &mut Window) {
    let Some(picking) = &window.picking else { return };
    let picked = match picking.try_recv() {
        Ok(picked) => picked,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => PickedFolder::Cancelled,
    };
    window.picking = None;
    let now = ctx.input(|input| input.time);
    match picked {
        // A move is written down as text.
        PickedFolder::Chosen(folder) if folder.to_str().is_none() => {
            app.toasts.warning(now, t!("moves.folder_unreadable"), None);
        }
        PickedFolder::Chosen(folder) => {
            window.folder = Some(folder.clone());
            window.to = Some(Goes::Out(Out::Folder(folder)));
        }
        PickedFolder::Cancelled => {}
        PickedFolder::Failed(error) => {
            app.toasts.warning(now, t!("moves.no_picker", error = error), None);
        }
    }
}

fn ask_ground(app: &App, ctx: &Context, window: &mut Window, keeps: bool) {
    let paths = &app.sources.paths;
    let library = [paths.clips_dir().to_path_buf(), paths.fallback_clips_dir()];
    let free = app.moves.free;
    let at = library[0].clone();
    window.this_pc.ask(ctx, Asks { at, clips: None, library: library.clone(), free }, true);
    if let Some(folder) = window.to.as_ref().and_then(Goes::folder) {
        let taken: HashSet<ClipId> = window.load.clips.iter().map(|(clip, _)| *clip).collect();
        let entries = app.library.entries().iter().filter(|entry| taken.contains(&entry.id));
        let clips = Some(entries.map(Arc::clone).collect());
        window.in_folder.ask(ctx, Asks { at: folder.to_owned(), clips, library, free }, keeps);
    }
}

fn load(app: &App, asked: &Counted) -> Load {
    let [x, y] = &asked.targets;
    let from = At { addon: &asked.from, target: x.as_deref() };
    let to = asked.to.as_ref().and_then(Goes::place);
    let to = to.map(|addon| At { addon, target: y.as_deref() });
    let mut load = Load::default();
    let mut clips = Vec::new();
    for entry in app.library.entries() {
        let is_here = app.library.is_here(entry.id);
        let facts = Facts::of(entry, is_here, (from, to));
        if !facts.moves() {
            continue;
        }
        let bytes = entry.size.as_bytes();
        clips.push((entry.sidecar.created, entry.id, bytes));
        load.bytes = load.bytes.saturating_add(bytes);
        let arrived = match &asked.to {
            Some(Goes::Place(_)) => facts.is_in_y() && !asked.delete,
            Some(Goes::Out(Out::ThisPc {})) => is_here,
            Some(Goes::Out(Out::Folder(_))) | None => false,
        };
        if arrived {
            load.there += 1;
        } else {
            load.new_bytes = load.new_bytes.saturating_add(bytes);
        }
        load.alone += usize::from(!is_here && !is_elsewhere(entry, from));
    }
    clips.sort_unstable();
    load.clips = clips.into_iter().map(|(_, id, bytes)| (id, bytes)).collect();
    load
}

fn is_elsewhere(entry: &ClipEntry, from: At<'_>) -> bool {
    entry.sidecar.copies.iter().any(|copy| !from.has(copy) && copy.stands_for_video)
}

/// What the window shows now, if it is open.
pub fn shown(app: &mut App) -> Option<Shown> {
    let mut window = app.moves.window.take()?;
    let grounds = (window.this_pc.said(), window.in_folder.said());
    let shown = show(app, &window, grounds);
    app.moves.window = Some(window);
    Some(shown)
}

type Grounds = (Option<Ground>, Option<Ground>);

fn show(app: &App, window: &Window, (this_pc, in_folder): Grounds) -> Shown {
    let storages = places(app);
    let from_name = name_of(&app.addons, &window.from);
    let count = window.load.clips.len();
    let (said, stops) = said(app, window, (this_pc, in_folder));
    let can_start = count > 0 && !stops;
    let starts = if window.delete {
        t!("moves.starts_move", count = count)
    } else {
        t!("moves.starts_copy", count = count)
    };
    let question = window.asking.filter(|_| can_start);
    let amount = t!("moves.amount", count = count, size = size(window.load.bytes));
    Shown {
        title: t!("moves.window").to_owned(),
        from: (icon(app, &window.from), from_name.clone(), amount),
        sources: sources(app, &storages),
        tiles: tiles(app, window, (&storages, this_pc)),
        target: target(app, window, (this_pc, in_folder)),
        copies: t!("moves.copies", place = &from_name),
        is_delete: window.delete,
        said,
        starts,
        can_start,
        question: question.map(|is_new| (question_lines(app, window), is_new)),
    }
}

fn target(app: &App, window: &Window, (this_pc, in_folder): Grounds) -> Target {
    let free = |ground: Option<Ground>| {
        ground.and_then(|ground| ground.free).map(free_words).unwrap_or_default()
    };
    let icon = window.to.as_ref().map_or(icons::FOLDER_SIMPLE, |to| goes_icon(app, to));
    let (name, line, button) = match &window.to {
        Some(Goes::Place(id)) => (name_of(&app.addons, id), stand(app, id).0, None),
        Some(Goes::Out(Out::ThisPc {})) => {
            (app.sources.paths.clips_dir().display().to_string(), free(this_pc), None)
        }
        Some(Goes::Out(Out::Folder(folder))) => {
            let button = (t!("moves.change"), t!("moves.change_folder"));
            (folder.display().to_string(), free(in_folder), Some(button))
        }
        None => {
            let pick = t!("moves.pick_folder");
            (t!("moves.no_folder_yet").to_owned(), String::new(), Some((pick, pick)))
        }
    };
    Target { icon, name, line, button }
}

fn free_words(free: u64) -> String {
    t!("moves.free", free = size(free))
}

/// The icon of the page of the storage `id`.
fn icon(app: &App, id: &AddonId) -> Icon {
    app.addons.storage(id.as_str()).and_then(|own| own.icon).unwrap_or(icons::CLOUD)
}

/// The icon of the place a move goes to.
pub fn goes_icon(app: &App, to: &Goes) -> Icon {
    match to {
        Goes::Place(id) => icon(app, id),
        Goes::Out(Out::ThisPc {}) => icons::MONITOR,
        Goes::Out(Out::Folder(_)) => icons::FOLDER_SIMPLE,
    }
}

/// The places that are on and hold clips.
fn sources(app: &App, storages: &[Storage]) -> Vec<(AddonId, String)> {
    let holds = |id: &AddonId| app.addons_kept.storage.held(id.as_str()).is_some();
    let is_on = |place: &&Storage| matches!(place.standing, Standing::On(_)) && holds(&place.id);
    storages
        .iter()
        .filter(is_on)
        .map(|place| (place.id.clone(), name_of(&app.addons, &place.id)))
        .collect()
}

/// This PC, a folder, and every other storage place.
fn tiles(app: &App, window: &Window, (storages, pc): (&[Storage], Option<Ground>)) -> Vec<Tile> {
    let free = pc.and_then(|ground| ground.free);
    let is_folder = window.to.as_ref().is_none_or(|to| to.folder().is_some());
    let mut tiles = vec![
        Tile {
            icon: icons::MONITOR,
            name: t!("moves.this_pc").to_owned(),
            line: free.map(free_words).unwrap_or_default(),
            is_picked: window.to == Some(Goes::THIS_PC),
            asks: Asked::To(Goes::THIS_PC),
        },
        Tile {
            icon: icons::FOLDER_SIMPLE,
            name: t!("moves.folder").to_owned(),
            line: t!("moves.folder_line").to_owned(),
            is_picked: is_folder,
            asks: Asked::Folder,
        },
    ];
    let others = storages.iter().filter(|place| place.id != window.from);
    tiles.extend(others.filter_map(|place| {
        let (line, is_set_up) = match place.standing {
            Standing::Missing(_) => return None,
            Standing::Off => (t!("moves.set_up").to_owned(), false),
            Standing::On(_) => stand(app, &place.id),
        };
        let goes = Goes::Place(place.id.clone());
        Some(Tile {
            icon: icon(app, &place.id),
            name: name_of(&app.addons, &place.id),
            line,
            is_picked: window.to.as_ref() == Some(&goes),
            asks: if is_set_up { Asked::To(goes) } else { Asked::SetUp(place.id.clone()) },
        })
    }));
    tiles
}

/// How the place `id`, which is on, stands in a word or two, and whether it is set up.
fn stand(app: &App, id: &AddonId) -> (String, bool) {
    if app.addons.storage(id.as_str()).is_some_and(|own| own.standing == Stands::Unset) {
        return (t!("moves.set_up").to_owned(), false);
    }
    let link = app.addons.link(id.as_str()).map(|link| link.state());
    match link {
        Some(LinkState::Ready) => {}
        Some(LinkState::Connecting) => return (t!("starting").to_owned(), true),
        _ => return (t!("moves.no_answer").to_owned(), true),
    }
    let Some(status) = app.addons.status(id.as_str()) else {
        return (t!("moves.ready").to_owned(), true);
    };
    match status.activity {
        Activity::Off => (t!("moves.set_up").to_owned(), false),
        Activity::Stopped => (t!("moves.no_answer").to_owned(), true),
        _ => (free_in(&status).map_or_else(|| t!("moves.ready").to_owned(), free_words), true),
    }
}

/// The one line (module doc), and whether it stops the move.
fn said(app: &App, window: &Window, grounds: Grounds) -> (Said, bool) {
    let stops = |said: Said| (said, true);
    if app.library.is_loading() {
        return stops(Said::note(t!("moves.reading")));
    }
    if view::is_there(app) {
        let fix = (t!("moves.show"), Asked::ShowMove);
        return stops(Said::warning(t!("moves.another"), Some(fix)));
    }
    if window.load.clips.is_empty() {
        return stops(Said::note(t!("moves.nothing")));
    }
    if let Some(said) = in_the_way(app, window, grounds) {
        return stops(said);
    }
    let there = window.load.there;
    let words = match &window.to {
        Some(Goes::Place(_)) if there > 0 => t!("moves.already_there", count = there),
        Some(Goes::Out(_)) if there > 0 => t!("moves.already_here", count = there),
        _ if window.delete => t!("moves.checked_first").to_owned(),
        _ => t!("moves.is_checked").to_owned(),
    };
    (Said::note(words), window.to.is_none())
}

/// What of the two places keeps the move from starting.
fn in_the_way(app: &App, window: &Window, (this_pc, in_folder): Grounds) -> Option<Said> {
    let mut storages =
        [Some(&window.from), window.to.as_ref().and_then(Goes::place)].into_iter().flatten();
    if let Some(wait) = storages.find_map(|id| gate::place(&app.addons, id)) {
        let gate::Wait { words, fix, is_trouble } = wait;
        let fix = fix.map(|gate::Fix::StartAgain(id)| {
            let name = t!("start_again_name", name = name_of(&app.addons, &id));
            (t!("start_again"), name, Asked::StartAgain(id))
        });
        return Some(Said { words, is_warning: is_trouble, fix });
    }
    let may_delete = app.addons.status(window.from.as_str()).and_then(|status| status.can_delete);
    if window.delete && may_delete == Some(false) {
        let fix = (t!("moves.keep"), Asked::Delete(false));
        return Some(Said::warning(t!("moves.may_not_delete"), Some(fix)));
    }
    match window.to.as_ref()? {
        Goes::Place(id) => place_takes(app, id, &window.load),
        Goes::Out(Out::ThisPc {}) => this_pc_takes(this_pc, &window.load),
        Goes::Out(Out::Folder(_)) => folder_takes(in_folder, &window.load),
    }
}

fn too_little(name: &str, (free, needs): (u64, u64), fix: Option<(&'static str, Asked)>) -> Said {
    let words = t!("moves.too_little", name = name, free = size(free), needs = size(needs));
    Said::warning(words, fix)
}

/// The way out of too little room.
fn pick() -> (&'static str, Asked) {
    (t!("moves.pick_folder"), Asked::PickFolder)
}

fn place_takes(app: &App, id: &AddonId, load: &Load) -> Option<Said> {
    let status = app.addons.status(id.as_str())?;
    let name = name_of(&app.addons, id);
    if let Some(words) = gate::trouble(&name, &status) {
        return Some(Said::warning(words, Some((t!("moves.open"), Asked::SetUp(id.clone())))));
    }
    let free = free_in(&status)?;
    (free < load.new_bytes).then(|| too_little(&name, (free, load.new_bytes), None))
}

fn this_pc_takes(ground: Option<Ground>, load: &Load) -> Option<Said> {
    let Some(ground) = ground else { return Some(Said::note(t!("moves.looking"))) };
    if load.new_bytes == 0 {
        return None;
    }
    let needs = load.new_bytes.saturating_add(RESERVE);
    let free = ground.free.filter(|free| *free < needs)?;
    Some(too_little(t!("moves.this_pc"), (free, needs), Some(pick())))
}

fn folder_takes(ground: Option<Ground>, load: &Load) -> Option<Said> {
    let Some(ground) = ground else { return Some(Said::note(t!("moves.looking"))) };
    if let Some(refused) = ground.refused {
        let words = match refused {
            Refused::Away => t!("moves.no_folder"),
            Refused::Library => t!("moves.in_library"),
        };
        return Some(Said::warning(words, Some(pick())));
    }
    let needs = load.bytes.saturating_sub(ground.there);
    let free = ground.free.filter(|free| *free < needs)?;
    Some(too_little(t!("moves.the_folder"), (free, needs), Some(pick())))
}

fn question_lines(app: &App, window: &Window) -> Vec<String> {
    let count = window.load.clips.len();
    let from = name_of(&app.addons, &window.from);
    let Some(to) = &window.to else { return Vec::new() };
    match to {
        Goes::Place(id) => {
            let to = name_of(&app.addons, id);
            vec![
                t!("moves.question", count = count, to = &to),
                t!("moves.question_deletes", from = from, to = &to),
            ]
        }
        Goes::Out(Out::ThisPc {}) => vec![
            t!("moves.question_here", count = count),
            t!("moves.question_deletes_here", from = from),
        ],
        Goes::Out(Out::Folder(_)) => {
            let deletes = t!("moves.question_deletes_folder", from = from);
            let alone = window.load.alone;
            let leaves = (alone > 0).then(|| t!("moves.question_leaves", count = alone));
            let title = t!("moves.question_folder", count = count);
            [title, deletes].into_iter().chain(leaves).collect()
        }
    }
}

/// Carries out what the user asked of the window.
pub fn run(app: &mut App, ctx: &Context, asked: Asked) {
    match asked {
        Asked::StartAgain(id) => app.addons.restart(id.as_str()),
        Asked::SetUp(id) => {
            app.moves.window = None;
            open_page(app, ctx, &id);
        }
        Asked::ShowMove => {
            app.moves.window = None;
            show_move(app, ctx);
        }
        Asked::Close => app.moves.window = None,
        Asked::Start | Asked::Yes => start(app, ctx, asked == Asked::Yes),
        Asked::Folder => {
            let Some(window) = &mut app.moves.window else { return };
            window.to = window.folder.clone().map(|folder| Goes::Out(Out::Folder(folder)));
            if window.to.is_none() {
                pick_folder(app, ctx);
            }
        }
        Asked::PickFolder => pick_folder(app, ctx),
        Asked::From(_) | Asked::To(_) | Asked::Delete(_) | Asked::No => {
            let Some(window) = &mut app.moves.window else { return };
            choose(window, asked);
        }
    }
    ctx.request_repaint();
}

fn pick_folder(app: &mut App, ctx: &Context) {
    let start = app.sources.paths.clips_dir().to_path_buf();
    let Some(window) = &mut app.moves.window else { return };
    if window.picking.is_none() {
        let start = window.folder.clone().unwrap_or(start);
        window.picking = Some(app.settings.pick_folder(&start, ctx));
    }
}

fn choose(window: &mut Window, asked: Asked) {
    match asked {
        Asked::From(id) => {
            if window.to.as_ref().and_then(Goes::place) == Some(&id) {
                window.to = Some(Goes::THIS_PC);
            }
            window.from = id;
        }
        Asked::To(to) => window.to = Some(to),
        Asked::Delete(delete) => window.delete = delete,
        _ => window.asking = None,
    }
}

/// Opens the page of the place `id`, or the Add-ons page while it has none.
pub fn open_page(app: &mut App, ctx: &Context, id: &AddonId) {
    if !places::open(app, ctx, id.as_str()) {
        navigate(app, ctx, Move::Open(Page::Addons));
    }
}

/// Opens the page the move shows on.
fn show_move(app: &mut App, ctx: &Context) {
    if let Some(from) = view::from(app) {
        open_page(app, ctx, &from);
    }
}

/// Starts the move the window shows, if it still can: one that deletes after the user's yes.
fn start(app: &mut App, ctx: &Context, is_sure: bool) {
    if !shown(app).is_some_and(|shown| shown.can_start) {
        return;
    }
    let Some(window) = &mut app.moves.window else { return };
    if window.delete && !is_sure {
        window.asking = Some(true);
        return;
    }
    let Some(Window { from, to: Some(to), delete, load, .. }) = app.moves.window.take() else {
        return;
    };
    let page = places::storage_on(app, app.history.current()).map(|own| own.id.as_str());
    let is_seen =
        page == Some(from.as_str()) || (page.is_some() && page == to.place().map(AddonId::as_str));
    order(app, (from, to, delete), &load.clips);
    if !is_seen {
        show_move(app, ctx);
    }
}

/// The question was drawn once.
pub fn has_asked(app: &mut App) {
    if let Some(asking) = app.moves.window.as_mut().and_then(|window| window.asking.as_mut()) {
        *asking = false;
    }
}
