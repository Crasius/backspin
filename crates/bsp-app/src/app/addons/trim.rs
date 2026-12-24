//! Trim of a clip that is only on its copy: the user trims it in the editor as a clip on this PC,
//! and the app does what stands between the save and the cloud, one step after another, as a job of
//! its own that goes on when the user leaves the page.
//!
//! | Step | Who | What |
//! |---|---|---|
//! | Getting the clip | the add-on ([`FETCH_VIDEO`]) | the video comes to its place on this PC through the blocks its stream holds; also while a game runs, at a stream's pace |
//! | Trimming | a worker here | the editor's own save through [`ClipFiles`]: the cut of the clip's video, or the new clip beside it |
//! | Uploading | the add-on ([`UPLOAD_EDITED`]) | the result goes up as every manual upload does (past the hours, the quiet line and a running game) and is checked there; a cut clip takes its copy's place under the same name |
//! | Removing | the add-on ([`REMOVE_FROM_PC`]) | the video leaves this PC again, also the source's after a new clip |
//!
//! - **The copy is never lost.** The cut replaces the file on this PC, never the object; the
//!   upload replaces the object only when it is complete and checked. A stop or a failure at
//!   any step leaves the copy in the cloud as it was.
//! - **Stop** ([`stop`]): while the clip is fetched, the add-on's job is cancelled and nothing
//!   changed. While it uploads, the upload stops and the result stays on this PC, where the
//!   add-on's own rules find it again. The cut itself is short and cannot be stopped.
//! - **A failure** stays with the job in the add-on's or the editor's words; "Try again"
//!   ([`again`]) runs the failed step again, "Dismiss" is [`stop`].
//! - **When the upload is up**: the clip's sidecar names a copy of the add-on with the size
//!   and the modified time of the video the job made. The add-on writes that entry and says
//!   `ClipChanged`; nothing else is taken for it.
//! - **What shows**: the editor's line ([`Trims::line`]) and the card's badge
//!   ([`Trims::live`]) for the steps before the upload; the upload itself is the add-on's slot
//!   on the card, as every upload.
//! - **The stage** plays the copy while the clip is fetched and cut, the cut file once the
//!   library has it here, and the new copy once the video left again ([`Trims::reopen`]).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_addon::message::action::{FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_EDITED};
use bsp_addon::message::slot::Phase;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::{ClipEntry, read_entry};
use ui_editor::{ClipFiles, CopyJob, CopySave, JobState};
use ui_library::logic::upload::{self, MOMENT_HOLD};
use ui_library::{Live, Upload};

use super::Addons;
use super::link::Note;
use super::ui::live_of;
use crate::app::App;

/// Seconds the line of a job that ended well fades over, after [`MOMENT_HOLD`] (our own).
const FADE: f64 = 0.4;

/// A cut that ended on a worker: the clip trimmed and the entry the save left.
type Cut = (ClipId, Result<ClipEntry, String>);

/// The video a job sent up: the clip it belongs to and how the file stood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sent {
    up: ClipId,
    size: ByteSize,
    modified: WallTime,
}

/// The step a failed job stands at: "Try again" runs it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    Fetch,
    Cut,
    Upload(Sent),
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// The add-on's job of this number fetches the video.
    Fetching(u64),
    Cutting,
    Uploading(Sent),
    Failed {
        at: At,
        sentence: String,
    },
    /// It ended well at this frame time.
    Done {
        since: f64,
    },
}

struct Job {
    /// The clip the user trimmed.
    clip: ClipId,
    addon: String,
    save: CopySave,
    step: Step,
    /// The user stopped the fetch; its end is no failure.
    stopping: bool,
}

impl Job {
    fn is_cut(&self) -> bool {
        matches!(self.save, CopySave::Cut(_))
    }
}

/// The app's trims of clips on a copy (module doc).
pub struct Trims {
    files: Arc<dyn ClipFiles>,
    jobs: Vec<Job>,
    cut: Sender<Cut>,
    cuts: Receiver<Cut>,
    /// The removals the jobs asked for: their ends are no toasts.
    quiet: Vec<u64>,
    /// The clip the stage opens again once the library has its video here (`true`) or no
    /// longer here.
    reopen: Option<(ClipId, bool)>,
}

