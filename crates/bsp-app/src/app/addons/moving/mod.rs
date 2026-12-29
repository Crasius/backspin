//! Moving the clips of one storage place to another: the user picks two places that are on, and
//! the app takes the clips one after another through jobs the add-ons already have, so no add-on
//! knows the other one and every pair of places works.
//!
//! | Step | Who | What |
//! |---|---|---|
//! | Getting the video | the place the clips leave ([`FETCH_VIDEO`]) | only where the video is not on this PC |
//! | Copying | the place they go to ([`UPLOAD_NOW`]) | done once the clip's sidecar names a checked copy there |
//! | Checking the copy | the place they go to ([`CHECK_COPY`]) | directly before a delete, and for a copy that was recorded before the move |
//! | Deleting | the place they leave ([`DELETE_REMOTE`]) | only when the user chose it |
//! | Removing | the place they go to ([`REMOVE_FROM_PC`]) | only a video the move fetched |
//!
//! - **The clips' files decide** (`step`): before every step a worker reads the clip from the disk
//!   (`run::look`) and picks what comes next, so nothing is done on a remembered success, and a
//!   move that goes on after a crash repeats nothing. What the files do not tell is on the disk
//!   before it matters (`run`).
//! - **The check** (`check`) asks the second place at that moment, on the folder, bucket or account
//!   it has now, whether it holds the copy that is recorded. Its yes counts for the step that
//!   follows at once; whatever holds the move back in between ends it. Its no sends the clip up
//!   again. No answer is neither: nothing is deleted and nothing goes up again, the card says why,
//!   and the move asks again after [`check::ASK_AGAIN`] s.
//! - **One step at a time** ([`Doing`]): the worker's look, an add-on's job or an upload. The end
//!   of each comes with an event: the task's wake, the job's [`Note`], the add-on's slots. A place
//!   that is switched off ends its job without one ([`knows_job`](crate::app::addons::Addons::knows_job)).
//! - **An upload** runs on after its job answered. Only slots the add-on pushed after that answer
//!   count ([`follow_upload`]): a failed one fails the clip, a clip that is done or gone from the
//!   slots is looked at, and the copy in its sidecar proves it.
//! - **A clip that fails** is put away (a video the move fetched leaves this PC again, and the place
//!   it did not leave may keep it by its own rules) and noted with its reason; the next one
//!   follows. [`IN_A_ROW`] failures one after another are the places' trouble, not the clips': the
//!   move holds until the user goes on.
//! - **A game** interrupts a fetch and an upload; the step starts again after it. The other jobs
//!   are short and end by themselves, and nothing new starts (`gate`).
//! - **Stop** interrupts them too and puts the clip away; a clip past its upload goes to its end.
//!   Putting a clip away needs only the place on whose word its video leaves this PC
//!   ([`Way::needs`]), and a clip whose video the move did not fetch needs none.
//! - **The place the clips left** does not upload them again by itself: the look that decides on
//!   the delete writes `Sidecar::moved_from` first.
//! - **A clip on its way** is the move's alone ([`holds`]): no trim and no re-encode starts on it, it
//!   is not renamed or deleted (`writes`), and the move passes over a clip one of them works on. The
//!   storage add-ons' own rules leave it alone too (`bsp_store::library::clip_move`), so a video that was
//!   on this PC before the move stays there.

mod check;
mod gate;
mod run;
mod step;
pub mod view;
pub mod writes;

use std::time::Duration;

