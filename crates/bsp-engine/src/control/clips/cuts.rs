//! A clip from its wish to its job for the disk thread, as a state of the control thread.
//!
//! - **Why a state.** A clip's last frames and its last sound may still be in their encoders when
//!   it is asked for, two chunks of sound for 43 ms and more. The control thread waited for them
//!   once, for up to seconds when one failed, and everything else behind it.
//! - **What is asked for** ([`Asked`]). Everything the clip says is taken at once: its window, its
//!   markers, its title, what holds of its game. Its pictures and its sound are taken once the
//!   threads that still hold something of them answered (`crate::control::live::stages`, A clip's wait), at
//!   once when none does. Its window stays as it was held then (`crate::ring`, `Hold`): a larger
//!   picture or another format that comes meanwhile takes nothing from it.
//! - **Answers** come into the wish itself and wake the control thread (`crate::ring::order`). An
//!   answer says what was lost, a thread that is gone included.
//! - **One deadline** ([`WAIT`]) from the wish on covers everything, the way into a full queue
//!   included. A clip that runs into it gets what the ring holds. A clip whose end is not whole
//!   says why (`clip.end_missing`), as a recording does; none is skipped because a thread was late.
//! - **Order.** Clips are cut in the order they were asked for: one that need not wait stays behind
//!   one that does. At most [`MOST`] wait, as many as the disk thread takes; one more fails as one
//!   too many there does.
//! - **The end of a buffer.** Its stages are through with everything by then, so what waits for it
//!   is cut before it goes ([`follow`]), and one that waits behind another run's clip keeps the
//!   ring.

use std::collections::VecDeque;
use std::sync::Arc;

use bsp_i18n::{Text, t, text};
use bsp_input::LogReader;
use bsp_model::clip::ClipKind;
use bsp_model::event::Event;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::HotkeyAction;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_policy::ClipRequest;

use crate::clips::budget::DayLimit;
use crate::clips::disk::{ClipJob, DISK_JOBS, DiskJob};
use crate::clips::input::ClipInput;
use crate::clips::sidecar::Draft;
use crate::clips::window::{ClipPlan, ClipSource, EventLog, Label, plan_clip};
use crate::control::live::{Live, stages};
use crate::control::run::Run;
use crate::control::session::no_game;
use crate::control::{Control, ControlMessage, late, report};
use crate::platform;
use crate::ring::order::{Answers, Loss, Wake};
use crate::ring::{ClipGap, Hold, SharedRing};

pub(crate) const SAVE_CLIP: Text = HotkeyAction::SaveClip.text();
const BUFFER_OFF: Text = text!("clip.buffer_off");
/// The shortest previous holder's part a manual clip saves (`super`, A manual clip after a
/// switch); our own.
const SECOND_PART_LEAST: TimeSpan = TimeSpan::from_secs(5);
/// The longest a clip waits for its last moment (module doc), our own number. Every thread answers
/// by itself much earlier, one whose encoder stands still after `frame::encode::STUCK`; past this
/// one stands in a call of the driver that does not come back.
pub(crate) const WAIT: TimeSpan = TimeSpan::from_secs(4);
/// The most clips that wait (module doc, Order).
const MOST: usize = DISK_JOBS;

/// How a clip is cut from its run's ring (`super`, Stretches).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cut {
    /// The moment the clip must show: its stretch is the one that holds it, else the first that
    /// begins after it inside the window.
    pub(crate) anchor: Timestamp,
    /// The shortest clip worth saving; a shorter one is skipped (`super`, A manual clip
    /// after a switch).
    pub(crate) least: Option<TimeSpan>,
}

/// What became of a clip that failed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    /// It goes to the disk thread under this id, now or once its last moment is there. One that
    /// waited and is not saved after all is told to its match report (`crate::control::sources::report`).
    Clip(ClipId),
    /// The ring holds no picture of its moment: the run's game was not on screen.
    NotOnScreen,
    /// Skipped by a rule of its own, logged: a run's start the ring no longer holds, a part
    /// shorter than its least.
    Skipped,
}

/// One file of a clip that was asked for: everything but its pictures and its sound.
struct Part {
    game: GameId,
    hold: Hold,
    /// The window it asked for.
    window: (Timestamp, Timestamp),
    kind: ClipKind,
    /// The moment it must hold (`ClipRequest::holds`).
    holds: Option<Timestamp>,
    least: Option<TimeSpan>,
    draft: Draft,
    events: Vec<Event>,
    labels: Vec<Label>,
    /// The input log, if the run's game records input.
    input: Option<LogReader>,
    limit: Option<DayLimit>,
    /// A manual clip's length and key, for what its game says late (`crate::control::late`).
    manual: Option<(Option<TimeSpan>, Timestamp)>,
    /// What an auto clip shows, for the log.
    shows: &'static str,
    /// When its run's stages began and were parked, for the log ([`tell_cut`]).
    stages: (Timestamp, Option<Timestamp>),
    /// When its run's rate last changed (`crate::control::live::changes`, Sidecars).
    rate_changed: Option<Timestamp>,
}