impl Trims {
    /// No trims yet; a job's save goes through `files`, as the editor's do.
    pub fn new(files: Arc<dyn ClipFiles>) -> Self {
        let (cut, cuts) = mpsc::channel();
        Self { files, jobs: Vec::new(), cut, cuts, quiet: Vec::new(), reopen: None }
    }

    fn job(&self, clip: ClipId) -> Option<&Job> {
        self.jobs.iter().find(|job| job.clip == clip)
    }

    /// Whether a trim works on `clip`.
    pub fn works_on(&self, clip: ClipId) -> bool {
        self.job(clip).is_some_and(|job| !matches!(job.step, Step::Done { .. }))
    }

    /// The stage opens `clip` again once the library has its video here, or no longer (module
    /// doc, The stage): for a move that took the clip off it (`super::moving`).
    pub fn open_again(&mut self, clip: ClipId, is_here: bool) {
        self.reopen = Some((clip, is_here));
    }

    /// The editor's line for the job on `clip` at frame time `now` (module doc, What shows).
    pub fn line(&self, addons: &Addons, clip: ClipId, now: f64) -> Option<CopyJob> {
        let job = self.job(clip)?;
        let running = |words: String, fraction, stops| CopyJob {
            words,
            fraction,
            state: JobState::Running { stops },
        };
        Some(match &job.step {
            Step::Fetching(_) => {
                let part = fetched(addons, clip);
                let words = match part {
                    Some(part) => format!("Getting the clip\u{2026} {}", upload::percent(part)),
                    None => "Getting the clip\u{2026}".to_owned(),
                };
                running(words, part, !job.stopping)
            }
            Step::Cutting => running("Trimming\u{2026}".to_owned(), None, false),
            Step::Uploading(sent) => {
                let live = addons.live(&sent.up.to_string()).map(live_of);
                let part = live.as_ref().and_then(Live::fraction);
                running(uploading(live.as_ref()), part, true)
            }
            Step::Failed { sentence, .. } => {
                CopyJob { words: sentence.clone(), fraction: None, state: JobState::Failed }
            }
            Step::Done { since } => {
                #[expect(clippy::cast_possible_truncation, reason = "an opacity from 0 to 1")]
                let opacity = (1.0 - (now - since - MOMENT_HOLD) / FADE).clamp(0.0, 1.0) as f32;
                let words = if job.is_cut() { "Trimmed" } else { "Saved as a new clip" };
                CopyJob {
                    words: words.to_owned(),
                    fraction: None,
                    state: JobState::Done { opacity },
                }
            }
        })
    }

    /// The card's badge for the job on `clip` while it has not reached the upload (module doc,
    /// What shows).
    pub fn live(&self, addons: &Addons, clip: ClipId) -> Option<Live> {
        let job = self.job(clip)?;
        let said = |badge: String, words: &str, progress| Live {
            addon: job.addon.clone(),
            upload: Some(Upload::Queued),
            words: Some(words.to_owned()),
            badge: Some(badge),
            progress,
            ..Live::default()
        };
        match &job.step {
            Step::Fetching(_) => {
                let progress = progress(addons, clip);
                let badge = match fetched(addons, clip) {
                    Some(part) => format!("Getting {}", upload::percent(part)),
                    None => "Getting the clip".to_owned(),
                };
                Some(said(badge, "Getting the clip from its copy to trim it", progress))
            }
            Step::Cutting => Some(said("Trimming".to_owned(), "Trimming the clip", None)),
            Step::Failed { at: At::Fetch | At::Cut, sentence } => Some(Live {
                addon: job.addon.clone(),
                words: Some(sentence.clone()),
                is_warning: true,
                ..Live::default()
            }),
            Step::Uploading(_) | Step::Failed { .. } | Step::Done { .. } => None,
        }
    }
}

/// How far the add-on's job on `clip` is, in its own unit.
fn progress(addons: &Addons, clip: ClipId) -> Option<(u64, u64)> {
    let slot = addons.live(&clip.to_string())?.slot;
    slot.progress.filter(|_| slot.phase.is_none()).map(|progress| (progress.done, progress.total))
}

