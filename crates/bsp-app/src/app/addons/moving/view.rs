//! A move that runs, waits or ended, on the pages of its places: what the card shows ([`of`]) and
//! what the user asks of it ([`run`]). `plan` has the window that starts one.
//!
//! - **How far it is**: the clips of all, one bar over the bytes, the parts of the clips on their way
//!   among them, how fast it goes and about how long the rest takes, as the host says them. The bar
//!   says by its colour whether the move goes, rests, holds or is over.
//! - **The clips on their way**, which the card shows by their pictures while the move goes.
//! - **Lines** there are only when something is in the way: a storage that stopped, what the move
//!   waits for, why it holds, or, at the end, how many clips stayed where they were, left a file there or
//!   lie twice where they went, each with the reason when it is one for all of them. Which clips those are
//!   the user sees in a window of their own (`list`), all of them.
//! - **The end** stays until the user closes it, with "Open folder" for a folder.

use std::path::PathBuf;

use backspin_contract::moving::{ClipUnderWay, MoveAsk, MoveStand, MoveState, MoveTo};
use bsp_i18n::t;
use bsp_model::addon::AddonId;
use bsp_store::library::clip_move::order::{Goes, Out};
use egui::Context;
use ui_theme::theme::icons::Icon;

use super::super::ui::places::{size, start_again};
use super::ask;
use super::gate::{self, Fix, goes_name, name_of};
use super::list::{Lists, has_any};
use super::plan::goes_icon;
use crate::app::App;
use crate::app::actions::open_folder;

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
    /// Open the window that lists the clips there is something to say of.
    ShowClips,
}

/// What the card shows of a move.
pub struct Shown {
    pub from: (Icon, String),
    pub to: (Icon, String),
    /// "640 of 1,461 clips".
    pub title: String,
    /// The same at the end, with what became of them.
    pub came_to: Option<String>,
    /// How many clips did not go while the others still do.
    pub failed: Option<String>,
    /// The part of the bytes that went, 0 to 1, and in words.
    pub fraction: f32,
    pub amount: String,
    /// How the bar looks, and what it shows, for screen readers.
    pub bar: (Bar, String),
    /// The clips on their way; `None` while the move waits, and once it goes no more.
    pub clips: Option<Vec<ClipUnderWay>>,
    pub lines: Vec<Line>,
    /// The words that lead to the clips there is something to say of ([`Asked::ShowClips`]).
    pub shows: Option<&'static str>,
    /// The buttons, the one that goes on first.
    pub buttons: Vec<Button>,
}

/// What the bar says by its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    Goes,
    /// The user stopped it.
    Rests,
    /// It waits for the user.
    Holds,
    Ended,
}

pub struct Line {
    pub words: String,
    /// Quieter words behind them.
    pub more: String,
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Warning,
}

pub struct Button {
    pub label: &'static str,
    /// The accessible name.
    pub name: String,
    pub asks: Asked,
    /// It was pressed, and what it asked for is on its way.
    pub is_off: bool,
}

impl Button {
    const fn new(label: &'static str, name: String, asks: Asked) -> Self {
        Self { label, name, asks, is_off: false }
    }
}

fn line(words: String, tone: Tone) -> Line {
    Line { words, more: String::new(), tone }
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
    let lines = match &trouble {
        Some(wait) => vec![line(wait.words.clone(), Tone::Warning)],
        None => in_the_way(app, state, (from, to)),
    };
    #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
    let fraction =
        if state.bytes == 0 { 1.0 } else { state.done_bytes as f32 / state.bytes as f32 };
    let from_icon = goes_icon(app, &Goes::Place(from.clone()));
    let to_path = to.folder().map(|folder| folder.display().to_string());
    let (is_over, goes) = (state.stand == MoveStand::Ended, state.stand == MoveStand::Goes);
    let failed = || t!("moves.failed_short", count = state.failed);
    let waits = state.waits.is_some() && state.under_way.is_empty();
    Shown {
        from: (from_icon, name_of(&app.addons, from)),
        to: (goes_icon(app, to), to_path.unwrap_or_else(|| goes_name(&app.addons, to))),
        title: t!("moves.title", done = state.done, count = state.clips),
        came_to: is_over.then(|| came_to(state)),
        failed: (state.failed > 0 && !is_over).then(failed),
        fraction: fraction.clamp(0.0, 1.0),
        amount: amount(state),
        bar: (bar(&state.stand), t!("moves.moved", deletes = deletes)),
        clips: (goes && !waits && trouble.is_none()).then(|| state.under_way.clone()),
        lines,
        shows: has_any(state).then(|| t!("moves.show_clips")),
        buttons: buttons(app, state, (to, trouble.and_then(|own| own.fix))),
    }
}