use bsp_i18n::{Kept, kept, t, text};
use bsp_ipc::storage::message::Phase;
use bsp_ipc::storage::message::action::{
    CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use bsp_model::ids::ClipId;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use egui::Context;
use ui_base::runtime::{Task, TaskPoll};
use ui_library::Library;
use ui_library::logic::words::title;
use ui_settings::FreeSpace;

use self::gate::{Wait, addon_of, is_ready, place_name, place_of, status_of};
use self::run::{Failed, Look, Looked, Run, Unable};
use self::step::{Case, Place, Step};
use super::link::Note;
use crate::app::App;
use crate::app::parts::Parts;
use crate::app::retention::{Recorder, Seen};

/// Clips that fail one after another before the move holds (our own).
const IN_A_ROW: u8 = 3;
/// Seconds before a delete or a removal that failed is tried once more (our own: the file or the
/// line may be free again).
const AGAIN_AFTER: f64 = 10.0;

/// The app's move of clips (module doc).
pub struct Moves {
    run: Option<Run>,
    paths: AppPaths,
    /// The clip on its way, for the workers that write next to clips (`writes`).
    held: writes::Held,
    /// The move the last start left could not be read: a toast says so once, the card until the
    /// next move starts.
    is_unread: bool,
    is_told: bool,
    free: FreeSpace,
    /// `run` changed since a worker last wrote it.
    unsaved: bool,
    doing: Doing,
    /// What the move knows of the clip on its way beside its files.
    way: Way,
    in_a_row: u8,
    /// What the gate saw of games.
    seen: Seen,
    /// The second try of a step waits until this input time.
    again_at: Option<f64>,
    /// The jobs an interruption leaves: their ends are no toasts.
    quiet: Vec<u64>,
    /// Why nothing starts, for the settings.
    waits: Option<Wait>,
    choice: view::Choice,
}

enum Doing {
    Idle,
    Working(Task<Worked>),
    /// An add-on's job for `step`; `is_cut` once the move interrupted it.
    Asked {
        job: u64,
        step: Step,
        is_cut: bool,
    },
    /// The upload that job `job` asked for (module doc, An upload): how many slots the add-on had
    /// pushed when the job answered, and when they were looked at last.
    Uploading {
        job: u64,
        answered: Option<u64>,
        looked: u64,
    },
}

enum Worked {
    Looked(Box<Result<Looked, Unable>>),
    Saved(Result<(), Kept>),
}

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts of the clip on its way")]
struct Way {
    /// The step that ended well last: the same again means that it changed nothing.
    ended: Option<Step>,
    /// The step under way, for the settings' line.
    step: Option<Step>,
    /// What the second place answered about its copy, and whether the clip went up in this run of
    /// the app (`step::Case`).
    is_proven: bool,
    is_absent: bool,
    is_uploaded: bool,
    /// Why the second place gave no answer about its copy.
    unanswered: Option<Kept>,
    /// The place the next step waits for while the clip is put away.
    needs: Option<Place>,
    is_second_try: bool,
    gives_up: Option<GivesUp>,
    /// The stage let go of the clip for a delete or a removal.
    is_released: bool,
}

/// Why the clip on its way is put away.
enum GivesUp {
    /// It failed, for this reason.
    Failed(Kept),
    /// The user stopped the move: the clip waits as before.
    Stopped,
}

impl Moves {
    /// The move the last start of the app left, if any; from now on the writes of `parts` leave the
    /// clip on its way alone (`writes`).
    pub fn new(parts: &mut Parts) -> Self {
        let (paths, free) = (parts.paths.clone(), parts.free_space);
        let (run, is_unread) = run::load(&paths.clip_move_file());
        let held = writes::Held::guarding(parts);
        held.set(run.as_ref().and_then(|run| run.current));
        Self {
            run,
            paths,
            held,
            is_unread,
            is_told: false,
            free,
            unsaved: false,
            doing: Doing::Idle,
            way: Way::default(),
            in_a_row: 0,
            seen: Seen::NoGame,
            again_at: None,
            quiet: Vec::new(),
            waits: None,
            choice: view::Choice::default(),
        }
    }

    /// Names the clips that were not moved again, in the language in use now.
    pub fn retitle(&mut self, library: &Library) {
        for failed in self.run.iter_mut().flat_map(|run| &mut run.failed) {
            if let Some(entry) = library.entry(failed.clip) {
                failed.title = title(&entry.sidecar);
            }
        }
    }

    /// The move while it goes on by itself.
    fn going(&mut self) -> Option<&mut Run> {
        self.run.as_mut().filter(|run| !run.ended && run.held.is_none())
    }

    fn clip(&self) -> Option<ClipId> {
        self.run.as_ref()?.current
    }

    fn is_stopping(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.stopping)
    }

    /// Whether the clip on its way is only put away.
    fn is_putting_away(&self) -> bool {
        self.is_stopping() || self.way.gives_up.is_some()
    }

    /// Whether the move fetched the video of the clip on its way.
    fn is_fetched(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.current.is_some_and(|c| run.fetched.contains(&c)))
    }
}

