//! A move that runs, waits or ended, on the pages of its places: what the card shows ([`of`]) and
//! what the user asks of it ([`run`]). `plan` has the window that starts one.
//!
//! - **How far it is**: the clips of all, one bar over the bytes, the parts of the clips on their way
//!   among them, how fast it goes and about how long the rest takes, as the host says them.
//! - **One line** says why it holds or waits, else how many clips are on their way. The clips that
//!   failed follow, the latest [`FAILED_SHOWN`] with their reasons.
//! - **The end** stays until the user closes it, with "Open folder" for a folder.

use std::path::PathBuf;

use backspin_contract::moving::{MoveAsk, MoveStand, MoveState, MoveTo};
use bsp_i18n::t;
use bsp_model::addon::AddonId;
use bsp_store::library::clip_move::order::{Goes, Out};
use egui::Context;
use ui_library::logic::words::title;
use ui_theme::theme::icons::Icon;

use super::super::ui::places::{size, start_again};
use super::ask;
use super::gate::{self, Fix, goes_name, name_of};
use super::plan::goes_icon;
use crate::app::App;
use crate::app::actions::open_folder;
use crate::app::host::library_id;

/// Failed clips the card names (our own); it counts the others.
const FAILED_SHOWN: usize = 3;

/// What the user asked of a move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Stop,
    /// Go on after a hold or a stop, the clips that failed again too.
    Continue,
    /// Take a move that ended off the page.
    Close,
    /// Start the add-on of this place again, which the move waits for.
    StartAgain(AddonId),
    OpenFolder,
}

