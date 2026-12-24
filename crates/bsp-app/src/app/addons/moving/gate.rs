//! Why a move starts nothing now ([`waits`]): asked once a pass while no step runs, so every wait
//! ends with the event that ends its reason (the recorder's status, an add-on's link or status),
//! and nothing is asked again on a timer. The one timed wait is the pause after a game, as
//! retention's (`crate::app::retention`, While a game runs).

use std::time::Duration;

use bsp_addon::message::status::{Activity, Status};
use bsp_model::addon::AddonId;
use bsp_model::units::ByteSize;

use super::super::Addons;
use super::super::link::LinkState;
use super::super::ui::places::size;
use super::run::Run;
use super::step::{Place, Step};
use crate::app::App;
use crate::app::link::LinkState as RecorderLink;
use crate::app::retention::{self, Gate, Recorder};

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
    StartRecorder,
}

pub fn wait(words: impl Into<String>) -> Wait {
    Wait { words: words.into(), fix: None, is_place: false, is_trouble: false }
}

/// The wait for the library's first read.
pub fn reading() -> Wait {
    wait("Reading your clips\u{2026}")
}

/// Why no step may start now, `None` when one may.
pub fn waits(app: &mut App, ctx: &egui::Context) -> Option<Wait> {
    if app.library.is_loading() {
        return Some(reading());
    }
    recorder(app, ctx).or_else(|| places(app))
}

/// The add-ons take no video off this PC and delete no copy before the recorder told them that no
/// game runs, so the move needs it as well.
fn recorder(app: &mut App, ctx: &egui::Context) -> Option<Wait> {
    match app.link.state() {
        RecorderLink::Connected => {}
        RecorderLink::Connecting | RecorderLink::Starting => {
            return Some(wait("Waiting for the recorder\u{2026}"));
        }
        RecorderLink::Offline | RecorderLink::Missing | RecorderLink::Failed(_) => {
            return Some(Wait {
                fix: Some(Fix::StartRecorder),
                ..wait("Waits for the recorder, which tells Backspin when a game runs.")
            });
        }
    }
    let now = ctx.input(|input| input.time);
    let recorder = Recorder::of(&app.link);
    let (seen, gate) = retention::gate(app.moves.seen, recorder, now);
    app.moves.seen = seen;
    match gate {
        Gate::Go => None,
        Gate::Hold if recorder == Recorder::Game => Some(wait("Waits while a game runs.")),
        Gate::Hold => Some(wait("Waiting for the recorder\u{2026}")),
        Gate::HoldFor(secs) => {
            ctx.request_repaint_after(Duration::from_secs_f64(secs));
            Some(wait("Goes on in a few seconds."))
        }
    }
}

fn places(app: &App) -> Option<Wait> {
    let run = app.moves.run.as_ref()?;
    // A clip that is put away needs only the place that lets its video go.
    if app.moves.is_putting_away() {
        return place(&app.addons, addon_of(run, app.moves.way.needs?));
    }
    if let Some(wait) = [&run.from, &run.to].into_iter().find_map(|id| place(&app.addons, id)) {
        return Some(wait);
    }
    let status = app.addons.status(run.to.as_str())?;
    trouble(&name_of(&app.addons, &run.to), &status).map(wait)
}

/// Why the add-on `id` takes no job now.
fn place(addons: &Addons, id: &AddonId) -> Option<Wait> {
    let name = name_of(addons, id);
    let (words, again) = match addons.link(id.as_str()).map(|link| link.state()) {
        Some(LinkState::Ready) => return None,
        Some(LinkState::Connecting) => return Some(wait(format!("{name} is starting\u{2026}"))),
        Some(LinkState::Refused(_)) => (format!("{name} did not start."), true),
        Some(LinkState::Gone(_)) => (format!("{name} stopped."), true),
        None => (format!("{name} is switched off. Switch it on to go on."), false),
    };
    let fix = again.then(|| Fix::StartAgain(id.clone()));
    Some(Wait { words, fix, is_place: true, is_trouble: true })
}

/// What keeps the place `name` from taking any clip, in its add-on's words.
fn trouble(name: &str, status: &Status) -> Option<String> {
    if status.activity != Activity::Stopped {
        return None;
    }
    let why = status.last_problem.as_ref().map(|problem| problem.message.trim());
    let why = why.filter(|why| !why.is_empty()).unwrap_or("It stopped working.");
    Some(format!("{name} takes no clips now: {why}"))
}

/// Why a clip of `clip` bytes does not fit in the place `name`, when the place says its space.
pub fn too_full(name: &str, status: Option<&Status>, clip: ByteSize) -> Option<String> {
    let free = free_in(status?)?;
    (free < clip.as_bytes()).then(|| {
        let (free, needs) = (size(free), size(clip.as_bytes()));
        format!("{name} has {free} free, and the next clip needs {needs}. Make room there first.")
    })
}

/// The bytes free in a place that says its space.
pub fn free_in(status: &Status) -> Option<u64> {
    status.space.map(|space| space.limit.saturating_sub(space.used))
}

/// The place `id` by its add-on's name.
pub fn name_of(addons: &Addons, id: &AddonId) -> String {
    let found = addons.listed().iter().find(|found| found.id() == Some(id.as_str()));
    let named = found.and_then(|found| Some(found.manifest.as_ref().ok()?.name.clone()));
    named.unwrap_or_else(|| id.as_str().to_owned())
}

/// The place that takes `step`.
pub const fn place_of(step: Step) -> Place {
    match step {
        Step::Fetch(_) | Step::Delete | Step::Remove(Place::X) => Place::X,
        _ => Place::Y,
    }
}

pub fn addon_of(run: &Run, place: Place) -> &AddonId {
    match place {
        Place::X => &run.from,
        Place::Y => &run.to,
    }
}

pub fn place_name(app: &App, place: Place) -> String {
    let addon = app.moves.run.as_ref().map(|run| addon_of(run, place));
    addon.map(|addon| name_of(&app.addons, addon)).unwrap_or_default()
}

pub fn status_of(app: &App, place: Place) -> Option<Status> {
    app.addons.status(addon_of(app.moves.run.as_ref()?, place).as_str())
}

pub fn is_ready(app: &App, place: Place) -> bool {
    let addon = app.moves.run.as_ref().map(|run| addon_of(run, place));
    let link = addon.and_then(|addon| app.addons.link(addon.as_str()));
    link.is_some_and(|link| link.state() == LinkState::Ready)
}