/// Whether the move works on `clip` now (module doc).
pub fn holds(app: &App, clip: ClipId) -> bool {
    app.moves.clip() == Some(clip)
}

/// Once a pass: what a worker found, the upload under way, and the next step (module doc).
pub fn follow(app: &mut App, ctx: &Context) {
    if app.moves.is_unread && !std::mem::replace(&mut app.moves.is_told, true) {
        let now = ctx.input(|input| input.time);
        app.toasts.warning(now, run::UNREAD.get(), None);
    }
    take_worked(app, ctx);
    go(app, ctx);
    app.moves.held.set(app.moves.clip());
    save(app);
}

/// The move's part of a pass after the workers' answers.
fn go(app: &mut App, ctx: &Context) {
    if app.moves.going().is_none() {
        app.moves.waits = None;
        app.moves.way.is_proven = false;
        return;
    }
    if Recorder::of(&app.link) == Recorder::Game || app.moves.is_stopping() {
        interrupt(app);
    }
    follow_upload(app);
    follow_job(app);
    if matches!(app.moves.doing, Doing::Idle) && !stop_now(app) {
        advance(app, ctx);
    }
}

/// Starts what comes next, unless something holds the move back (`gate`).
fn advance(app: &mut App, ctx: &Context) {
    if app.moves.way.gives_up.is_some() && !app.moves.is_fetched() {
        // Only the clip's own file is left to see to: no place and no game is waited for.
        app.moves.waits = app.library.is_loading().then(gate::reading);
        if app.moves.waits.is_none() {
            look(app, ctx);
        }
        return;
    }
    app.moves.waits = gate::waits(app, ctx);
    if let Some(wait) = &app.moves.waits {
        app.moves.way.is_proven = false;
        // A place that does not run may never come back: a stop does not wait for it.
        if wait.is_place && app.moves.is_stopping() {
            let words = kept!("moves.stays", why = &wait.words);
            record(app, ctx, words);
            end(app, ctx);
        }
        return;
    }
    let now = ctx.input(|input| input.time);
    // A stop does not wait for an answer that did not come: the look puts the clip away.
    let is_cut = app.moves.is_stopping() && app.moves.way.unanswered.is_some();
    let left = app.moves.again_at.map(|at| at - now).filter(|left| *left > 0.0 && !is_cut);
    if let Some(left) = left {
        app.moves.way.is_proven = false;
        app.moves.waits = check::unanswered(app);
        return ctx.request_repaint_after(Duration::from_secs_f64(left));
    }
    app.moves.again_at = None;
    next(app, ctx);
}

/// Ends a stopped move at once when no clip is on its way; whether it did. One whose video the move
/// did not fetch is put away in any case, whatever its next step was.
fn stop_now(app: &mut App) -> bool {
    let Some(run) = app.moves.going().filter(|run| run.stopping) else { return false };
    if run.current.is_some() {
        if !app.moves.is_fetched() {
            app.moves.way.gives_up.get_or_insert(GivesUp::Stopped);
        }
        return false;
    }
    run.ended = true;
    run.stopping = false;
    app.moves.unsaved = true;
    app.moves.waits = None;
    true
}

