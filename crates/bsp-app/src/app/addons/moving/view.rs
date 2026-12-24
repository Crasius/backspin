//! "Move clips" in Settings, Storage: what it shows ([`of`], built with the places while a settings
//! page shows) and what the user asks of it ([`run`]).
//!
//! - **The plan** counts the clips a move would take ([`Facts::moves`]) and the room they need: the
//!   clips the second place is not recorded to hold. The recorded ones are named: the move only
//!   checks them there. With the delete, a first place that says it may not delete takes no move. A place that says its space must have that room; one
//!   that does not is named, because then only its own refusal tells. Nothing is counted before
//!   the library read the clips.
//! - **A move** says one thing at a time: why it holds or waits, else what it does with the clip on
//!   its way. The clips that failed follow, the latest [`FAILED_SHOWN`] with their reasons.

use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use egui::Context;
use ui_library::logic::upload;
use ui_library::logic::words::title;
use ui_settings::{MoveAsked, MoveLine, MovePlan, MoveRun, Moving, PlaceTone, Standing};

use super::super::link::LinkState;
use super::super::ui::places::{places, size};
use super::gate::{Fix, free_in, name_of, place_name};
use super::holds;
use super::run::{Run, UNREAD};
use super::step::{Facts, Place, Step};
use crate::app::App;

/// Failed clips the card names (our own); it counts the others.
const FAILED_SHOWN: usize = 3;

/// What the user picked for the next move; a place that is not on any more gives way.
#[derive(Default)]
pub struct Choice {
    from: Option<AddonId>,
    to: Option<AddonId>,
    delete: bool,
}

/// The clips a move takes, oldest first.
struct Load {
    clips: Vec<ClipId>,
    bytes: u64,
    /// The clips recorded in the second place already.
    recorded: usize,
    /// The bytes that are not in the second place yet.
    new_bytes: u64,
}

/// What the card shows now; `None` without two places that are on and without a move.
pub fn of(app: &App) -> Option<Moving> {
    if let Some(run) = &app.moves.run {
        return Some(Moving::Run(shown(app, run)));
    }
    let places = on(app);
    let (from, to) = picked(app, &places)?;
    Some(Moving::Plan(plan(app, places, (from, to))))
}

/// The places that are on, in the order of their names.
fn on(app: &App) -> Vec<(AddonId, String)> {
    let is_on = |place: &ui_settings::Place| matches!(place.standing, Standing::On(_));
    let places = places(app).into_iter().filter(is_on);
    places.map(|place| (place.id, place.name)).collect()
}

/// The two places of the next move in `places`: the user's, else the place with the most clips to
/// move and the first other one.
fn picked(app: &App, places: &[(AddonId, String)]) -> Option<(usize, usize)> {
    let at = |id: &Option<AddonId>| places.iter().position(|(place, _)| Some(place) == id.as_ref());
    let holds = |at: &usize| {
        let entries = app.library.entries().iter();
        let id = places.get(*at).map(|(id, _)| id);
        entries.filter(|entry| entry.sidecar.copies.iter().any(|c| Some(&c.addon) == id)).count()
    };
    let from = at(&app.moves.choice.from);
    let from = from.or_else(|| (0..places.len()).rev().max_by_key(holds))?;
    let to = at(&app.moves.choice.to).filter(|to| *to != from);
    let to = to.or_else(|| (0..places.len()).find(|at| *at != from))?;
    Some((from, to))
}

fn load(app: &App, (from, to): (&AddonId, &AddonId)) -> Load {
    let mut clips = Vec::new();
    let (mut recorded, mut bytes, mut new_bytes) = (0, 0_u64, 0_u64);
    for entry in app.library.entries() {
        let is_here = app.library.is_here(entry.id);
        let facts = Facts::of(entry, is_here, (from.as_str(), to.as_str()));
        if !facts.moves() {
            continue;
        }
        clips.push((entry.sidecar.created, entry.id));
        bytes = bytes.saturating_add(entry.size.as_bytes());
        if facts.is_in_y() {
            recorded += 1;
        } else {
            new_bytes = new_bytes.saturating_add(entry.size.as_bytes());
        }
    }
    clips.sort_unstable();
    Load { clips: clips.into_iter().map(|(_, id)| id).collect(), recorded, bytes, new_bytes }
}

