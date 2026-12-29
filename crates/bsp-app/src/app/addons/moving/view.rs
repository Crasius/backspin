//! A move that runs, waits or ended, on the pages of its places: what the card shows ([`of`]) and
//! what the user asks of it ([`run`]). `plan` has the window that starts one.
//!
//! - **How far it is**: the clips of all, one bar over the bytes, the clip on its way with the part
//!   of its own way that is behind it ([`part_of_way`]), so the bar never stands for the length of
//!   a large clip, and about how long the rest takes (`super::pace`).
//! - **One line at a time** says why it holds or waits, else what it does with the clip on its way.
//!   The clips that failed follow, the latest [`FAILED_SHOWN`] with their reasons.
//! - **The end** stays until the user closes it, with "Open folder" for a folder.

use bsp_i18n::t;
use bsp_ipc::storage::message::{Phase, Progress};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use egui::Context;
use ui_library::logic::upload;
use ui_library::logic::words::title;
use ui_theme::theme::icons::Icon;

use super::super::ui::places::{size, start_again};
use super::gate::{Fix, goes_name, name_of, place_name};
use super::plan::goes_icon;
use super::run::{Goes, Run, UNREAD};
use super::step::{Goal, Place, Step};
use super::{Doing, holds};
use crate::app::App;
use crate::app::actions::open_folder;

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

/// The move as the page of the add-on `page` shows it, when it is one of its places.
pub fn of(app: &App, page: &str, now: f64) -> Option<Shown> {
    let run = app.moves.run.as_ref()?;
    let is_its = |id: &AddonId| id.as_str() == page;
    (is_its(&run.from) || run.to.place().is_some_and(is_its)).then(|| shown(app, run, now))
}

/// Why the last move did not go on, while no other started.
pub fn unread(app: &App) -> Option<&'static str> {
    (app.moves.is_unread && app.moves.run.is_none()).then(|| UNREAD.get())
}

fn shown(app: &App, run: &Run, now: f64) -> Shown {
    let mut lines = vec![state(app, run)];
    lines.extend(left_here(app, run));
    lines.extend(failures(run));
    let went = run.done_bytes.saturating_add(on_its_way(app, run)).min(run.bytes);
    #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
    let fraction = if run.bytes == 0 { 1.0 } else { went as f32 / run.bytes as f32 };
    let from = Goes::Place(run.from.clone());
    Shown {
        from: (goes_icon(app, &from), name_of(&app.addons, &run.from)),
        to: (goes_icon(app, &run.to), goes_path(app, &run.to)),
        title: t!("moves.title", done = run.done, count = run.clips),
        fraction,
        amount: amount(app, run, (went, now)),
        bar: t!("moves.moved", deletes = run.delete),
        lines,
        buttons: buttons(app, run),
    }
}

/// The place a move goes to as its row shows it: a folder by its whole path.
fn goes_path(app: &App, to: &Goes) -> String {
    let folder = to.folder().map(|folder| folder.display().to_string());
    folder.unwrap_or_else(|| goes_name(&app.addons, to))
}

/// Whether every clip had its turn and some failed: the first line counts them then.
fn is_over_in_part(run: &Run) -> bool {
    run.ended && run.waiting.is_empty() && run.current.is_none() && !run.failed.is_empty()
}

fn failed_count(run: &Run) -> Line {
    let words = t!("moves.failed", count = run.failed.len(), deletes = run.delete);
    Line { words, tone: Tone::Warning }
}

/// The clips that failed: how many, unless the first line says it or why the move holds, and the
/// reasons of the last ones, quiet under it.
fn failures(run: &Run) -> Vec<Line> {
    let quiet = |words| Line { words, tone: Tone::Quiet };
    let is_told = run.failed.is_empty() || run.held.is_some() || is_over_in_part(run);
    let reasons = run.failed.iter().rev().take(FAILED_SHOWN).map(|failed| {
        quiet(t!("moves.failed_clip", clip = &failed.title, reason = &failed.reason))
    });
    let more = run.failed.len().saturating_sub(FAILED_SHOWN);
    let more = (more > 0).then(|| quiet(t!("moves.more_failed", count = more)));
    (!is_told).then(|| failed_count(run)).into_iter().chain(reasons).chain(more).collect()
}

