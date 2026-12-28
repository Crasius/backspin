//! Why a move starts nothing now ([`waits`]): asked once a pass while no step runs, so every wait
//! ends with the event that ends its reason (the library's read, an add-on's link or status), and
//! nothing is asked again on a timer. A game is no reason: the user started the move.

use bsp_addon::message::status::{Activity, Status};
use bsp_i18n::{Kept, kept, language, t};
use bsp_model::addon::AddonId;
use bsp_model::units::ByteSize;

use super::super::Addons;
use super::super::link::LinkState;
use super::super::ui::places::size;
use super::run::{Goes, Out, Run};
use super::step::{Goal, Place, Step};
use crate::app::App;

/// Why the move waits, and what the user can do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wait {
    pub words: String,
    pub fix: Option<Fix>,
    /// A place does not run: a move the user stops does not wait for it.
    pub is_place: bool,
    /// Something does not work, so the words stand out as a place's do.
    pub is_trouble: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Start the add-on of this place again.
    StartAgain(AddonId),
}

pub fn wait(words: impl Into<String>) -> Wait {
    Wait { words: words.into(), fix: None, is_place: false, is_trouble: false }
}

/// The wait for the library's first read.
pub fn reading() -> Wait {
    wait(t!("moves.reading"))
}

/// Why no step may start now, `None` when one may.
pub fn waits(app: &App) -> Option<Wait> {
    if app.library.is_loading() { Some(reading()) } else { places(app) }
}

fn places(app: &App) -> Option<Wait> {
    let run = app.moves.run.as_ref()?;
    // A clip that is put away needs only the place that lets its video go.
    if app.moves.is_putting_away() {
        return place(&app.addons, addon_of(run, app.moves.way.needs?)?);
    }
    let to = run.to.place();
    if let Some(wait) =
        [Some(&run.from), to].into_iter().flatten().find_map(|id| place(&app.addons, id))
    {
        return Some(wait);
    }
    let to = to?;
    trouble(&name_of(&app.addons, to), &app.addons.status(to.as_str())?).map(wait)
}

/// Why the add-on `id` takes no job now.
pub fn place(addons: &Addons, id: &AddonId) -> Option<Wait> {
    let name = name_of(addons, id);
    let (words, again) = match addons.link(id.as_str()).map(|link| link.state()) {
        Some(LinkState::Ready) => return None,
        Some(LinkState::Connecting) => return Some(wait(t!("moves.place_starting", name = name))),
        Some(LinkState::Refused(_)) => (t!("moves.place_no_start", name = name), true),
        Some(LinkState::Gone(_)) => (t!("moves.place_stopped", name = name), true),
        None => (t!("moves.place_off", name = name), false),
    };
    let fix = again.then(|| Fix::StartAgain(id.clone()));
    Some(Wait { words, fix, is_place: true, is_trouble: true })
}

/// What keeps the place `name` from taking any clip, in its add-on's words.
pub fn trouble(name: &str, status: &Status) -> Option<String> {
    if status.activity != Activity::Stopped {
        return None;
    }
    let why = status.last_problem.as_ref().map(|problem| problem.message.trim());
    let why = why.filter(|why| !why.is_empty()).unwrap_or(t!("places.broken"));
    Some(t!("moves.takes_none", name = name, why = why))
}

/// Why a clip of `clip` bytes does not fit in the place `name`, when the place says its space.
pub fn too_full(name: &str, status: Option<&Status>, clip: ByteSize) -> Option<Kept> {
    let free = free_in(status?)?;
    (free < clip.as_bytes()).then(|| {
        let (free, needs) = (size(free), size(clip.as_bytes()));
        kept!("moves.too_full", name = name, free = free, needs = needs)
    })
}

/// The bytes free in a place that says its space.
pub fn free_in(status: &Status) -> Option<u64> {
    status.space.map(|space| space.limit.saturating_sub(space.used))
}

/// The place `id` by the title of its page, which is short, else by its add-on's name.
pub fn name_of(addons: &Addons, id: &AddonId) -> String {
    let tag = language().tag;
    let found = addons.listed().iter().find(|found| found.id() == Some(id.as_str()));
    let named = found.and_then(|found| found.manifest.as_ref().ok()).map(|manifest| {
        let title = manifest.views.iter().find_map(|view| manifest.title_in(&view.id, tag));
        title.unwrap_or_else(|| manifest.name_in(tag)).to_owned()
    });
    named.unwrap_or_else(|| id.as_str().to_owned())
}

/// The storage place that takes `step` of a move to `goal`; `None` for the app's own work.
pub const fn place_of(step: Step, goal: Goal) -> Option<Place> {
    match (step, goal) {
        (Step::Fetch(_) | Step::Delete | Step::Remove(Place::X), _) => Some(Place::X),
        (Step::Upload | Step::Prove | Step::Remove(Place::Y), Goal::Place) => Some(Place::Y),
        _ => None,
    }
}

/// The add-on of `place`; `None` for a second place that is none.
pub fn addon_of(run: &Run, place: Place) -> Option<&AddonId> {
    match place {
        Place::X => Some(&run.from),
        Place::Y => run.to.place(),
    }
}

/// What the user calls `place`.
pub fn place_name(app: &App, place: Place) -> String {
    let Some(run) = &app.moves.run else { return String::new() };
    match place {
        Place::X => name_of(&app.addons, &run.from),
        Place::Y => goes_name(&app.addons, &run.to),
    }
}

/// What a sentence calls the place a move goes to: a folder by its own name, without its path.
pub fn goes_name(addons: &Addons, to: &Goes) -> String {
    match to {
        Goes::Place(id) => name_of(addons, id),
        Goes::Out(Out::ThisPc {}) => t!("moves.this_pc").to_owned(),
        Goes::Out(Out::Folder(folder)) => {
            folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
        }
    }
}

pub fn status_of(app: &App, place: Place) -> Option<Status> {
    app.addons.status(addon_of(app.moves.run.as_ref()?, place)?.as_str())
}

/// Whether the add-on of `place` takes jobs; a second place that is none has nothing to wait for.
pub fn is_ready(app: &App, place: Place) -> bool {
    let Some(run) = &app.moves.run else { return false };
    addon_of(run, place).is_none_or(|addon| is_running(&app.addons, addon))
}

pub fn is_running(addons: &Addons, addon: &AddonId) -> bool {
    addons.link(addon.as_str()).is_some_and(|link| link.state() == LinkState::Ready)
}