/// What the card shows of a move.
pub struct Shown {
    pub from: (Icon, String),
    pub to: (Icon, String),
    /// "640 of 1,461 clips".
    pub title: String,
    /// The part of the bytes that went, 0 to 1, and in words.
    pub fraction: f32,
    pub amount: String,
    /// What the bar shows, for screen readers.
    pub bar: String,
    pub lines: Vec<Line>,
    /// The buttons, the one that goes on first: the label, the accessible name and what it asks.
    pub buttons: Vec<(&'static str, String, Asked)>,
}

pub struct Line {
    pub words: String,
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Quiet,
    Warning,
}

fn quiet(words: String) -> Line {
    Line { words, tone: Tone::Quiet }
}

/// The two ends of `state`; `None` for one that names no storage of ours.
fn ends(state: &MoveState) -> Option<(AddonId, Goes)> {
    let to = match &state.way.to {
        MoveTo::Storage(own) => Goes::Place(AddonId::new(own)?),
        MoveTo::ThisPc => Goes::THIS_PC,
        MoveTo::Folder(folder) => Goes::Out(Out::Folder(PathBuf::from(folder))),
    };
    Some((AddonId::new(&state.way.from)?, to))
}

/// The place the clips of the move leave.
pub fn from(app: &App) -> Option<AddonId> {
    AddonId::new(&app.moves.state.as_ref()?.way.from)
}

/// Whether the move is not over: it goes, or "Continue" would find something to do.
pub fn is_there(app: &App) -> bool {
    app.moves
        .state
        .as_ref()
        .is_some_and(|state| state.stand != MoveStand::Ended || state.failed > 0)
}

/// The move as the page of the add-on `page` shows it, when it is one of its places.
pub fn of(app: &App, page: &str) -> Option<Shown> {
    let state = app.moves.state.as_ref()?;
    let (from, to) = ends(state)?;
    let is_its = from.as_str() == page || to.place().is_some_and(|own| own.as_str() == page);
    is_its.then(|| shown(app, state, (&from, &to)))
}

fn shown(app: &App, state: &MoveState, (from, to): (&AddonId, &Goes)) -> Shown {
    let deletes = state.way.deletes;
    let place = |id: &AddonId| gate::place(&app.addons, id);
    let trouble = [Some(from), to.place()].into_iter().flatten().find_map(place);
    // What a storage lacks to run is the app's to know, and to mend.
    let trouble = trouble.filter(|own| state.stand == MoveStand::Goes && own.is_trouble);
    let line = match &trouble {
        Some(wait) => Line { words: wait.words.clone(), tone: Tone::Warning },
        None => stand(state),
    };
    #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
    let fraction =
        if state.bytes == 0 { 1.0 } else { state.done_bytes as f32 / state.bytes as f32 };
    let from_icon = goes_icon(app, &Goes::Place(from.clone()));
    let to_path = to.folder().map(|folder| folder.display().to_string());
    Shown {
        from: (from_icon, name_of(&app.addons, from)),
        to: (goes_icon(app, to), to_path.unwrap_or_else(|| goes_name(&app.addons, to))),
        title: t!("moves.title", done = state.done, count = state.clips),
        fraction: fraction.clamp(0.0, 1.0),
        amount: amount(state),
        bar: t!("moves.moved", deletes = deletes),
        lines: [line].into_iter().chain(failures(app, state)).collect(),
        buttons: buttons(app, state, (to, trouble.and_then(|own| own.fix))),
    }
}

fn failed_count(state: &MoveState) -> Line {
    let words = t!("moves.failed", count = state.failed, deletes = state.way.deletes);
    Line { words, tone: Tone::Warning }
}

/// The first line: what the move does, or why not.
fn stand(state: &MoveState) -> Line {
    match &state.stand {
        MoveStand::Ended if state.failed > 0 => failed_count(state),
        MoveStand::Ended => {
            Line { words: t!("moves.all_done", deletes = state.way.deletes), tone: Tone::Good }
        }
        MoveStand::Stopped => quiet(t!("moves.stopped").to_owned()),
        MoveStand::Holds(why) => {
            let words = t!("moves.held", deletes = state.way.deletes, why = why);
            Line { words, tone: Tone::Warning }
        }
        MoveStand::Goes if state.is_stopping => quiet(t!("moves.stopping").to_owned()),
        MoveStand::Goes => match &state.waits {
            Some(why) => quiet(why.clone()),
            None if state.under_way.is_empty() => quiet(t!("starting").to_owned()),
            None => quiet(t!("moves.under_way", count = state.under_way.len())),
        },
    }
}

/// The clips that failed: how many, unless the first line says it, and the reasons of the last ones,
/// quiet under it.
fn failures(app: &App, state: &MoveState) -> Vec<Line> {
    let count = usize::try_from(state.failed).unwrap_or(usize::MAX);
    let is_told = count == 0 || state.stand == MoveStand::Ended;
    let reasons = state.why.iter().take(FAILED_SHOWN).map(|(clip, reason)| {
        let entry = library_id(*clip).and_then(|clip| app.library.entry(clip));
        let clip = entry.map_or_else(|| t!("a_clip").to_owned(), |own| title(&own.sidecar));
        quiet(t!("moves.failed_clip", clip = clip, reason = reason))
    });
    let more = count.saturating_sub(FAILED_SHOWN);
    let more = (more > 0).then(|| quiet(t!("moves.more_failed", count = more)));
    (!is_told).then(|| failed_count(state)).into_iter().chain(reasons).chain(more).collect()
}

/// "137 GB of 312 GB, 290 MB/s, about 32 min left".
fn amount(state: &MoveState) -> String {
    let mut said = t!("moves.bytes", done = size(state.done_bytes), all = size(state.bytes));
    if state.rate > 0 {
        said = format!("{said}, {}", t!("moves.rate", rate = size(state.rate)));
    }
    if let Some(left) = state.left_s {
        said = format!("{said}, {}", time_left(left));
    }
    said
}

/// About how long `secs` seconds are, for a person who plans by it.
fn time_left(secs: u64) -> String {
    let (minutes, hours) = ((secs + 30) / 60, (secs + 1800) / 3600);
    if secs < 60 {
        t!("moves.left_moment").to_owned()
    } else if minutes < 90 {
        t!("moves.left_minutes", count = minutes)
    } else {
        t!("moves.left_hours", count = hours)
    }
}

type Button = (&'static str, String, Asked);

fn buttons(app: &App, state: &MoveState, (to, fix): (&Goes, Option<Fix>)) -> Vec<Button> {
    let deletes = state.way.deletes;
    let go_on = |label: &'static str| (label, t!("moves.go_on", label, deletes), Asked::Continue);
    let close = || (t!("close"), t!("moves.close", deletes), Asked::Close);
    let first = match &state.stand {
        MoveStand::Goes => {
            let again = fix.map(|Fix::StartAgain(id)| {
                let name = t!("start_again_name", name = name_of(&app.addons, &id));
                (t!("start_again"), name, Asked::StartAgain(id))
            });
            let stop = (t!("copies.stop"), t!("moves.stop", deletes), Asked::Stop);
            return again.into_iter().chain((!state.is_stopping).then_some(stop)).collect();
        }
        MoveStand::Holds(_) | MoveStand::Stopped => Some(go_on(t!("moves.continue"))),
        MoveStand::Ended if state.failed > 0 => Some(go_on(t!("try_again"))),
        MoveStand::Ended => to.folder().map(|_| {
            (t!("moves.open_folder"), t!("moves.open_folder").to_owned(), Asked::OpenFolder)
        }),
    };
    first.into_iter().chain([close()]).collect()
}

/// A move that went until now holds or is over: whoever looks at another page hears it.
pub fn tell_end(app: &mut App, ctx: &Context) {
    let Some(state) = &app.moves.state else { return };
    let Some((_, to)) = ends(state) else { return };
    let now = ctx.input(|input| input.time);
    let words = match (&state.stand, &to) {
        (MoveStand::Goes | MoveStand::Stopped, _) => return,
        (MoveStand::Holds(_), _) => stand(state).words,
        (MoveStand::Ended, Goes::Out(Out::ThisPc {})) => t!("moves.done_here", moved = state.done),
        (MoveStand::Ended, to) => {
            let to = goes_name(&app.addons, to);
            t!("moves.done", deletes = state.way.deletes, moved = state.done, to = to)
        }
    };
    if state.stand != MoveStand::Ended {
        app.toasts.warning(now, words, None);
    } else if state.failed > 0 {
        let words = format!("{words} {}", failed_count(state).words);
        app.toasts.warning(now, words, None);
    } else {
        app.toasts.success(now, words, None);
    }
}

/// Carries out what the user asked of the move.
pub fn run(app: &mut App, ctx: &Context, asked: Asked) {
    match asked {
        Asked::Stop => {
            ask(app, MoveAsk::Stop);
            if let Some(state) = &mut app.moves.state {
                state.is_stopping = true;
            }
        }
        Asked::Continue => ask(app, MoveAsk::GoOn),
        Asked::Close => {
            ask(app, MoveAsk::Close);
            app.moves.heard(None);
        }
        Asked::StartAgain(id) => start_again(app, id.as_str()),
        Asked::OpenFolder => {
            let to = app.moves.state.as_ref().and_then(ends).map(|(_, to)| to);
            if let Some(folder) = to.as_ref().and_then(Goes::folder) {
                open_folder(&mut app.toasts, ctx, folder);
            }
        }
    }
    ctx.request_repaint();
}