/// "137 GB of 312 GB, about 32 min left".
fn amount(app: &App, run: &Run, (went, now): (u64, f64)) -> String {
    let bytes = t!("moves.bytes", done = size(went), all = size(run.bytes));
    if run.ended || run.held.is_some() {
        return bytes;
    }
    let part = went.saturating_sub(run.done_bytes);
    let left = app.moves.pace.left(now, (run.bytes.saturating_sub(went), part));
    match left {
        Some(left) => format!("{bytes}, {}. {}", time_left(left), t!("moves.keep_open")),
        None => format!("{bytes}. {}", t!("moves.keep_open")),
    }
}

/// About how long `secs` seconds are, for a person who plans by it.
fn time_left(secs: f64) -> String {
    let (minutes, hours) = ((secs / 60.0).round(), (secs / 3600.0).round());
    let whole = |value: f64| ui_theme::narrow(value);
    if secs < 60.0 {
        t!("moves.left_moment").to_owned()
    } else if minutes < 90.0 {
        t!("moves.left_minutes", count = format!("{:.0}", whole(minutes)))
    } else {
        t!("moves.left_hours", count = format!("{:.0}", whole(hours)))
    }
}

/// The bytes of the clip on its way that count as gone.
fn on_its_way(app: &App, run: &Run) -> u64 {
    let entry = run.current.and_then(|clip| app.library.entry(clip));
    let Some(entry) = entry.filter(|_| !app.moves.is_putting_away()) else { return 0 };
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a part of the clip's size between none and all of it, for a bar"
    )]
    let bytes =
        (entry.size.as_bytes() as f64 * f64::from(app.moves.way.part.clamp(0.0, 1.0))) as u64;
    bytes
}

/// How much of the way of the clip on its way is behind it, 0 to 1: a clip that is fetched and then
/// copied has two halves.
pub fn part_of_way(app: &App) -> f32 {
    let Some(run) = &app.moves.run else { return 0.0 };
    let Some((clip, step)) = run.current.zip(app.moves.way.step) else { return 0.0 };
    let part = || went(app, clip);
    let copies_from = if app.moves.way.is_fetched { 0.5 } else { 0.0 };
    match step {
        Step::Fetch(_) if run.to.goal() == Goal::ThisPc => part(),
        Step::Fetch(_) => part() / 2.0,
        Step::Upload | Step::Copy => copies_from + part() * (1.0 - copies_from),
        _ if app.moves.way.is_uploaded => 1.0,
        _ => 0.0,
    }
}

/// How far the step on `clip` is, by the app's own copy or by what its add-on says.
fn went(app: &App, clip: ClipId) -> f32 {
    if let Doing::Working { worker, .. } = &app.moves.doing {
        let size = app.library.entry(clip).map_or(0, |entry| entry.size.as_bytes());
        #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
        return worker.gone() as f32 / size.max(1) as f32;
    }
    let slot = app.addons.live(&clip.to_string()).map(|on| on.slot);
    slot.and_then(|slot| slot.progress).map_or(0.0, Progress::fraction)
}

/// The videos a move that ended fetched and could not take off this PC again: "Close" forgets that
/// they were the move's, so the card names them before.
fn left_here(app: &App, run: &Run) -> Option<Line> {
    let here = run.fetched.iter().filter(|clip| run.ended && app.library.is_here(**clip));
    let names: Vec<String> = here
        .filter_map(|clip| app.library.entry(*clip))
        .map(|entry| t!("moves.quoted", clip = title(&entry.sidecar)))
        .collect();
    let (shown, more) = names.split_at(names.len().min(FAILED_SHOWN));
    let clips = shown.join(", ");
    let words = if more.is_empty() {
        t!("moves.left_here", clips = clips)
    } else {
        t!("moves.left_here_more", clips = clips, more = more.len())
    };
    (!names.is_empty()).then_some(Line { words, tone: Tone::Warning })
}

/// Whether "Continue" would find something to do.
pub fn has_more(run: &Run) -> bool {
    !run.failed.is_empty() || !run.waiting.is_empty() || run.current.is_some()
}