/// The previous holder's part of a manual clip (`super`, A manual clip after a switch).
struct Before {
    part: Part,
    /// It is cut whatever the holder's ring serves; else only when that serves nothing.
    is_due: bool,
}

/// A clip that was asked for (module doc).
struct Asked {
    own: Result<Part, String>,
    before: Option<Before>,
    /// `None` when nothing of it was still on its way.
    answers: Option<Arc<Answers>>,
    until: Timestamp,
}

impl Asked {
    fn is_ready(&self, now: Timestamp) -> bool {
        now >= self.until || self.answers.as_ref().is_none_or(|answers| answers.are_all_in())
    }
}

/// The clips that wait (module doc).
#[derive(Default)]
pub(crate) struct Cuts(VecDeque<Asked>);

impl Cuts {
    /// When the first of them waits no longer.
    pub(crate) fn until(&self) -> Option<Timestamp> {
        self.0.front().map(|asked| asked.until)
    }
}

/// A manual clip of the window up to `at` (`super`, Clips): the holder's part, and the
/// previous holder's when that run was parked inside the window (`super`, A manual clip
/// after a switch). When the holder's newest stretch began after `at`, the previous holder's part
/// is cut only if the holder's ring serves nothing at `at`: an older stretch of the holder that
/// does was on screen then.
pub(crate) fn save_manual(
    control: &mut Control,
    length: Option<TimeSpan>,
    at: Timestamp,
) -> Result<(), String> {
    let holder = control.holder().ok_or_else(no_game)?;
    let source = ClipSource::Manual { length, at };
    let window = plan_clip(source, &control.runs[holder].settings.recording, &EventLog::default());
    let began = control.runs[holder].live.as_ref().map(Live::began);
    let own = part(control, holder, source, Cut { anchor: at, least: None });
    // A retarget moves the holder's stretch too; only a park of another run inside the window
    // is a switch away from it.
    let previous = previous_holder(control, holder).filter(|(parked, _)| *parked > window.start);
    let before = previous.and_then(|(_, previous)| {
        // The same window, cut from the previous holder's ring.
        let source = ClipSource::Manual { length: Some(at.since(window.start)), at };
        let anchor = control.runs[previous].live.as_ref().map(Live::began)?;
        let cut = Cut { anchor, least: Some(SECOND_PART_LEAST) };
        let part = part(control, previous, source, cut).inspect_err(|reason| {
            tracing::warn!("the previous game's part of a manual clip is not saved: {reason}");
        });
        let part = part.ok()?;
        Some(Before { part, is_due: began.is_some_and(|began| began <= at) })
    });
    ask(control, holder, own, before).map(drop)
}

/// The run whose buffer was parked last, other than the holder's at `holder`, with when it
/// parked (`super`, A manual clip after a switch).
fn previous_holder(control: &Control, holder: usize) -> Option<(Timestamp, usize)> {
    let parked = |(at, run): (usize, &Run)| {
        let since = run.live.as_ref().and_then(Live::parked_since)?;
        (at != holder).then_some((since, at))
    };
    control.runs.iter().enumerate().filter_map(parked).max()
}

/// The auto clip `request` of the run at `run`, which has a buffer, as `cut` says.
pub(crate) fn save_auto(
    control: &mut Control,
    run: usize,
    request: &ClipRequest,
    cut: Cut,
) -> Result<Saved, String> {
    let own = part(control, run, ClipSource::Auto(request), cut);
    ask(control, run, own, None)
}

