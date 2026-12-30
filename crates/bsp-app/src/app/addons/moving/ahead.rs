//! The clip after the one on its way ([`Ahead`]): its video is fetched while that one goes up or into
//! the folder. So a move uses both directions of a line and takes as long as the slower one, not as
//! the two one after the other.
//!
//! - **Only the fetch.** What else a clip needs comes at its turn and is decided by its files then
//!   (`super::step`). A fetch that failed, or never began, is asked for again there, and only there
//!   it fails the clip.
//! - **Its look** (`super::run::look`) writes the move down before the fetch is asked for, as for the
//!   clip on its way, so no crash leaves a fetched video nobody knows of. It begins only while that
//!   clip goes up or is copied, and the next step of that one waits for its end, a moment: two looks
//!   never write the move at once.
//! - **At its turn** ([`take`]) a fetch that still runs becomes the step under way. A clip that needs
//!   none is the user's until then.
//! - **None is fetched** for a move to this PC, whose clips need nothing but the fetch, none while the
//!   move stops or holds, and none without the room for one more clip.
//! - **A stop and a hold** end the fetch. A stopped move puts away every clip whose video it fetched
//!   (`super::stop_now`).

use std::sync::Arc;

use bsp_i18n::Kept;
use bsp_ipc::storage::message::action::FETCH_VIDEO;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use egui::Context;

use super::gate::{addon_of, is_ready, place_name, status_of, too_full};
use super::run::{self, Look, Looked};
use super::step::{Case, Goal, Place, Step};
use super::worker::{Worked, Worker};
use super::{Doing, is_busy};
use crate::app::App;

/// The next clip (module doc).
pub struct Ahead {
    pub clip: ClipId,
    does: Does,
}

enum Does {
    Looking(Worker),
    /// Job `job` of the first place fetches its video, of `size`; `is_cut` once the move ended it.
    Fetching {
        job: u64,
        size: ByteSize,
        is_cut: bool,
    },
    /// Nothing more before its turn.
    Waiting,
}

impl Ahead {
    /// Whether its look may write the move now.
    pub fn is_looking(&self) -> bool {
        matches!(self.does, Does::Looking(_))
    }

    /// Whether something happens to it now.
    pub fn is_busy(&self) -> bool {
        !matches!(self.does, Does::Waiting)
    }

    /// The job that fetches its video.
    pub fn job(&self) -> Option<u64> {
        if let Does::Fetching { job, .. } = self.does { Some(job) } else { None }
    }
}

/// Once a pass: what its look found, and the next clip when it is time for one.
pub fn follow(app: &mut App, ctx: &Context) {
    take_looked(app);
    let gone = |job: u64| {
        let from = app.moves.run.as_ref().map(|run| run.from.as_str());
        !from.is_some_and(|from| app.addons.knows_job(from, job))
    };
    if app.moves.ahead.as_ref().and_then(Ahead::job).is_some_and(gone) {
        rests(app);
    }
    if is_due(app) {
        look(app, ctx);
    }
}

/// Nothing more happens to the next clip before its turn.
fn rests(app: &mut App) {
    if let Some(ahead) = &mut app.moves.ahead {
        ahead.does = Does::Waiting;
    }
    app.library.refresh(&app.background);
}

/// Whether a clip may be fetched beside the one on its way now (module doc).
fn is_due(app: &App) -> bool {
    let moves = &app.moves;
    let is_out =
        matches!(moves.doing, Doing::Uploading { .. } | Doing::Working { is_cuttable: true, .. });
    let goes = |run: &run::Run| {
        !run.ended && run.held.is_none() && !run.stopping && run.to.goal() != Goal::ThisPc
    };
    is_out
        && moves.ahead.is_none()
        && moves.way.gives_up.is_none()
        && moves.run.as_ref().is_some_and(goes)
        && is_ready(app, Place::X)
}

fn look(app: &mut App, ctx: &Context) {
    let Some(run) = app.moves.run.clone() else { return };
    let Some(clip) = run.waiting.iter().copied().find(|clip| !is_busy(app, *clip)) else { return };
    let Some(video) = app.library.entry(clip).map(|entry| entry.video_path.clone()) else { return };
    let case = Case {
        goal: run.to.goal(),
        fetched: run.fetched.contains(&clip),
        delete: run.delete,
        ..Case::default()
    };
    let paths = &app.moves.paths;
    let (file, cache) = (paths.clip_move_file(), paths.addon_dir(&run.from));
    let library = Arc::clone(&app.moves.library);
    let look = Look { library, run, file, clip, video, case, cache, free: app.moves.free };
    app.moves.unsaved = false;
    let worker = Worker::start(ctx, move |_| Worked::Looked(Box::new(run::look(look))));
    app.moves.ahead = Some(Ahead { clip, does: Does::Looking(worker) });
}

fn take_looked(app: &mut App) {
    let Some(Ahead { clip, does: Does::Looking(worker) }) = &app.moves.ahead else { return };
    let (clip, Some(answer)) = (*clip, worker.poll()) else { return };
    let mut ahead = Ahead { clip, does: Does::Waiting };
    let step = match answer {
        Worked::Looked(looked) => looked.ok().map(|Looked { run: written, step, .. }| {
            if let Some(run) = &mut app.moves.run {
                run.fetched = written.fetched;
            }
            step
        }),
        _ => None,
    };
    // A look that found no way wrote nothing.
    app.moves.unsaved |= step.is_none();
    if let Some(Step::Fetch(size)) = step
        && let Some(job) = fetch(app, clip, size)
    {
        ahead.does = Does::Fetching { job, size, is_cut: false };
    }
    app.moves.ahead = Some(ahead);
}

/// Asks the first place for the video of `clip`; the job, unless something speaks against it now.
fn fetch(app: &mut App, clip: ClipId, size: ByteSize) -> Option<u64> {
    let from = app.moves.going().filter(|run| !run.stopping)?.from.clone();
    let status = status_of(app, Place::Y);
    if too_full(&place_name(app, Place::Y), status.as_ref(), size).is_some() {
        return None;
    }
    app.addons.start(from.as_str(), FETCH_VIDEO, Some(clip.to_string())).ok()
}

/// The next clip is the one on its way now; whether a fetch of it still runs, which is the step
/// under way then.
pub fn take(app: &mut App) -> bool {
    let Some(ahead) = app.moves.ahead.take() else { return false };
    let Does::Fetching { job, size, is_cut } = ahead.does else { return false };
    let step = Step::Fetch(size);
    (app.moves.way.step, app.moves.way.is_fetched) = (Some(step), true);
    app.moves.doing = Doing::Asked { job, step, is_cut };
    true
}

/// Ends the fetch (module doc, A stop and a hold).
pub fn cut(app: &mut App) {
    let Some(Ahead { does: Does::Fetching { job, is_cut, .. }, .. }) = &mut app.moves.ahead else {
        return;
    };
    let Some(run) = &app.moves.run else { return };
    if !std::mem::replace(is_cut, true)
        && let Some(from) = addon_of(run, Place::X)
    {
        app.addons.cancel(from.as_str(), *job);
    }
}

/// Job `number` ended with `result`; whether it was the fetch.
pub fn on_note<T>(app: &mut App, number: u64, result: &Result<T, Kept>) -> bool {
    if app.moves.ahead.as_ref().and_then(Ahead::job) != Some(number) {
        return false;
    }
    if let Err(why) = result {
        tracing::info!("The video of the next clip was not fetched yet: {}", why.source());
    }
    rests(app);
    true
}