/// Writes the move down when it changed and no other task of it runs, so two writes never race.
fn save(app: &mut App) {
    if !app.moves.unsaved || !matches!(app.moves.doing, Doing::Idle) {
        return;
    }
    app.moves.unsaved = false;
    let (run, file) = (app.moves.run.clone(), app.moves.paths.clip_move_file());
    let saved = move || Worked::Saved(run::save(&file, run.as_ref()));
    app.moves.doing = Doing::Working(app.background.spawn(saved));
}

/// The next clip or the next step of the one on its way: a look at its files.
fn next(app: &mut App, ctx: &Context) {
    let Some(run) = &app.moves.run else { return };
    if run.current.is_none() {
        if run.waiting.is_empty() {
            return end(app, ctx);
        }
        let Some(at) = run.waiting.iter().position(|clip| !is_busy(app, *clip)) else {
            app.moves.waits = Some(gate::wait(t!("moves.clips_busy")));
            return;
        };
        app.moves.way = Way::default();
        app.moves.unsaved = true;
        if let Some(run) = &mut app.moves.run {
            run.current = run.waiting.remove(at);
        }
    }
    look(app, ctx);
}

/// Whether another part of the app works on `clip` (module doc, A clip on its way).
fn is_busy(app: &App, clip: ClipId) -> bool {
    app.trims.works_on(clip)
        || app.recodes.works_on(clip)
        || app.library.is_pending(clip)
        || app.addons.job_on(&clip.to_string()).is_some()
}

fn look(app: &mut App, ctx: &Context) {
    let Some(clip) = app.moves.clip() else { return };
    let Some(video) = app.library.entry(clip).map(|entry| entry.video_path.clone()) else {
        if let Some(run) = &mut app.moves.run {
            run.fetched.retain(|held| *held != clip);
        }
        return record(app, ctx, text!("moves.gone").into());
    };
    let Some(run) = app.moves.run.clone() else { return };
    let (way, paths) = (&app.moves.way, &app.moves.paths);
    let case = Case {
        fetched: run.fetched.contains(&clip),
        delete: run.delete,
        proven: way.is_proven,
        absent: way.is_absent,
        uploaded: way.is_uploaded,
        gives_up: way.gives_up.is_some(),
    };
    let (file, cache) = (paths.clip_move_file(), paths.addon_dir(&run.from));
    let look = Look { run, file, clip, video, case, cache, free: app.moves.free };
    app.moves.unsaved = false;
    let looked = move || Worked::Looked(Box::new(run::look(look)));
    app.moves.doing = Doing::Working(app.background.spawn(looked));
}

/// What the worker found, once it is done.
fn take_worked(app: &mut App, ctx: &Context) {
    let Doing::Working(task) = &mut app.moves.doing else { return };
    let worked = match task.poll() {
        TaskPoll::Pending => return,
        TaskPoll::Done(worked) => worked,
        TaskPoll::Lost => {
            let why = text!("moves.unlooked").into();
            Worked::Looked(Box::new(Err(Unable::Move(why))))
        }
    };
    app.moves.doing = Doing::Idle;
    match worked {
        Worked::Looked(looked) => match *looked {
            Ok(Looked { run: written, step, entry }) => {
                if let Some(run) = &mut app.moves.run {
                    run.fetched = written.fetched;
                }
                act(app, ctx, step, entry.as_ref());
            }
            Err(Unable::Clip(why)) => fail(app, ctx, why),
            Err(Unable::Move(why)) => hold(app, ctx, why),
        },
        Worked::Saved(Ok(())) => {}
        // A move that ended has nothing left to lose.
        Worked::Saved(Err(why)) if app.moves.going().is_none() => {
            tracing::warn!("{}", why.source());
        }
        Worked::Saved(Err(why)) => hold(app, ctx, why),
    }
}

