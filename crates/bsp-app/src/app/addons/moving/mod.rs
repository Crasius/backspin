//! Moving the clips of one storage place away: to another storage place, back to this PC, or into a
//! folder of the user's choice. The app takes the clips one after another through jobs the add-ons
//! already have, so no add-on knows another one, and does itself what no add-on is there for. While
//! one goes up, the next one's video is fetched (`ahead`).
//!
//! | Step | Who | What |
//! |---|---|---|
//! | Getting the video | the place the clips leave ([`FETCH_VIDEO`]) | only where the video is not on this PC |
//! | Copying to a place | the place they go to ([`UPLOAD_NOW`]) | done once the clip's sidecar names a checked copy there |
//! | Copying to a folder | the app (`bsp_store::library::clip_move::folder`) | done once the video is written, flushed and has its name |
//! | Checking the copy | the place they go to ([`CHECK_COPY`]), the app in a folder | directly before a delete, and for a copy a place had before the move |
//! | Deleting | the place they leave ([`DELETE_REMOTE`]) | only when the user chose it |
//! | Removing | the place whose copy stays ([`REMOVE_FROM_PC`]) | only a video the move fetched |
//! | Leaving the library | the app | a fetched clip that is only in the folder now |
//!
//! - **The clips' files decide** (`step`): before every step a worker reads the clip from the disk
//!   (`run::look`) and picks what comes next, so nothing is done on a remembered success, and a
//!   move that goes on after a crash repeats nothing. What the files do not tell is on the disk
//!   before it matters (`run`).
//! - **To this PC** the video stays and the clip is marked as brought back
//!   (`Sidecar::brought_back`), one whose video was here already too: the space limits and the age
//!   limit of Storage pass over such a clip and do not count it (`bsp_store::retention`), so
//!   hundreds of gigabytes that come back push nothing out, and the place's copy can go without
//!   the clip going with it later.
//! - **The last video.** What stays here without a copy at any place is marked the same way before
//!   the place's copy goes, or when the move is stopped or closed (`run`, The last video), so
//!   neither the limits nor an add-on takes it later.
//! - **To a folder** the copy has the same mark for the day the folder is opened as a clips folder.
//!   A folder that is away or full holds the move.
//! - **The check** asks the second place at that moment, on the folder, bucket or account
//!   it has now, whether it holds the copy that is recorded. Its yes counts for the step that
//!   follows at once; whatever holds the move back in between ends it. Its no sends the clip up
//!   again. No answer is neither: nothing is deleted and nothing goes up again, the card says why,
//!   and the move asks again after [`jobs::ASK_AGAIN`] s.
//! - **One step at a time** ([`Doing`]): the worker's look or copy (`worker`), an add-on's job or
//!   an upload (`jobs`). The end of each comes with an event: the worker's wake, the job's note,
//!   the add-on's slots. A place that is switched off ends its job without one
//!   ([`knows_job`](crate::app::addons::Addons::knows_job)).
//! - **An upload** runs on after its job answered. Only slots the add-on pushed after that answer
//!   count ([`jobs::follow_upload`]): a failed one fails the clip, a clip that is done or gone from
//!   the slots is looked at, and the copy in its sidecar proves it.
//! - **A clip that fails** is put away (a video the move fetched leaves this PC again, and the place
//!   it did not leave may keep it by its own rules) and noted with its reason; the next one
//!   follows. [`IN_A_ROW`] failures one after another are the places' trouble, not the clips': the
//!   move holds until the user goes on.
//! - **A game** holds nothing back: the user started the move. The workers run below normal
//!   priority, and the add-ons pace what they read beside a game.
//! - **Stop** interrupts a fetch, an upload and a copy, and puts the clip away; a clip past them
//!   goes to its end. Putting a clip away needs only the place on whose word its video leaves this
//!   PC ([`Way::needs`]), and a clip whose video the move did not fetch needs none.
//! - **The place the clips left** does not upload them again by itself: the look that decides on
//!   the delete writes `Sidecar::moved_from` first.
//! - **A clip on its way**, and the next one once it is fetched, is the move's alone ([`holds`]): no trim and no re-encode starts on it, it
//!   is not renamed or deleted (`writes`), and the move passes over a clip one of them works on. The
//!   storage add-ons' own rules leave it alone too (`bsp_store::library::clip_move`), so a video that was
//!   on this PC before the move stays there.
//! - **What the user sees**: `view` has the move that runs, `plan` the next one.