/// The part of `clip` its fetch brought, 0 to 1, once the add-on says.
fn fetched(addons: &Addons, clip: ClipId) -> Option<f32> {
    let (done, total) = progress(addons, clip).filter(|(_, total)| *total > 0)?;
    #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
    let part = done.min(total) as f32 / total as f32;
    Some(part)
}

/// The line's words for an upload as the add-on reports it: "Uploading… 41 % · 3.1 MB/s", or
/// why it waits, in the card's words.
fn uploading(live: Option<&Live>) -> String {
    let plain = || "Uploading\u{2026}".to_owned();
    let Some(live) = live else { return plain() };
    match live.upload {
        Some(Upload::Going) => {
            let part = live.fraction().map(upload::percent);
            let rate = live.rate.filter(|rate| *rate > 0).map(upload::rate);
            let numbers: Vec<String> = part.into_iter().chain(rate).collect();
            if numbers.is_empty() {
                plain()
            } else {
                format!("Uploading\u{2026} {}", numbers.join(" \u{b7} "))
            }
        }
        Some(Upload::Waiting | Upload::Queued) => {
            let said = live.badge.clone().or_else(|| live.words.clone());
            said.unwrap_or_else(|| "Waiting to upload\u{2026}".to_owned())
        }
        Some(Upload::Failed | Upload::Done) | None => plain(),
    }
}

/// Asks `job`'s add-on to fetch its clip's video.
fn fetch(addons: &mut Addons, job: &mut Job) {
    job.stopping = false;
    job.step = match addons.start(&job.addon, FETCH_VIDEO, Some(job.clip.to_string()), None) {
        Ok(number) => Step::Fetching(number),
        Err(sentence) => Step::Failed { at: At::Fetch, sentence },
    };
}

/// Asks `job`'s add-on to upload the video the job made.
fn send_up(addons: &mut Addons, job: &mut Job, sent: Sent) {
    job.step = match addons.start(&job.addon, UPLOAD_EDITED, Some(sent.up.to_string()), None) {
        Ok(_) => Step::Uploading(sent),
        Err(sentence) => Step::Failed { at: At::Upload(sent), sentence },
    };
}

/// Asks add-on `addon` to take the video of `clip` off this PC; its end is no toast.
fn remove(app: &mut App, addon: &str, clip: ClipId, now: f64) {
    match app.addons.start(addon, REMOVE_FROM_PC, Some(clip.to_string()), None) {
        Ok(number) => app.trims.quiet.push(number),
        Err(sentence) => app.toasts.info(now, format!("The video stays on this PC. {sentence}")),
    }
}

/// Runs the save of the job at `at` on a worker, on the video at `video` (module doc,
/// Trimming).
fn cut(app: &mut App, at: usize, video: Option<PathBuf>) {
    let Some(job) = app.trims.jobs.get_mut(at) else { return };
    let Some(video) = video else {
        let sentence = "The clip is no longer in the library.".to_owned();
        job.step = Step::Failed { at: At::Cut, sentence };
        return;
    };
    job.step = Step::Cutting;
    let (clip, save) = (job.clip, job.save.clone());
    let (files, done) = (Arc::clone(&app.trims.files), app.trims.cut.clone());
    app.background.spawner().spawn_kept(move || {
        let entry = read_entry(&video)
            .map_err(|error| format!("The clip that was fetched could not be read: {error}."));
        let result = entry.and_then(|entry| match save {
            CopySave::Cut(plan) => files.cut(&entry, &plan),
            CopySave::New(plan) => files.save_trimmed(*plan, &entry.video_path),
        });
        // The app is gone when nobody listens; the save is on the disk either way.
        let _app_gone = done.send((clip, result));
    });
}

/// Trim's save on `clip`, only on a copy: the job starts with the fetch (module doc).
pub fn start(app: &mut App, ctx: &egui::Context, clip: ClipId, save: CopySave) {
    if app.trims.job(clip).is_some() {
        return;
    }
    if super::moving::holds(app, clip) {
        let now = ctx.input(|input| input.time);
        app.toasts.info(now, "This clip is being moved to another place. Trim it after that.");
        return;
    }
    let standing = app.library.entry(clip).and_then(|entry| {
        let copy = entry.sidecar.copies.iter().find(|copy| copy.stands_for_video)?;
        Some(copy.addon.as_str().to_owned())
    });
    let Some(addon) = standing else {
        let now = ctx.input(|input| input.time);
        app.toasts.info(now, "This clip has no copy to trim from.");
        return;
    };
    let mut job = Job { clip, addon, save, step: Step::Cutting, stopping: false };
    fetch(&mut app.addons, &mut job);
    app.trims.jobs.push(job);
}