/// What a clip of the run at `run` is, without its pictures and its sound (module doc).
fn part(control: &Control, run: usize, source: ClipSource<'_>, cut: Cut) -> Result<Part, String> {
    let held = &control.runs[run];
    let (settings, game) = (&held.settings, held.game());
    let live = held.live.as_ref().filter(|_| held.session.buffering());
    let live = live.ok_or_else(|| BUFFER_OFF.get().to_owned())?;
    let ClipPlan { start, end, kind, events, labels, title } =
        plan_clip(source, &settings.recording, &held.events);
    let (holds, limit, manual, last) = match source {
        ClipSource::Auto(request) => {
            let budget = settings.auto_clips.daily_budget(game);
            let waiting = control.writes.counted(game);
            let limit = control.budget.used_up((game, waiting), budget, control.local_now());
            (request.holds, limit, None, request.markers.last())
        }
        ClipSource::Manual { length, at } => (None, None, Some((length, at)), None),
    };
    let known = match (last, manual) {
        (Some(event), _) => control.known.of_event(game, event),
        (None, Some((_, at))) => control.known.at(game, at),
        (None, None) => control.known.at(game, end),
    };
    let facets = control.facets.within(game, start, end);
    let mut draft = Draft { title, facets, known, ..control.draft(game, settings, kind) };
    if kind == ClipKind::Auto {
        draft.created = control.wall_at(end);
    }
    let first = match source {
        ClipSource::Auto(request) => request.markers.first(),
        ClipSource::Manual { .. } => None,
    };
    Ok(Part {
        game: game.clone(),
        hold: SharedRing::hold(live.ring(), live.specs(), (start, end, cut.anchor)),
        window: (start, end),
        kind,
        holds,
        least: cut.least,
        draft,
        events,
        labels,
        input: control.input_for(&settings.recording).cloned(),
        limit,
        manual,
        shows: first.map_or("event", |event| event.kind.def().words.one.source()),
        stages: (live.began(), live.parked_since()),
        rate_changed: live.rate_changed(),
    })
}

/// Saves the clip of the run at `run` now, or once its last moment is there (module doc); the
/// reason of one that fails later is told the user then.
fn ask(
    control: &mut Control,
    run: usize,
    own: Result<Part, String>,
    before: Option<Before>,
) -> Result<Saved, String> {
    let sender = control.sender.clone();
    let wake: Wake = Arc::new(move || {
        // A full channel wakes the control thread anyway.
        let _full_or_closed = sender.try_send(ControlMessage::Cut);
    });
    let now = control.clock.now();
    let live = control.runs[run].live.as_ref();
    let answers = match (&own, live) {
        (Ok(part), Some(live)) => stages::ask(live, part.window.1, &wake),
        _ => None,
    };
    let asked = Asked { own, before, answers, until: now + WAIT };
    if control.cuts.0.is_empty() && asked.is_ready(now) {
        return finish(control, asked);
    }
    if control.cuts.0.len() >= MOST {
        return Err(t!("clip.waiting").to_owned());
    }
    let id = asked.own.as_ref().ok().or(asked.before.as_ref().map(|before| &before.part));
    let saved = id.map_or(Saved::Skipped, |part| Saved::Clip(part.draft.id));
    control.cuts.0.push_back(asked);
    Ok(saved)
}

/// Cuts the clips whose last moment is there, in their order (module doc), and hands on the
/// questions a thread had no place for.
pub(crate) fn follow(control: &mut Control) {
    if control.cuts.0.is_empty() {
        return;
    }
    control.runs.iter().filter_map(|run| run.live.as_ref()).for_each(stages::flush);
    let now = control.clock.now();
    while let Some(asked) = control.cuts.0.pop_front_if(|asked| asked.is_ready(now)) {
        let id = asked.own.as_ref().ok().map(|part| part.draft.id);
        let saved = finish(control, asked);
        if !matches!(saved, Ok(Saved::Clip(_)))
            && let Some(id) = id
        {
            report::cut_missed(control, id);
        }
        if let Err(reason) = saved {
            control.fail(SAVE_CLIP.get(), reason);
        }
    }
}

/// Cuts what was asked for: the clip, and the previous holder's part where it is due.
fn finish(control: &mut Control, asked: Asked) -> Result<Saved, String> {
    let Asked { own, before, answers, .. } = asked;
    let losses = answers.map(|answers| answers.losses()).unwrap_or_default();
    if !losses.is_empty() {
        tracing::warn!("a clip's last moment is not whole: {losses:?}");
    }
    let own = own.and_then(|part| write(control, part, losses.first().copied()));
    let Some(before) = before.filter(|before| before.is_due || own.is_err()) else { return own };
    let theirs = write(control, before.part, None);
    if let Err(reason) = &theirs {
        tracing::warn!("the previous game's part of a manual clip was not saved: {reason}");
    }
    match (own, theirs) {
        (Err(_), Ok(saved @ Saved::Clip(_))) => Ok(saved),
        (own, _) => own,
    }
}