fn buttons(app: &App, run: &Run) -> Vec<(&'static str, String, Asked)> {
    let deletes = run.delete;
    let go_on = |label: &'static str| (label, t!("moves.go_on", label, deletes), Asked::Continue);
    let stop = (t!("copies.stop"), t!("moves.stop", deletes), Asked::Stop);
    if run.ended {
        let close = (t!("close"), t!("moves.close", deletes), Asked::Close);
        let first = if !run.waiting.is_empty() || run.current.is_some() {
            Some(go_on(t!("moves.continue")))
        } else if !run.failed.is_empty() {
            Some(go_on(t!("try_again")))
        } else {
            run.to.folder().map(|_| {
                (t!("moves.open_folder"), t!("moves.open_folder").to_owned(), Asked::OpenFolder)
            })
        };
        return first.into_iter().chain([close]).collect();
    }
    if run.held.is_some() {
        return vec![go_on(t!("moves.continue")), stop];
    }
    let fix = app.moves.waits.as_ref().and_then(|wait| wait.fix.as_ref());
    let again = fix.map(|Fix::StartAgain(id)| {
        let name = t!("start_again_name", name = name_of(&app.addons, id));
        (t!("start_again"), name, Asked::StartAgain(id.clone()))
    });
    again.into_iter().chain((!run.stopping).then_some(stop)).collect()
}

/// The first line: what the move does, or why not.
fn state(app: &App, run: &Run) -> Line {
    let line = |words: String, tone| Line { words, tone };
    if run.ended {
        return if is_over_in_part(run) {
            failed_count(run)
        } else if !run.waiting.is_empty() || run.current.is_some() {
            line(t!("moves.stopped").to_owned(), Tone::Quiet)
        } else {
            line(t!("moves.all_done", deletes = run.delete), Tone::Good)
        };
    }
    if let Some(why) = &run.held {
        return line(why.said(), Tone::Warning);
    }
    if let Some(wait) = &app.moves.waits {
        let tone = if wait.fix.is_some() || wait.is_trouble { Tone::Warning } else { Tone::Quiet };
        let words = if run.stopping {
            t!("moves.stopping_why", why = &wait.words)
        } else {
            wait.words.clone()
        };
        return line(words, tone);
    }
    let words = if run.stopping { t!("moves.stopping").to_owned() } else { doing(app, run) };
    line(words, Tone::Quiet)
}

/// What the move does with the clip on its way.
fn doing(app: &App, run: &Run) -> String {
    let Some(clip) = run.current.filter(|clip| holds(app, *clip)) else {
        return t!("starting").to_owned();
    };
    let name = app.library.entry(clip).map_or_else(String::new, |entry| title(&entry.sidecar));
    let (x, y) = (place_name(app, Place::X), place_name(app, Place::Y));
    let with_part = |words: String| match went(app, clip) {
        0.0 => words,
        part => format!("{words} {}", upload::percent(part)),
    };
    match app.moves.way.step {
        Some(Step::Fetch(_)) => with_part(t!("moves.getting", clip = name, from = x)),
        Some(Step::Upload) => {
            // The add-on's own words for what holds the upload back ("Your storage is full.").
            let slot = app.addons.live(&clip.to_string()).map(|on| on.slot);
            let waits = slot.filter(|slot| slot.phase == Some(Phase::Waiting));
            match waits.and_then(|slot| slot.line) {
                Some(said) => t!("moves.waits", clip = name, why = said.text),
                None => with_part(t!("moves.copying", clip = name, to = y)),
            }
        }
        Some(Step::Copy) => with_part(t!("moves.copying", clip = name, to = y)),
        Some(Step::Prove) => t!("moves.checking_in", clip = name, place = y),
        Some(Step::Delete) => t!("moves.deleting", clip = name, from = x),
        Some(Step::Remove(_) | Step::Leave) => t!("moves.removing", clip = name),
        Some(Step::Done | Step::Nowhere | Step::Differs) | None => {
            t!("moves.checking", clip = name)
        }
    }
}

/// Carries out what the user asked of the move.
pub fn run(app: &mut App, ctx: &Context, asked: Asked) {
    match asked {
        Asked::Stop => {
            if let Some(run) = app.moves.run.as_mut().filter(|run| !run.ended) {
                run.stopping = true;
                run.held = None;
                app.moves.unsaved = true;
            }
        }
        Asked::Continue => {
            if let Some(run) = &mut app.moves.run {
                run.go_on();
                app.moves.unsaved = true;
            }
        }
        Asked::Close => {
            if app.moves.run.as_ref().is_some_and(|run| run.ended) {
                app.moves.put_down();
            }
        }
        Asked::StartAgain(id) => start_again(app, id.as_str()),
        Asked::OpenFolder => {
            let folder = app.moves.run.as_ref().and_then(|run| run.to.folder());
            if let Some(folder) = folder {
                open_folder(&mut app.toasts, ctx, folder);
            }
        }
    }
    ctx.request_repaint();
}