/// "Stop" on the job of `clip`, or "Dismiss" on its failure (module doc, Stop).
pub fn stop(app: &mut App, ctx: &egui::Context, clip: ClipId) {
    let now = ctx.input(|input| input.time);
    let Some(at) = app.trims.jobs.iter().position(|job| job.clip == clip) else { return };
    let Some(job) = app.trims.jobs.get_mut(at) else { return };
    let (addon, is_cut) = (job.addon.clone(), job.is_cut());
    let sent = match job.step {
        Step::Fetching(number) => {
            job.stopping = true;
            return app.addons.cancel(&addon, number);
        }
        Step::Cutting | Step::Done { .. } => return,
        Step::Uploading(sent) => {
            let stopped = app.addons.start(&addon, STOP_UPLOAD, Some(sent.up.to_string()), None);
            if let Err(sentence) = stopped {
                tracing::info!("The upload of clip {} was not stopped: {sentence}", sent.up);
            }
            Some(sent)
        }
        Step::Failed { at: At::Upload(sent), .. } => Some(sent),
        Step::Failed { at: At::Fetch, .. } => None,
        Step::Failed { at: At::Cut, .. } => {
            // The video that was fetched for the cut leaves again; the clip is as it was.
            remove(app, &addon, clip, now);
            None
        }
    };
    app.trims.jobs.remove(at);
    let Some(sent) = sent else { return };
    if is_cut {
        let said = "The trimmed clip stays on this PC. Its copy in the cloud is still untrimmed.";
        app.toasts.info(now, said);
    } else {
        app.toasts.info(now, "The new clip stays on this PC.");
        remove(app, &addon, clip, now);
    }
    debug_assert!(is_cut == (sent.up == clip), "a cut sends its own clip up");
}

/// "Try again" on the failed job of `clip`: its failed step runs again.
pub fn again(app: &mut App, clip: ClipId) {
    let Some(at) = app.trims.jobs.iter().position(|job| job.clip == clip) else { return };
    let Some(job) = app.trims.jobs.get_mut(at) else { return };
    let Step::Failed { at: failed, .. } = job.step else { return };
    match failed {
        At::Fetch => fetch(&mut app.addons, job),
        At::Upload(sent) => send_up(&mut app.addons, job, sent),
        At::Cut => {
            let video = app.library.entry(clip).map(|entry| entry.video_path.clone());
            cut(app, at, video);
        }
    }
}

/// Takes `note` when it ends a job of the trims (a fetch, a removal); whether it did. `stopped`
/// says the user stopped the job from the clip's menu.
pub fn on_note(app: &mut App, ctx: &egui::Context, note: &Note, stopped: bool) -> bool {
    let Note::Finished { job: number, result, .. } = note else { return false };
    if let Some(at) = app.trims.quiet.iter().position(|quiet| quiet == number) {
        app.trims.quiet.swap_remove(at);
        if let Err(sentence) = result {
            let now = ctx.input(|input| input.time);
            app.toasts.info(now, format!("The video stays on this PC. {sentence}"));
            // The stage, which let go of the file for the removal, opens it again.
            app.trims.reopen = app.trims.reopen.map(|(clip, _)| (clip, true));
        }
        app.library.refresh(&app.background);
        return true;
    }
    let fetching = |job: &Job| job.step == Step::Fetching(*number);
    let Some(at) = app.trims.jobs.iter().position(fetching) else { return false };
    let Some(job) = app.trims.jobs.get_mut(at) else { return false };
    match result {
        Ok(_) => {
            let video = app.library.entry(job.clip).map(|entry| entry.video_path.clone());
            app.library.refresh(&app.background);
            cut(app, at, video);
        }
        Err(_) if stopped || job.stopping => {
            app.trims.jobs.remove(at);
        }
        Err(sentence) => job.step = Step::Failed { at: At::Fetch, sentence: sentence.clone() },
    }
    true
}