fn plan(app: &App, places: Vec<(AddonId, String)>, (from, to): (usize, usize)) -> MovePlan {
    let delete = app.moves.choice.delete;
    let mut plan = MovePlan {
        places,
        from,
        to,
        is_delete: delete,
        amount: "Reading your clips\u{2026}".to_owned(),
        can_start: false,
        warning: None,
        question: Vec::new(),
    };
    if app.library.is_loading() {
        return plan;
    }
    let (Some((x, x_name)), Some((y, y_name))) = (plan.places.get(from), plan.places.get(to))
    else {
        return plan;
    };
    let load = load(app, (x, y));
    if load.clips.is_empty() {
        plan.amount = format!("No clips to move from {x_name}");
        return plan;
    }
    let amount = format!("{}, {}", clips(load.clips.len()), size(load.bytes));
    let trouble = trouble(app, (x, x_name), (y, y_name), &load);
    let can_start = trouble.is_none();
    let unread = app.moves.is_unread.then(|| UNREAD.to_owned());
    let warning = trouble.or(unread).or_else(|| note(app, (y, y_name), &load));
    let question = vec![
        format!("Move {} to {y_name}?", clips(load.clips.len())),
        format!(
            "Each copy in {x_name} is deleted for good once {y_name} has a checked copy of the clip."
        ),
    ];
    MovePlan { amount, can_start, warning, question, ..plan }
}

/// Why the move of `load` from the place `x` to the place `y` cannot start.
fn trouble(
    app: &App,
    (x, x_name): (&AddonId, &str),
    (y, y_name): (&AddonId, &str),
    load: &Load,
) -> Option<String> {
    let is_ready = |id: &AddonId| {
        app.addons.link(id.as_str()).map(|link| link.state()) == Some(LinkState::Ready)
    };
    if let Some((_, name)) = [(x, x_name), (y, y_name)].into_iter().find(|(id, _)| !is_ready(id)) {
        return Some(format!("{name} isn't running."));
    }
    let may_delete = app.addons.status(x.as_str()).and_then(|status| status.can_delete);
    if app.moves.choice.delete && may_delete == Some(false) {
        return Some(format!(
            "Backspin may not delete in {x_name}, so its copies can't go. Keep them, or give it \
             the right to delete."
        ));
    }
    let free = app.addons.status(y.as_str()).as_ref().and_then(free_in)?;
    (free < load.new_bytes).then(|| {
        let (free, needs) = (size(free), size(load.new_bytes));
        format!("Too little space: {y_name} has {free} free, and this needs {needs}.")
    })
}

/// What the user should know of the move of `load` to the place `y` before it starts.
fn note(app: &App, (y, y_name): (&AddonId, &str), load: &Load) -> Option<String> {
    let recorded = (load.recorded > 0).then(|| {
        let are = if load.recorded == 1 { "is" } else { "are" };
        format!(
            "{} {are} in {y_name} already. Backspin checks that and copies only what is missing.",
            clips(load.recorded)
        )
    });
    let is_unsaid = app.addons.status(y.as_str()).as_ref().and_then(free_in).is_none();
    let space = (is_unsaid && load.new_bytes > 0).then(|| {
        let needs = size(load.new_bytes);
        format!("{y_name} doesn't say how much space it has. This needs {needs}.")
    });
    let notes: Vec<String> = [recorded, space].into_iter().flatten().collect();
    (!notes.is_empty()).then(|| notes.join(" "))
}

fn shown(app: &App, run: &Run) -> MoveRun {
    let names = [&run.from, &run.to].map(|id| name_of(&app.addons, id));
    #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
    let fraction = if run.bytes == 0 { 1.0 } else { run.done_bytes as f32 / run.bytes as f32 };
    let mut lines = Vec::new();
    lines.push(state(app, run));
    if app.moves.waits.is_some() && !run.stopping {
        // The wait's own button is taken by its fix; the way out of the move stays.
        if lines.iter().any(|line| line.fix.as_ref().is_some_and(|fix| fix.2 != MoveAsked::Stop)) {
            lines.push(MoveLine { words: left(run), tone: PlaceTone::Quiet, fix: Some(stop()) });
        }
    } else if run.held.is_some() || (run.ended && has_more(run)) {
        let fix = Some(if run.ended { close() } else { stop() });
        let words = if run.ended && run.waiting.is_empty() && run.current.is_none() {
            "What was not moved stays where it is.".to_owned()
        } else {
            left(run)
        };
        lines.push(MoveLine { words, tone: PlaceTone::Quiet, fix });
    }
    lines.extend(left_here(app, run));
    for failed in run.failed.iter().rev().take(FAILED_SHOWN) {
        let words = format!("\u{201c}{}\u{201d}: {}", failed.title, failed.reason);
        lines.push(MoveLine { words, tone: PlaceTone::Warning, fix: None });
    }
    let more = run.failed.len().saturating_sub(FAILED_SHOWN);
    if more > 0 {
        let words = format!("{} more were not moved.", clips(more));
        lines.push(MoveLine { words, tone: PlaceTone::Warning, fix: None });
    }
    MoveRun {
        title: format!("{} of {} moved", number(run.done), clips(run.clips)),
        places: names.join(" to "),
        fraction,
        amount: format!("{} of {}", size(run.done_bytes), size(run.bytes)),
        lines,
    }
}