const fn bar(stand: &MoveStand) -> Bar {
    match stand {
        MoveStand::Goes => Bar::Goes,
        MoveStand::Stopped => Bar::Rests,
        MoveStand::Holds(_) => Bar::Holds,
        MoveStand::Ended => Bar::Ended,
    }
}

/// "1,461 clips moved", or "1,458 of 1,461 clips moved".
fn came_to(state: &MoveState) -> String {
    let (done, count, deletes) = (state.done, state.clips, state.way.deletes);
    if done == count {
        t!("moves.all_done", count, deletes)
    } else {
        t!("moves.some_done", done, count, deletes)
    }
}

/// What keeps the move from going, or what came of it that the user has to know.
fn in_the_way(app: &App, state: &MoveState, ends: (&AddonId, &Goes)) -> Vec<Line> {
    match &state.stand {
        MoveStand::Goes => state.waits.iter().map(|why| line(why.clone(), Tone::Quiet)).collect(),
        MoveStand::Stopped => Vec::new(),
        MoveStand::Holds(why) => vec![line(why.clone(), Tone::Warning)],
        MoveStand::Ended => {
            let whys = [state.why.clone(), state.why_left.clone(), None];
            let tones = [Tone::Warning, Tone::Quiet, Tone::Quiet];
            let own = said_of(app, state, ends).into_iter().zip(whys).zip(tones);
            let own = own.filter_map(|((words, why), tone)| {
                Some(Line { words: words?, more: why.unwrap_or_default(), tone })
            });
            own.collect()
        }
    }
}

/// How many clips stayed where they were, left a file there, and lie twice where they went, in the order of
/// `list`; nothing for none.
fn said_of(app: &App, state: &MoveState, (from, to): (&AddonId, &Goes)) -> [Option<String>; 3] {
    let (from, deletes) = (name_of(&app.addons, from), state.way.deletes);
    let stayed = |count| t!("moves.stayed", count, deletes, from = &from);
    let left = |count| t!("moves.left_there", count, from = &from);
    let twice = |count| t!("moves.twice", count, to = goes_name(&app.addons, to));
    let any = |count: u64| Some(count).filter(|count| *count > 0);
    [any(state.failed).map(stayed), any(state.left_there).map(left), any(state.twice).map(twice)]
}

/// The headings of the window that lists the clips of the move.
pub fn headings(app: &App) -> Option<[String; 3]> {
    let state = app.moves.state.as_ref()?;
    let (from, to) = ends(state)?;
    Some(said_of(app, state, (&from, &to)).map(Option::unwrap_or_default))
}

/// "137 of 312 GB · 290 MB/s · about 32 min left", and at the end "312 GB in 18 min".
fn amount(state: &MoveState) -> String {
    let (done, all) = (size(state.done_bytes), size(state.bytes));
    if state.stand == MoveStand::Ended {
        return match state.took_s {
            Some(took) => t!("moves.took", size = done, time = lasts(took)),
            None => done,
        };
    }
    let bytes = t!("moves.bytes", done = without_unit(&done, &all), all);
    let mut parts = vec![bytes];
    if state.stand == MoveStand::Stopped {
        parts.push(t!("moves.paused").to_owned());
    }
    if state.rate > 0 {
        parts.push(t!("moves.rate", rate = size(state.rate)));
    }
    parts.extend(state.left_s.map(time_left));
    parts.join(" \u{b7} ")
}