/// Takes `step` for the clip on its way, which `entry` is.
fn act(app: &mut App, ctx: &Context, step: Step, entry: Option<&ClipEntry>) {
    let is_job = !matches!(step, Step::Done | Step::Nowhere);
    let is_ready = !is_job || is_ready(app, place_of(step));
    let is_out = match step {
        Step::Fetch(_) | Step::Upload => true,
        Step::Prove => !is_ready || app.moves.way.unanswered.is_some(),
        Step::Delete => !is_ready,
        _ => false,
    };
    if app.moves.is_stopping() && is_out {
        app.moves.way.gives_up = Some(GivesUp::Stopped);
        return;
    }
    // The gate waits for the place, and the look after it comes to the same step.
    app.moves.way.needs = (!is_ready).then(|| place_of(step));
    // So it does for a game that started meanwhile.
    if !is_ready || (is_job && Recorder::of(&app.link) != Recorder::NoGame) {
        app.moves.way.is_proven = false;
        return;
    }
    if app.moves.way.ended == Some(step) {
        let name = place_name(app, place_of(step));
        let why = match step {
            Step::Upload => kept!("moves.unproven", name = name),
            Step::Fetch(_) => kept!("moves.unfetched", name = name),
            _ => kept!("moves.unchanged", name = name),
        };
        return fail(app, ctx, why);
    }
    app.moves.way.step = Some(step);
    match step {
        Step::Fetch(size) => {
            let status = status_of(app, Place::Y);
            match gate::too_full(&place_name(app, Place::Y), status.as_ref(), size) {
                Some(why) => hold(app, ctx, why),
                None => ask(app, ctx, FETCH_VIDEO, step),
            }
        }
        Step::Upload => ask(app, ctx, UPLOAD_NOW, step),
        Step::Prove => ask(app, ctx, CHECK_COPY, step),
        Step::Delete => ask(app, ctx, DELETE_REMOTE, step),
        Step::Remove(_) => ask(app, ctx, REMOVE_FROM_PC, step),
        Step::Done => done(app, ctx, entry),
        Step::Nowhere => {
            let name = place_name(app, Place::X);
            fail(app, ctx, kept!("moves.nowhere", name = name));
        }
    }
}

/// Asks the add-on of `step` for `action` on the clip on its way.
fn ask(app: &mut App, ctx: &Context, action: &str, step: Step) {
    let Some(run) = &app.moves.run else { return };
    let addon = addon_of(run, place_of(step)).clone();
    let Some(clip) = run.current else { return };
    if matches!(step, Step::Delete | Step::Remove(_)) {
        // What plays or was loaded ahead holds the file or the copy that goes.
        app.stage.let_go(clip);
        app.moves.way.is_released |= app.stage.release(clip);
    }
    match app.addons.start(addon.as_str(), action, Some(clip.to_string())) {
        Ok(job) if step == Step::Upload => {
            app.moves.doing = Doing::Uploading { job, answered: None, looked: 0 };
        }
        Ok(job) => app.moves.doing = Doing::Asked { job, step, is_cut: false },
        Err(why) => {
            reopen(app, step, false);
            job_failed(app, ctx, step, why);
        }
    }
}

/// Ends a fetch or an upload under way for a game or a stop: the clip stays on its way, and the
/// next look starts the step again or puts the clip away.
fn interrupt(app: &mut App) {
    let Some(run) = &app.moves.run else { return };
    match &mut app.moves.doing {
        Doing::Asked { job, step: Step::Fetch(_), is_cut } if !*is_cut => {
            *is_cut = true;
            app.addons.cancel(run.from.as_str(), *job);
        }
        Doing::Uploading { job, answered, .. } => {
            if answered.is_none() {
                app.moves.quiet.push(*job);
            }
            let clip = run.current.map(|clip| clip.to_string());
            match app.addons.start(run.to.as_str(), STOP_UPLOAD, clip) {
                Ok(job) => app.moves.quiet.push(job),
                Err(why) => {
                    tracing::info!("The upload of a moved clip was not stopped: {}", why.source());
                }
            }
            app.moves.doing = Doing::Idle;
        }
        _ => {}
    }
}