/// Takes the pictures and the sound of `part` from its ring and hands the clip to the disk thread;
/// `loss` is why its end is not whole.
fn write(control: &mut Control, part: Part, loss: Option<Loss>) -> Result<Saved, String> {
    let Part { game, hold, window, kind, holds, least, mut draft, events, labels, .. } = part;
    // One read of the tracks and the packets, so a size change between them cannot pair the
    // old video spec with the new packets (`crate::ring`, Generations).
    let (tracks, snapshot) = match hold.cut() {
        Ok(clip) => clip,
        // An auto clip anchored where the ring holds no stretch, or of a buffer whose stages
        // parked before its first keyframe (`super`, Stretches).
        Err(ClipGap::Nothing | ClipGap::NoVideo) if kind == ClipKind::Auto => {
            let name = control.catalog.name_of(&game);
            tracing::info!("an auto clip was skipped: {name} {}, not on screen", part.shows);
            return Ok(Saved::NotOnScreen);
        }
        Err(ClipGap::NoVideo) => return Err(t!("clip.buffer_empty").to_owned()),
        Err(ClipGap::Nothing) => return Err(t!("clip.not_held").to_owned()),
        Err(ClipGap::DriveBehind) => return Err(t!("clip.drive_behind").to_owned()),
        Err(ClipGap::Lost) => return Err(t!("clip.drive_lost").to_owned()),
    };
    if let Some(run) = holds.filter(|run| snapshot.start() > *run) {
        tracing::info!(
            "an auto clip was skipped: the replay buffer starts {} after the run's start",
            snapshot.start().since(run)
        );
        return Ok(Saved::Skipped);
    }
    let length = snapshot.end().since(snapshot.start());
    if let Some(least) = least.filter(|least| length < *least) {
        let name = control.catalog.name_of(&game);
        tracing::info!("the part of {name} was not saved: {length} of it, less than {least}");
        return Ok(Saved::Skipped);
    }
    tell_cut(
        control.catalog.name_of(&game),
        part.stages,
        window,
        (snapshot.start(), snapshot.end()),
        kind,
    );
    let id = draft.id;
    if part.rate_changed.is_some_and(|changed| snapshot.start() < changed) {
        draft.bitrate = None;
    }
    let input =
        part.input.and_then(|reader| ClipInput::copy(&reader, snapshot.start(), snapshot.end()));
    let job = ClipJob {
        snapshot,
        tracks,
        draft,
        events,
        labels,
        input,
        end_missing: loss,
        library: Arc::clone(&control.library),
        utc_offset_minutes: platform::utc_offset_minutes(),
    };
    let job = match (part.limit, part.manual) {
        (Some(limit), _) => DiskJob::Limited(Box::new(job), limit),
        (None, None) => DiskJob::Clip(Box::new(job)),
        // It waits for what its game said before it (`crate::control::late`).
        (None, Some((length, at))) => {
            match late::keep(control, &game, late::Clip { job, length, at }) {
                Some(job) => DiskJob::Clip(Box::new(job)),
                None => return Ok(Saved::Clip(id)),
            }
        }
    };
    if control.writes.submit(job) {
        Ok(Saved::Clip(id))
    } else {
        Err(t!("clip.waiting").to_owned())
    }
}

/// Logs a clip of `game` cut short of its window: at a switch (`super`, Stretches), or an
/// auto clip whose start the ring no longer held.
fn tell_cut(
    game: &str,
    (began, parked): (Timestamp, Option<Timestamp>),
    (start, end): (Timestamp, Timestamp),
    (cut_start, cut_end): (Timestamp, Timestamp),
    kind: ClipKind,
) {
    let parked_inside = parked.is_some_and(|parked| end > parked);
    let began_inside = began > start;
    let switched =
        (cut_end < end && parked_inside) || (cut_start > start && (began_inside || parked_inside));
    if switched {
        tracing::info!(
            "a clip of {game} was cut at a switch: it holds only the stretch the game was on screen"
        );
    } else if kind == ClipKind::Auto && cut_start > start {
        tracing::warn!(
            "an auto clip starts {} after its window: the replay buffer no longer held its start",
            cut_start.since(start)
        );
    }
}

/// Writes a manual clip of `game` that waited for what the game said before it (`crate::control::late`):
/// what the events tell of it is told anew.
pub(crate) fn submit_late(control: &mut Control, game: &GameId, clip: late::Clip) {
    let late::Clip { mut job, length, at } = clip;
    if let Some(run) = control.run_of(game) {
        let held = &control.runs[run];
        let source = ClipSource::Manual { length, at };
        let plan = plan_clip(source, &held.settings.recording, &held.events);
        (job.events, job.labels, job.draft.title) = (plan.events, plan.labels, plan.title);
        job.draft.facets = control.facets.within(game, plan.start, plan.end);
        job.draft.known = control.known.at(game, at);
    }
    if !control.writes.submit(DiskJob::Clip(Box::new(job))) {
        control.fail(SAVE_CLIP.get(), t!("clip.waiting").to_owned());
    }
}

#[cfg(test)]
#[path = "cuts_tests.rs"]
mod tests;