/// The videos a move that ended fetched and could not take off this PC again: "Close" forgets that
/// they were the move's, so the card names them before.
fn left_here(app: &App, run: &Run) -> Option<MoveLine> {
    let here = run.fetched.iter().filter(|clip| run.ended && app.library.is_here(**clip));
    let names: Vec<String> = here
        .filter_map(|clip| app.library.entry(*clip))
        .map(|entry| format!("\u{201c}{}\u{201d}", title(&entry.sidecar)))
        .collect();
    let (shown, more) = names.split_at(names.len().min(FAILED_SHOWN));
    let more = (!more.is_empty()).then(|| format!(" and {} more", number(more.len())));
    let words = format!(
        "Fetched for the move and still on this PC: {}{}.",
        shown.join(", "),
        more.unwrap_or_default()
    );
    (!names.is_empty()).then_some(MoveLine { words, tone: PlaceTone::Warning, fix: None })
}

fn has_more(run: &Run) -> bool {
    !run.failed.is_empty() || !run.waiting.is_empty() || run.current.is_some()
}

/// How many clips wait.
fn left(run: &Run) -> String {
    let left = run.waiting.len() + run.failed.len() + usize::from(run.current.is_some());
    if left == 1 {
        "1 clip is left.".to_owned()
    } else {
        format!("{} clips are left.", number(left))
    }
}

fn close() -> (&'static str, String, MoveAsked) {
    ("Close", "Close the move".to_owned(), MoveAsked::Close)
}

fn stop() -> (&'static str, String, MoveAsked) {
    ("Stop", "Stop moving clips".to_owned(), MoveAsked::Stop)
}

/// The first line: what the move does, or why not, with the button that fits.
fn state(app: &App, run: &Run) -> MoveLine {
    let line = |words: String, tone, fix| MoveLine { words, tone, fix };
    let go_on =
        |label: &'static str| Some((label, format!("{label}: move clips"), MoveAsked::Continue));
    let (quiet, warning) = (PlaceTone::Quiet, PlaceTone::Warning);
    if run.ended {
        return if !run.waiting.is_empty() || run.current.is_some() {
            line(
                "Stopped. The clips that are left stay where they are.".to_owned(),
                quiet,
                go_on("Continue"),
            )
        } else if run.failed.is_empty() {
            line("Every clip is moved.".to_owned(), PlaceTone::Good, Some(close()))
        } else {
            let words = format!("{} not moved.", were(run.failed.len()));
            line(words, warning, go_on("Try again"))
        };
    }
    if let Some(why) = &run.held {
        return line(why.clone(), warning, go_on("Continue"));
    }
    if let Some(wait) = &app.moves.waits {
        let fix = match &wait.fix {
            Some(Fix::StartAgain(id)) => {
                let name = format!("Start again {}", name_of(&app.addons, id));
                Some(("Start again", name, MoveAsked::StartAgain(id.clone())))
            }
            Some(Fix::StartRecorder) => {
                Some(("Start", "Start the recorder".to_owned(), MoveAsked::StartRecorder))
            }
            None if run.stopping => None,
            None => Some(stop()),
        };
        let tone = if wait.fix.is_some() || wait.is_trouble { warning } else { quiet };
        let words =
            if run.stopping { format!("Stopping. {}", wait.words) } else { wait.words.clone() };
        return line(words, tone, fix);
    }
    if run.stopping {
        return line("Stopping\u{2026}".to_owned(), quiet, None);
    }
    line(doing(app, run), quiet, Some(stop()))
}

fn were(count: usize) -> String {
    if count == 1 { "1 clip was".to_owned() } else { format!("{} clips were", number(count)) }
}