/// Goes on when the add-on's job will never answer: the place was switched off while it ran. The
/// gate says so, and the look after it decides by the clip's files.
fn follow_job(app: &mut App) {
    let Doing::Asked { job, step, .. } = &app.moves.doing else { return };
    let (job, step) = (*job, *step);
    let Some(run) = &app.moves.run else { return };
    if !app.addons.knows_job(addon_of(run, place_of(step)).as_str(), job) {
        app.moves.doing = Doing::Idle;
        app.library.refresh(&app.background);
        reopen(app, step, false);
    }
}

/// The upload under way, by the slots its add-on pushed since the job answered (module doc).
fn follow_upload(app: &mut App) {
    if matches!(app.moves.doing, Doing::Uploading { .. }) && !is_ready(app, Place::Y) {
        // The gate says so, and the step starts again once the place is back.
        app.moves.doing = Doing::Idle;
    }
    let Doing::Uploading { answered: Some(answered), looked, .. } = &mut app.moves.doing else {
        return;
    };
    let Some(run) = &app.moves.run else { return };
    let Some(link) = app.addons.link(run.to.as_str()) else { return };
    let board = link.board();
    if board.slots_seen <= *answered || board.slots_seen == *looked {
        return;
    }
    *looked = board.slots_seen;
    let clip = run.current.map(|clip| clip.to_string());
    let slot = board.slots.iter().find(|slot| Some(&slot.clip) == clip.as_ref()).cloned();
    drop(board);
    match slot.as_ref().and_then(|slot| slot.phase) {
        Some(Phase::Queued | Phase::Going | Phase::Waiting) => {}
        Some(Phase::Failed) => {
            let said = slot.and_then(|slot| slot.line);
            let why = said.map_or_else(|| text!("upload_failed").into(), |line| line.text.into());
            app.moves.doing = Doing::Idle;
            app.moves.way.gives_up = Some(GivesUp::Failed(why));
        }
        Some(Phase::Done) | None => {
            app.moves.doing = Doing::Idle;
            let way = &mut app.moves.way;
            (way.ended, way.is_uploaded, way.is_absent) = (Some(Step::Upload), true, false);
        }
    }
}

/// Takes `note` when it ends a job of the move; whether it did.
pub fn on_note(app: &mut App, ctx: &Context, note: &Note) -> bool {
    let Note::Finished { job: number, result, slots, .. } = note else { return false };
    if let Some(at) = app.moves.quiet.iter().position(|quiet| quiet == number) {
        app.moves.quiet.swap_remove(at);
        return true;
    }
    match &mut app.moves.doing {
        Doing::Uploading { job, answered, .. } if job == number => match result {
            Ok(_) => *answered = Some(*slots),
            Err(why) => {
                app.moves.doing = Doing::Idle;
                job_failed(app, ctx, Step::Upload, why.clone());
            }
        },
        Doing::Asked { job, step: Step::Prove, .. } if job == number => {
            app.moves.doing = Doing::Idle;
            check::answered(app, ctx, result);
        }
        Doing::Asked { job, step, is_cut } if job == number => {
            let (step, is_cut) = (*step, *is_cut);
            app.moves.doing = Doing::Idle;
            app.library.refresh(&app.background);
            reopen(app, step, result.is_ok());
            match result {
                Ok(_) => {
                    app.moves.way.ended = Some(step);
                    app.moves.way.is_second_try = false;
                }
                Err(_) if is_cut => {}
                Err(why) => job_failed(app, ctx, step, why.clone()),
            }
        }
        _ => return false,
    }
    true
}

/// Opens the clip on the stage again, when `ask` took it off for `step`.
fn reopen(app: &mut App, step: Step, is_ok: bool) {
    let Some(clip) = app.moves.clip().filter(|_| app.moves.way.is_released) else { return };
    app.moves.way.is_released = false;
    let left = is_ok && matches!(step, Step::Remove(_));
    app.trims.open_again(clip, app.library.is_here(clip) && !left);
}