mod ahead;
mod ends;
mod gate;
mod ground;
mod jobs;
mod pace;
pub mod plan;
mod run;
mod step;
pub mod view;
mod worker;
pub mod writes;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bsp_i18n::{Kept, kept, t, text};
use bsp_ipc::storage::message::action::{
    CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;
use egui::Context;
use ui_library::Library;
use ui_library::logic::words::title;
use ui_settings::FreeSpace;

use self::ends::{done, end, fail, hold, record};
use self::gate::{Wait, is_ready, place_name, place_of, status_of};
use self::jobs::ask;
pub use self::jobs::on_note;
use self::run::{Look, Looked, Run, Unable};
use self::step::{Case, Goal, Place, Step};
use self::worker::{Worked, Worker};
use crate::app::App;
use crate::app::parts::Parts;

/// Clips that fail one after another before the move holds (our own).
const IN_A_ROW: u8 = 3;
/// Seconds before a delete or a removal that failed is tried once more (our own: the file or the
/// line may be free again).
const AGAIN_AFTER: f64 = 10.0;

/// The app's move of clips (module doc).
pub struct Moves {
    library: Arc<Catalogue>,
    run: Option<Run>,
    paths: AppPaths,
    /// The clip on its way, for the workers that write next to clips (`writes`).
    held: writes::Held,
    /// The move the last start left could not be read: a toast says so once, the add-ons' pages
    /// until the next move starts.
    is_unread: bool,
    is_told: bool,
    free: FreeSpace,
    /// `run` changed since a worker last wrote it.
    unsaved: bool,
    /// The clips whose video a move that is over had fetched and did not remove. Nothing else
    /// happens before a worker saw to them and wrote `run` over their names (`run::settle`).
    left: Vec<ClipId>,
    doing: Doing,
    /// What the move knows of the clip on its way beside its files.
    way: Way,
    /// The clip after it, whose video is fetched meanwhile.
    ahead: Option<ahead::Ahead>,
    in_a_row: u8,
    /// The second try of a step waits until this input time.
    again_at: Option<f64>,
    /// The jobs an interruption leaves: their ends are no toasts.
    quiet: Vec<u64>,
    /// Why nothing starts, for the card.
    waits: Option<Wait>,
    /// How fast it goes.
    pace: pace::Pace,
    /// The window for the next move, while it is open.
    pub window: Option<plan::Window>,
}

enum Doing {
    Idle,
    /// The app's own work; `is_cuttable` for a copy that a stop ends.
    Working {
        worker: Worker,
        is_cuttable: bool,
    },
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

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts of the clip on its way")]
struct Way {
    /// The step that ended well last: the same again means that it changed nothing.
    ended: Option<Step>,
    /// The step under way, and how much of the clip's way is behind it (0 to 1), for the card.
    step: Option<Step>,
    part: f32,
    /// The clip's video went over a line or to a folder.
    is_carried: bool,
    is_fetched: bool,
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
        held.set(run.as_ref().and_then(|run| run.current).into_iter().collect());
        Self {
            library: Arc::clone(&parts.library),
            run,
            paths,
            held,
            is_unread,
            is_told: false,
            free,
            unsaved: false,
            left: Vec::new(),
            doing: Doing::Idle,
            way: Way::default(),
            ahead: None,
            in_a_row: 0,
            again_at: None,
            quiet: Vec::new(),
            waits: None,
            pace: pace::Pace::default(),
            window: None,
        }
    }

    /// Whether the app itself does something that ends with a wake: a step of its own, or the
    /// window's question about the room.
    #[cfg(test)]
    pub fn is_working(&self) -> bool {
        matches!(self.doing, Doing::Working { .. })
            || self.is_looking_ahead()
            || self.window.as_ref().is_some_and(plan::Window::is_asking_disk)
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

    /// The clips that are the move's alone now: the one on its way, and the next one when its video
    /// is or was fetched.
    fn clips(&self) -> impl Iterator<Item = ClipId> {
        self.clip().into_iter().chain(self.next_clip())
    }

    /// The clip whose turn is next because the move fetches its video, or did.
    fn next_clip(&self) -> Option<ClipId> {
        let (ahead, run) = (self.ahead.as_ref()?, self.run.as_ref()?);
        (ahead.is_busy() || run.fetched.contains(&ahead.clip)).then_some(ahead.clip)
    }

    /// Whether the look at the next clip may write the move now.
    fn is_looking_ahead(&self) -> bool {
        self.ahead.as_ref().is_some_and(ahead::Ahead::is_looking)
    }

    fn is_stopping(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.stopping)
    }

    /// Takes `run` as the move.
    fn start(&mut self, run: Run) {
        self.in_a_row = 0;
        self.is_unread = false;
        self.put_down();
        self.run = Some(run);
    }

    /// The move is over for good: another one takes its place, or the user closed it.
    fn put_down(&mut self) {
        self.quiet.extend(self.ahead.take().and_then(|ahead| ahead.job()));
        self.left.extend(self.run.take().into_iter().flat_map(|run| run.fetched));
        self.unsaved = true;
    }

    /// The clips of `entries` that are not on their way: a video the move fetched is no clip that
    /// got old here.
    pub fn others(&self, mut entries: Vec<Arc<ClipEntry>>) -> Vec<Arc<ClipEntry>> {
        if let Some(run) = &self.run {
            entries.retain(|e| run.current != Some(e.id) && !run.fetched.contains(&e.id));
        }
        entries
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
    app.moves.clips().any(|held| held == clip)
}

/// Once a pass: what a worker found, the upload under way, and the next step (module doc).
pub fn follow(app: &mut App, ctx: &Context) {
    if app.moves.is_unread && !std::mem::replace(&mut app.moves.is_told, true) {
        let now = ctx.input(|input| input.time);
        app.toasts.warning(now, run::UNREAD.get(), None);
    }
    take_worked(app, ctx);
    go(app, ctx);
    app.moves.held.set(app.moves.clips().collect());
    save(app, ctx);
}

/// The move's part of a pass after the workers' answers.
fn go(app: &mut App, ctx: &Context) {
    if !app.moves.left.is_empty() {
        return;
    }
    ahead::follow(app, ctx);
    if app.moves.going().is_none() {
        app.moves.waits = None;
        app.moves.way.is_proven = false;
        app.moves.pace.rests();
        return;
    }
    if app.moves.is_stopping() {
        jobs::interrupt(app);
    }
    jobs::follow_upload(app);
    jobs::follow_job(app);
    let is_free = matches!(app.moves.doing, Doing::Idle) && !app.moves.is_looking_ahead();
    if is_free && !stop_now(app) {
        advance(app, ctx);
    }
    let part = view::part_of_way(app);
    app.moves.way.part = app.moves.way.part.max(part);
}

/// Starts what comes next, unless something holds the move back (`gate`).
fn advance(app: &mut App, ctx: &Context) {
    if app.moves.way.gives_up.is_some() && !app.moves.is_fetched() {
        // Only the clip's own file is left to see to: no place is waited for.
        app.moves.waits = app.library.is_loading().then(gate::reading);
        if app.moves.waits.is_none() {
            look(app, ctx);
        }
        return;
    }
    let now = ctx.input(|input| input.time);
    app.moves.waits = gate::waits(app);
    if let Some(wait) = &app.moves.waits {
        app.moves.way.is_proven = false;
        app.moves.pace.rests();
        // A place that does not run may never come back: a stop does not wait for it.
        if wait.is_place && app.moves.is_stopping() {
            let words = kept!("moves.stays", why = &wait.words);
            record(app, ctx, words);
            end(app, ctx);
        }
        return;
    }
    // A stop does not wait for an answer that did not come: the look puts the clip away.
    let is_cut = app.moves.is_stopping() && app.moves.way.unanswered.is_some();
    let left = app.moves.again_at.map(|at| at - now).filter(|left| *left > 0.0 && !is_cut);
    if let Some(left) = left {
        app.moves.way.is_proven = false;
        app.moves.waits = jobs::unanswered(app);
        return ctx.request_repaint_after(Duration::from_secs_f64(left));
    }
    app.moves.again_at = None;
    app.moves.pace.runs(now);
    next(app, ctx);
}

/// Ends a stopped move at once when no clip is on its way and none is left whose video the move
/// fetched; whether nothing more starts in this pass. A clip whose video the move did not fetch is
/// put away in any case, whatever its next step was.
fn stop_now(app: &mut App) -> bool {
    let Some(run) = app.moves.going().filter(|run| run.stopping) else { return false };
    if run.current.is_some() {
        if !app.moves.is_fetched() {
            app.moves.way.gives_up.get_or_insert(GivesUp::Stopped);
        }
        return false;
    }
    if let Some(at) = run.waiting.iter().position(|clip| run.fetched.contains(clip)) {
        run.current = run.waiting.remove(at);
        app.moves.way = Way { gives_up: Some(GivesUp::Stopped), ..Way::default() };
        app.moves.unsaved = true;
        return ahead::take(app);
    }
    run.ended = true;
    run.stopping = false;
    app.moves.unsaved = true;
    app.moves.waits = None;
    true
}

/// Writes the move down when it changed and no other task of it runs, so two writes never race.
fn save(app: &mut App, ctx: &Context) {
    let is_reading = !app.moves.left.is_empty() && app.library.is_loading();
    let is_free = matches!(app.moves.doing, Doing::Idle) && !app.moves.is_looking_ahead();
    if !app.moves.unsaved || !is_free || is_reading {
        return;
    }
    app.moves.unsaved = false;
    let left = app.moves.left.clone();
    let videos = left.iter().filter_map(|clip| app.library.entry(*clip));
    let videos: Vec<PathBuf> = videos.map(|entry| entry.video_path.clone()).collect();
    let (run, file) = (app.moves.run.clone(), app.moves.paths.clip_move_file());
    let library = Arc::clone(&app.moves.library);
    let worker = Worker::start(ctx, move |_| {
        let settled = run::settle(&library, &videos).and_then(|()| run::save(&file, run.as_ref()));
        Worked::Saved(settled.map(|()| left))
    });
    app.moves.doing = Doing::Working { worker, is_cuttable: false };
}

/// The next clip or the next step of the one on its way: a look at its files.
fn next(app: &mut App, ctx: &Context) {
    let Some(run) = &app.moves.run else { return };
    if run.current.is_none() {
        if run.waiting.is_empty() {
            return end(app, ctx);
        }
        let next = app.moves.next_clip();
        let is_next = |clip: &ClipId| next.map_or_else(|| !is_busy(app, *clip), |own| own == *clip);
        let Some(at) = run.waiting.iter().position(is_next) else {
            app.moves.waits = Some(gate::wait(t!("moves.clips_busy")));
            return;
        };
        app.moves.way = Way::default();
        app.moves.unsaved = true;
        if let Some(run) = &mut app.moves.run {
            run.current = run.waiting.remove(at);
        }
        if ahead::take(app) {
            return;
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
        let mut left = None;
        if let Some(run) = &mut app.moves.run {
            run.fetched.retain(|held| *held != clip);
            left = run.leaving.take().filter(|(leaving, _)| *leaving == clip);
        }
        // The app ended after the clip left for its folder and before that was counted.
        if let Some((_, size)) = left {
            return done(app, ctx, ByteSize::from_bytes(size));
        }
        return record(app, ctx, text!("moves.gone").into());
    };
    let Some(run) = app.moves.run.clone() else { return };
    let (way, paths) = (&app.moves.way, &app.moves.paths);
    let case = Case {
        goal: run.to.goal(),
        fetched: run.fetched.contains(&clip),
        delete: run.delete,
        proven: way.is_proven,
        absent: way.is_absent,
        uploaded: way.is_uploaded,
        gives_up: way.gives_up.is_some(),
    };
    let (file, cache) = (paths.clip_move_file(), paths.addon_dir(&run.from));
    let library = Arc::clone(&app.moves.library);
    let look = Look { library, run, file, clip, video, case, cache, free: app.moves.free };
    app.moves.unsaved = false;
    let worker = Worker::start(ctx, move |_| Worked::Looked(Box::new(run::look(look))));
    app.moves.doing = Doing::Working { worker, is_cuttable: false };
}

/// What the worker found, once it is done.
fn take_worked(app: &mut App, ctx: &Context) {
    let Doing::Working { worker, .. } = &app.moves.doing else { return };
    let Some(worked) = worker.poll() else { return };
    app.moves.doing = Doing::Idle;
    match worked {
        Worked::Looked(looked) => match *looked {
            Ok(Looked { run: written, step, entry }) => {
                if let Some(run) = &mut app.moves.run {
                    (run.fetched, run.leaving) = (written.fetched, written.leaving);
                }
                act(app, ctx, step, entry.as_ref());
            }
            Err(why) => unable(app, ctx, why),
        },
        Worked::Copied(Ok(())) => {
            let way = &mut app.moves.way;
            (way.ended, way.is_uploaded, way.is_absent) = (Some(Step::Copy), true, false);
            way.is_carried = true;
        }
        Worked::Proven(Ok(is_there)) if is_there || !app.moves.way.is_uploaded => {
            (app.moves.way.is_proven, app.moves.way.is_absent) = (is_there, !is_there);
        }
        Worked::Proven(Ok(_)) => {
            let name = place_name(app, Place::Y);
            fail(app, ctx, kept!("moves.unproven", name = name));
        }
        Worked::Copied(Err(why)) | Worked::Proven(Err(why)) => unable(app, ctx, why),
        Worked::Left(left) => has_left(app, ctx, left),
        Worked::Saved(Ok(settled)) => app.moves.left.retain(|clip| !settled.contains(clip)),
        // A move that ended has nothing left to lose.
        Worked::Saved(Err(why)) if app.moves.going().is_none() => {
            tracing::warn!("{}", why.source());
        }
        Worked::Saved(Err(why)) => hold(app, ctx, why),
        Worked::Lost => hold(app, ctx, text!("moves.unlooked").into()),
    }
}

fn unable(app: &mut App, ctx: &Context, why: Unable) {
    match why {
        Unable::Clip(why) => fail(app, ctx, why),
        // A stop does not wait for a folder that is away: the clip is put away without it.
        Unable::Move(_) if app.moves.is_stopping() && app.moves.way.gives_up.is_none() => {
            app.moves.way.gives_up = Some(GivesUp::Stopped);
        }
        Unable::Move(why) => hold(app, ctx, why),
        // The next look decides.
        Unable::Again => {}
    }
}

/// The clip left this PC for its folder, and the library too when it is nowhere else, or why not.
fn has_left(app: &mut App, ctx: &Context, left: Result<bool, Unable>) {
    let Some(clip) = app.moves.clip() else { return };
    let is_whole = match left {
        Ok(is_whole) => is_whole,
        Err(why) => {
            jobs::reopen(app, Step::Leave, false);
            return match why {
                Unable::Clip(why) => jobs::job_failed(app, ctx, Step::Leave, why),
                why => unable(app, ctx, why),
            };
        }
    };
    if is_whole {
        app.stage.deleted(ctx, &app.library, clip);
        app.library.remove(clip);
    } else {
        app.library.refresh(&app.background);
        jobs::reopen(app, Step::Leave, true);
    }
    let Some(run) = &mut app.moves.run else { return };
    run.fetched.retain(|held| *held != clip);
    let size = run.leaving.take().map(|(_, size)| size).unwrap_or_default();
    done(app, ctx, ByteSize::from_bytes(size));
}

/// Whether a stop puts the clip away instead of taking `step` for `entry`.
fn is_given_up(app: &App, step: Step, (goal, is_ready): (Goal, bool), entry: &ClipEntry) -> bool {
    let is_out = match step {
        Step::Fetch(_) | Step::Upload | Step::Copy => true,
        // The copy the clip came from is still there.
        Step::Prove if goal == Goal::Folder => {
            let from = app.moves.run.as_ref().map(|run| &run.from);
            entry.sidecar.copies.iter().any(|copy| Some(&copy.addon) == from)
        }
        Step::Prove => !is_ready || app.moves.way.unanswered.is_some(),
        Step::Delete => !is_ready,
        _ => false,
    };
    app.moves.is_stopping() && is_out
}

/// Takes `step` for the clip on its way, which `entry` is.
fn act(app: &mut App, ctx: &Context, step: Step, entry: Option<&ClipEntry>) {
    let Some(goal) = app.moves.run.as_ref().map(|run| run.to.goal()) else { return };
    let Some(entry) = entry else { return done(app, ctx, ByteSize::ZERO) };
    let place = place_of(step, goal);
    let is_ready = place.is_none_or(|place| is_ready(app, place));
    if is_given_up(app, step, (goal, is_ready), entry) {
        app.moves.way.gives_up = Some(GivesUp::Stopped);
        return;
    }
    // The gate waits for the place, and the look after it comes to the same step.
    app.moves.way.needs = place.filter(|_| !is_ready);
    if !is_ready {
        app.moves.way.is_proven = false;
        return;
    }
    if app.moves.way.ended == Some(step) {
        let name = place_name(app, place.unwrap_or(Place::Y));
        let why = match step {
            Step::Upload | Step::Copy => kept!("moves.unproven", name = name),
            Step::Fetch(_) => kept!("moves.unfetched", name = name),
            _ => kept!("moves.unchanged", name = name),
        };
        return fail(app, ctx, why);
    }
    app.moves.way.step = Some(step);
    app.moves.way.is_fetched |= matches!(step, Step::Fetch(_));
    match step {
        Step::Fetch(size) => {
            let status = status_of(app, Place::Y);
            match gate::too_full(&place_name(app, Place::Y), status.as_ref(), size) {
                Some(why) => hold(app, ctx, why),
                None => ask(app, ctx, FETCH_VIDEO, step),
            }
        }
        Step::Upload => ask(app, ctx, UPLOAD_NOW, step),
        Step::Prove if goal == Goal::Place => ask(app, ctx, CHECK_COPY, step),
        Step::Copy | Step::Prove | Step::Leave => own_work(app, ctx, step, entry),
        Step::Delete => ask(app, ctx, DELETE_REMOTE, step),
        Step::Remove(_) => ask(app, ctx, REMOVE_FROM_PC, step),
        Step::Done => done(app, ctx, entry.size),
        Step::Differs if goal == Goal::Place => {
            let (from, to) = (place_name(app, Place::X), place_name(app, Place::Y));
            fail(app, ctx, kept!("moves.two_versions", from = from, to = to));
        }
        Step::Differs => {
            let name = place_name(app, Place::X);
            fail(app, ctx, kept!("moves.differs", name = name));
        }
        Step::Nowhere => {
            let name = place_name(app, Place::X);
            fail(app, ctx, kept!("moves.nowhere", name = name));
        }
    }
}

/// Starts what the app does itself for `entry` in the folder of the move.
fn own_work(app: &mut App, ctx: &Context, step: Step, entry: &ClipEntry) {
    if step == Step::Leave {
        jobs::let_go(app, entry.id);
    }
    let Some(run) = app.moves.run.clone() else { return };
    let (entry, cut) = (entry.clone(), !matches!(step, Step::Leave));
    let has_copy = entry.sidecar.copies.iter().any(|copy| copy.addon == run.from);
    let library = Arc::clone(&app.moves.library);
    let worker =
        Worker::start(ctx, move |heard| worker::own_work(step, (&library, &run), &entry, heard));
    app.moves.doing = Doing::Working { worker, is_cuttable: cut && has_copy };
}