/// What the move does with the clip on its way.
fn doing(app: &App, run: &Run) -> String {
    let Some(clip) = run.current.filter(|clip| holds(app, *clip)) else {
        return "Starting\u{2026}".to_owned();
    };
    let name = app.library.entry(clip).map_or_else(String::new, |entry| title(&entry.sidecar));
    let (x, y) = (place_name(app, Place::X), place_name(app, Place::Y));
    let live = app.addons.live(&clip.to_string());
    let slot = live.as_ref().map(|on| &on.slot);
    let part = slot.and_then(|slot| slot.progress).map(|part| upload::percent(part.fraction()));
    let with_part = |words: String| match &part {
        Some(part) => format!("{words} {part}"),
        None => words,
    };
    match app.moves.way.step {
        Some(Step::Fetch(_)) => {
            with_part(format!("Getting \u{201c}{name}\u{201d} from {x}\u{2026}"))
        }
        Some(Step::Upload) => {
            use bsp_addon::message::Phase;
            // The add-on's own words for what holds the upload back ("Your storage is full.").
            let waits = slot.filter(|slot| slot.phase == Some(Phase::Waiting));
            match waits.and_then(|slot| slot.line.as_ref()) {
                Some(said) => format!("\u{201c}{name}\u{201d} waits: {}", said.text),
                None => with_part(format!("Copying \u{201c}{name}\u{201d} to {y}\u{2026}")),
            }
        }
        Some(Step::Prove) => format!("Checking \u{201c}{name}\u{201d} in {y}\u{2026}"),
        Some(Step::Delete) => format!("Deleting \u{201c}{name}\u{201d} from {x}\u{2026}"),
        Some(Step::Remove(_)) => {
            format!("Removing \u{201c}{name}\u{201d} from this PC again\u{2026}")
        }
        Some(Step::Done | Step::Nowhere) | None => {
            format!("Checking \u{201c}{name}\u{201d}\u{2026}")
        }
    }
}

/// Carries out what the user asked of the move.
pub fn run(app: &mut App, ctx: &Context, asked: MoveAsked) {
    match asked {
        MoveAsked::From(id) => {
            // Picking the other place turns the two around.
            if let Some((from, to)) = picked_ids(app)
                && to == id
            {
                app.moves.choice.to = Some(from);
            }
            app.moves.choice.from = Some(id);
        }
        MoveAsked::To(id) => {
            if let Some((from, to)) = picked_ids(app) {
                app.moves.choice.from = Some(if from == id { to } else { from });
            }
            app.moves.choice.to = Some(id);
        }
        MoveAsked::Delete(delete) => app.moves.choice.delete = delete,
        MoveAsked::Start => start(app),
        MoveAsked::Stop => {
            if let Some(run) = app.moves.run.as_mut().filter(|run| !run.ended) {
                run.stopping = true;
                run.held = None;
                app.moves.unsaved = true;
            }
        }
        MoveAsked::Continue => {
            if let Some(run) = &mut app.moves.run {
                run.go_on();
                app.moves.unsaved = true;
            }
        }
        MoveAsked::Close => {
            if let Some(ended) = app.moves.run.take_if(|run| run.ended) {
                // The first place is empty now; the card goes on with the user's own pick.
                app.moves.choice =
                    Choice { from: Some(ended.from), to: Some(ended.to), delete: ended.delete };
                app.moves.unsaved = true;
            }
        }
        MoveAsked::StartAgain(id) => app.addons.restart(id.as_str()),
        MoveAsked::StartRecorder => app.link.start_recorder(),
    }
    ctx.request_repaint();
}

fn picked_ids(app: &App) -> Option<(AddonId, AddonId)> {
    let places = on(app);
    let (from, to) = picked(app, &places)?;
    Some((places.get(from)?.0.clone(), places.get(to)?.0.clone()))
}

/// Starts the move the card shows, if it still can.
fn start(app: &mut App) {
    let Some(Moving::Plan(plan)) = of(app).filter(|_| app.moves.run.is_none()) else { return };
    if !plan.can_start {
        return;
    }
    let Some((from, to)) = picked_ids(app) else { return };
    let load = load(app, (&from, &to));
    app.moves.in_a_row = 0;
    app.moves.is_unread = false;
    app.moves.unsaved = true;
    app.moves.run = Some(Run {
        from,
        to,
        delete: plan.is_delete,
        clips: load.clips.len(),
        bytes: load.bytes,
        done: 0,
        done_bytes: 0,
        waiting: load.clips.into(),
        current: None,
        fetched: Vec::new(),
        failed: Vec::new(),
        held: None,
        stopping: false,
        ended: false,
    });
}

/// "1 clip", "1,290 clips".
pub fn clips(count: usize) -> String {
    if count == 1 { "1 clip".to_owned() } else { format!("{} clips", number(count)) }
}

/// A count with its thousands apart: "1,290".
pub fn number(count: usize) -> String {
    let digits = count.to_string();
    let mut words = String::new();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            words.push(',');
        }
        words.push(digit);
    }
    words
}