/// The job of `step` failed: an add-on that went is the gate's to say, a delete or a removal gets
/// a second try, and anything else fails the clip.
fn job_failed(app: &mut App, ctx: &Context, step: Step, why: Kept) {
    if !is_ready(app, place_of(step)) {
        return;
    }
    let is_short = matches!(step, Step::Delete | Step::Remove(_));
    if is_short && !std::mem::replace(&mut app.moves.way.is_second_try, true) {
        let now = ctx.input(|input| input.time);
        app.moves.again_at = Some(now + AGAIN_AFTER);
        return;
    }
    fail(app, ctx, why);
}

/// The clip on its way cannot go, for the reason `why`: it is put away first. One that cannot be
/// put away either keeps both reasons.
fn fail(app: &mut App, ctx: &Context, why: Kept) {
    let stays = app.moves.is_fetched();
    let words = match app.moves.way.gives_up.take() {
        Some(GivesUp::Failed(first)) if stays => {
            kept!("moves.failed_stays", first = &first, why = &why)
        }
        Some(GivesUp::Failed(first)) => kept!("moves.failed_then", first = &first, why = &why),
        Some(GivesUp::Stopped) if stays => kept!("moves.stays", why = &why),
        Some(GivesUp::Stopped) => why,
        None => {
            app.moves.way = Way { gives_up: Some(GivesUp::Failed(why)), ..Way::default() };
            return;
        }
    };
    record(app, ctx, words);
}

/// Notes the clip on its way as failed, and holds the move after [`IN_A_ROW`].
fn record(app: &mut App, ctx: &Context, reason: Kept) {
    let Some(clip) = app.moves.clip() else { return };
    let entry = app.library.entry(clip);
    let title = entry.map_or_else(|| t!("a_clip").to_owned(), |entry| title(&entry.sidecar));
    tracing::info!("Clip {clip} was not moved: {}", reason.source());
    let Some(run) = &mut app.moves.run else { return };
    let in_a_row = kept!("moves.in_a_row", count = IN_A_ROW, reason = &reason);
    run.failed.push(Failed { clip, title, reason });
    run.current = None;
    app.moves.way = Way::default();
    app.moves.unsaved = true;
    app.moves.in_a_row += 1;
    if app.moves.in_a_row >= IN_A_ROW && !app.moves.is_stopping() {
        hold(app, ctx, in_a_row);
    }
}

/// Nothing goes on before the user says so, for the reason `why`.
fn hold(app: &mut App, ctx: &Context, why: Kept) {
    let now = ctx.input(|input| input.time);
    app.toasts.warning(now, t!("moves.held", why = &why), None);
    if let Some(run) = &mut app.moves.run {
        run.held = Some(why);
    }
    app.moves.in_a_row = 0;
    app.moves.unsaved = true;
}

/// Nothing is left to do for the clip on its way.
fn done(app: &mut App, ctx: &Context, entry: Option<&ClipEntry>) {
    let gives_up = std::mem::take(&mut app.moves.way).gives_up;
    if let Some(GivesUp::Failed(why)) = gives_up {
        return record(app, ctx, why);
    }
    let Some(run) = &mut app.moves.run else { return };
    let Some(clip) = run.current.take() else { return };
    app.moves.unsaved = true;
    if gives_up.is_some() {
        run.waiting.push_front(clip);
        return;
    }
    run.count(entry.map(|entry| entry.size).unwrap_or_default());
    app.moves.in_a_row = 0;
}

/// Every clip had its turn, or the user stopped the move.
fn end(app: &mut App, ctx: &Context) {
    let to = place_name(app, Place::Y);
    let now = ctx.input(|input| input.time);
    let Some(run) = &mut app.moves.run else { return };
    let was_stopped = std::mem::take(&mut run.stopping);
    run.ended = true;
    app.moves.unsaved = true;
    app.moves.waits = None;
    if was_stopped {
        return;
    }
    let (moved, left) = (run.done, run.failed.len());
    if left == 0 {
        app.toasts.success(now, t!("moves.done", moved, to = to), None);
    } else {
        app.toasts.warning(now, t!("moves.done_in_part", moved, to = to, left), None);
    }
}