/// The number of `size` alone where `all`, which follows it, has the same unit.
pub fn without_unit<'a>(size: &'a str, all: &str) -> &'a str {
    match (size.rsplit_once('\u{a0}'), all.rsplit_once('\u{a0}')) {
        (Some((number, own)), Some((_, unit))) if own == unit => number,
        _ => size,
    }
}

/// About how long `secs` seconds are, for a person who plans by it.
pub fn time_left(secs: u64) -> String {
    match told(secs) {
        Told::Seconds(_) => t!("moves.left_moment").to_owned(),
        Told::Minutes(count) => t!("moves.left_minutes", count),
        Told::Hours(count) => t!("moves.left_hours", count),
    }
}

pub fn lasts(secs: u64) -> String {
    match told(secs) {
        Told::Seconds(count) => t!("moves.seconds", count),
        Told::Minutes(count) => t!("moves.minutes", count),
        Told::Hours(count) => t!("moves.hours", count),
    }
}

/// A time in the one unit a person tells it in.
enum Told {
    Seconds(u64),
    Minutes(u64),
    Hours(u64),
}

const fn told(secs: u64) -> Told {
    let (minutes, hours) = ((secs + 30) / 60, (secs + 1800) / 3600);
    match (secs, minutes) {
        (..60, _) => Told::Seconds(secs),
        (_, ..90) => Told::Minutes(minutes),
        _ => Told::Hours(hours),
    }
}

fn buttons(app: &App, state: &MoveState, (to, fix): (&Goes, Option<Fix>)) -> Vec<Button> {
    let deletes = state.way.deletes;
    let asks =
        |label: &'static str, asked| Button::new(label, t!("moves.does", label, deletes), asked);
    let close = || Button::new(t!("close"), t!("moves.close", deletes), Asked::Close);
    let first = match &state.stand {
        MoveStand::Goes => {
            let again = fix.map(|Fix::StartAgain(id)| {
                let name = t!("start_again_name", name = name_of(&app.addons, &id));
                Button::new(t!("start_again"), name, Asked::StartAgain(id))
            });
            let stop = asks(t!("moves.pause"), Asked::Stop);
            let stop = Button { is_off: state.is_stopping, ..stop };
            return again.into_iter().chain([stop]).collect();
        }
        MoveStand::Holds(_) => Some(asks(t!("try_again"), Asked::Continue)),
        MoveStand::Stopped => Some(asks(t!("moves.continue"), Asked::Continue)),
        MoveStand::Ended if state.failed > 0 => Some(asks(t!("try_again"), Asked::Continue)),
        MoveStand::Ended => to.folder().map(|_| {
            let label = t!("moves.open_folder");
            Button::new(label, label.to_owned(), Asked::OpenFolder)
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
        (MoveStand::Holds(why), _) => t!("moves.held", deletes = state.way.deletes, why),
        (MoveStand::Ended, Goes::Out(Out::ThisPc {})) => t!("moves.done_here", moved = state.done),
        (MoveStand::Ended, to) => {
            let to = goes_name(&app.addons, to);
            t!("moves.done", deletes = state.way.deletes, moved = state.done, to = to)
        }
    };
    if state.stand != MoveStand::Ended {
        app.toasts.warning(now, words, None);
    } else if state.failed > 0 {
        let failed = t!("moves.failed", count = state.failed, deletes = state.way.deletes);
        let words = format!("{words} {failed}");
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
        Asked::ShowClips => app.moves.lists = Some(Lists::default()),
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

#[cfg(test)]
mod tests {
    use super::without_unit;

    #[test]
    fn a_unit_both_sizes_have_is_said_once() {
        assert_eq!(without_unit("137\u{a0}GB", "312\u{a0}GB"), "137");
        assert_eq!(without_unit("900\u{a0}MB", "312\u{a0}GB"), "900\u{a0}MB");
        assert_eq!(without_unit("0", "312\u{a0}GB"), "0");
    }
}