/// A cut ended on its worker: the result joins the library and goes up, or the job says why
/// not.
fn on_cut(app: &mut App, (clip, result): Cut) {
    let cutting = |job: &Job| job.clip == clip && job.step == Step::Cutting;
    let Some(job) = app.trims.jobs.iter_mut().find(|job| cutting(job)) else { return };
    let entry = match result {
        Ok(entry) => entry,
        Err(sentence) => {
            job.step = Step::Failed { at: At::Cut, sentence };
            return;
        }
    };
    let sent = Sent { up: entry.id, size: entry.size, modified: entry.modified };
    send_up(&mut app.addons, job, sent);
    if job.is_cut() {
        // The points are in the file; the stage plays it once the library has it here.
        app.stage.trimmed(clip);
        app.trims.reopen = Some((clip, true));
    }
    app.library.put(entry);
    app.library.refresh(&app.background);
}

/// Whether the video `sent` is up: the clip's sidecar names a copy of `addon` of exactly that
/// file (module doc, When the upload is up).
fn is_up(app: &App, addon: &str, sent: Sent) -> bool {
    let copies = app.library.entry(sent.up).map(|entry| entry.sidecar.copies.as_slice());
    copies.unwrap_or_default().iter().any(|copy| {
        copy.addon.as_str() == addon
            && copy.stands_for_video
            && copy.size == sent.size
            && copy.file_modified == sent.modified
    })
}

/// The upload of the job at `at` is up and checked: the videos leave this PC again, and the
/// stage lets go of the file it plays first.
fn uploaded(app: &mut App, at: usize, sent: Sent, now: f64) {
    let Some(job) = app.trims.jobs.get_mut(at) else { return };
    job.step = Step::Done { since: now };
    let (addon, clip, is_cut) = (job.addon.clone(), job.clip, job.is_cut());
    if is_cut && app.stage.release(clip) {
        app.trims.reopen = Some((clip, false));
    }
    let source = (!is_cut).then_some(clip);
    for id in [Some(sent.up), source].into_iter().flatten() {
        // A target set to remove took the video off this PC with the upload.
        let here = app.library.entry(id).is_some_and(|entry| entry.video_path.exists());
        if here {
            remove(app, &addon, id, now);
        }
    }
    app.library.refresh(&app.background);
}

/// Once a frame: the cuts that ended, the uploads that are up or failed, the jobs that ended
/// and the clip the stage opens again (module doc).
pub fn follow(app: &mut App, ctx: &egui::Context) {
    let now = ctx.input(|input| input.time);
    while let Ok(ended) = app.trims.cuts.try_recv() {
        on_cut(app, ended);
    }
    for at in 0..app.trims.jobs.len() {
        let Some(job) = app.trims.jobs.get(at) else { break };
        let Step::Uploading(sent) = job.step else { continue };
        if is_up(app, &job.addon, sent) {
            uploaded(app, at, sent, now);
            continue;
        }
        let slot = app.addons.live(&sent.up.to_string()).map(|on| on.slot);
        if let Some(slot) = slot.filter(|slot| slot.phase == Some(Phase::Failed)) {
            let sentence = slot.line.map_or_else(|| "The upload failed.".to_owned(), |l| l.text);
            if let Some(job) = app.trims.jobs.get_mut(at) {
                job.step = Step::Failed { at: At::Upload(sent), sentence };
            }
        }
    }
    let ends = |job: &Job| match job.step {
        Step::Done { since } => Some(since + MOMENT_HOLD + FADE - now),
        _ => None,
    };
    app.trims.jobs.retain(|job| ends(job).is_none_or(|left| left > 0.0));
    if app.trims.jobs.iter().any(|job| ends(job).is_some()) {
        // The line holds, then fades: a frame each until it is gone.
        ctx.request_repaint();
    }
    let ready = |(clip, here): &(ClipId, bool)| app.library.is_here(*clip) == *here;
    if let Some((clip, _)) = app.trims.reopen.filter(ready) {
        app.trims.reopen = None;
        app.stage.reload(&app.library, clip);
    }
}
