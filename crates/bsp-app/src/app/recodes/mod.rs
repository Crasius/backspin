//! Re-encoding clips in place: old or very large clips encoded again smaller, each replacing its
//! original, here and in the cloud storage, without the user fetching, encoding and uploading by
//! hand.
//!
//! - **Asking.** The clip menu's Re-encode picks a template for the clip or the selection
//!   (`ui_library`, menu). [`ask`] reads the clips' facts and the app asks once (`words`, The
//!   question); Yes starts the batch.
//! - **One clip after another.** A clip the template cannot make smaller (already in its codec at
//!   or below its picture, frame rate and bitrate) is left as it is at once. A clip only on its
//!   copy is fetched first through its add-on (`FETCH_VIDEO`), one at a time, so a batch of large
//!   clips never fills the drive. Then `run` encodes it on the export worker and swaps it in.
//! - **The copies.** A re-encoded clip with a copy that stands for its video is sent up again to
//!   each such add-on (`UPLOAD_EDITED`), which replaces the copy only after a complete, checked
//!   upload. The uploads run beside the next clip's encode; a clip that was only on its copy
//!   leaves this PC again once its upload is up (`REMOVE_FROM_PC`), and a clip that failed or
//!   stayed leaves at once.
//! - **A game in front.** Nothing starts and the running encode waits while a game is in front, as
//!   the exports do (`exports`, A game in front); a fetch and the uploads are the add-on's, which
//!   keep their own rules.
//! - **The card** stands above the export card (`exports::Exports::show_with`): the clip, the
//!   template, the step and the percent; at the end what was freed, what stayed and what failed.
//!   Its X cancels the batch: the running encode ends, the clips not reached stay, uploads that
//!   began go on.

mod run;
#[cfg(test)]
mod walkthrough;
pub mod words;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_i18n::{Kept, kept, t, text};
use bsp_ipc::storage::message::action::{FETCH_VIDEO, REMOVE_FROM_PC, UPLOAD_EDITED};
use bsp_ipc::storage::message::slot::Phase;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Lowered, Recode, Template, clip_facts};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;
use egui::{Context, Id};
use ui_widgets::feedback::job_card::Act;
use ui_widgets::layout::dialog::{self, Answer, Focus};
use ui_widgets::time_text;

use self::run::{Processes, Runs, Say, Tell, Told, Word};
use self::words::{Asked, Doing, Ended, Standing};
use super::App;
use super::addons::link::Note;

/// Seconds between two looks at the window in front while a batch runs (as `exports::LOOK`).
const LOOK: f32 = 0.5;

/// The app's re-encodes (module doc).
pub struct Recodes {
    asking: Option<Asking>,
    batch: Option<Batch>,
    tell: Sender<(u64, Told)>,
    told: Receiver<(u64, Told)>,
    /// Starts the runs (`run`); a walkthrough's fake starts none.
    runs: Box<dyn Runs>,
    /// Counts the runs, so a late word of a cancelled one is told apart.
    count: u64,
    /// The removals the batch asked for: their ends are no toasts.
    quiet: Vec<u64>,
}

/// The question that stands.
struct Asking {
    clips: Vec<ClipId>,
    asked: Asked,
    is_new: bool,
}

struct Batch {
    template: Template,
    clips: Vec<Item>,
    waiting: VecDeque<usize>,
    step: Step,
    uploads: Vec<Upload>,
    /// The game in front, which the batch waits for.
    front: Option<String>,
    /// The user cancelled it.
    cancelled: bool,
    started: f64,
    /// How long it took ("1:02:13"), once it ended.
    ended: Option<String>,
}

struct Item {
    clip: ClipId,
    title: String,
    outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Waiting,
    Replaced(ByteSize),
    /// The template could not make it smaller, before or after the encode.
    Kept,
    Failed(Kept),
    Cancelled,
}

enum Step {
    Idle,
    /// Item `at`'s video comes from its copy through `addon`'s job `job`.
    Fetching {
        at: usize,
        addon: String,
        job: u64,
    },
    /// Item `at` is being encoded by run `run`; `fetched` names the add-on whose copy it came
    /// from, to which its video goes back.
    Encoding {
        at: usize,
        run: u64,
        input: Arc<dyn Say>,
        part: f32,
        fetched: Option<String>,
    },
}

/// A re-encoded clip on its way up to the add-ons that hold its copy.
struct Upload {
    at: usize,
    clip: ClipId,
    size: ByteSize,
    modified: WallTime,
    /// The add-ons whose copy is not the new video yet.
    addons: Vec<String>,
    /// The add-on to take the video off this PC once the copies are up.
    remove: Option<String>,
}

impl Recodes {
    /// No batch.
    pub fn new(library: Arc<Catalogue>) -> Self {
        let (tell, told) = mpsc::channel();
        let runs = Box::new(Processes::new(library));
        Self { asking: None, batch: None, tell, told, runs, count: 0, quiet: Vec::new() }
    }

    /// Whether the batch works on `clip` now, its upload included.
    pub fn works_on(&self, clip: ClipId) -> bool {
        let Some(batch) = self.batch.as_ref().filter(|batch| batch.ended.is_none()) else {
            return false;
        };
        let at = match &batch.step {
            Step::Idle => None,
            Step::Fetching { at, .. } | Step::Encoding { at, .. } => Some(*at),
        };
        at.and_then(|at| batch.clips.get(at)).is_some_and(|item| item.clip == clip)
            || batch.uploads.iter().any(|upload| upload.clip == clip)
    }

    /// Whether a clip is being encoded now.
    fn encodes(&self) -> bool {
        self.batch.as_ref().is_some_and(|batch| matches!(batch.step, Step::Encoding { .. }))
    }

    /// Whether a batch runs or waits.
    pub fn is_running(&self) -> bool {
        self.batch.as_ref().is_some_and(|batch| batch.ended.is_none())
    }
}

/// Re-encode `clips` with `template`: the question first (module doc, Asking). A batch that
/// runs takes no second one; the card says what it does.
pub fn ask(app: &mut App, ctx: &Context, clips: &[ClipId], template: Template) {
    if app.recodes.is_running() {
        let now = ctx.input(|input| input.time);
        app.toasts.info(now, t!("recode.runs"));
        return;
    }
    let settings = app.settings.settings();
    let entries: Vec<&ClipEntry> = clips.iter().filter_map(|id| app.library.entry(*id)).collect();
    let mut asked = Asked {
        count: entries.len(),
        template,
        made: None,
        bytes: ByteSize::from_bytes(entries.iter().map(|entry| entry.size.as_bytes()).sum()),
        with_copies: entries.iter().filter(|entry| standing_copies(entry).next().is_some()).count(),
        lowered: 0,
        example: Lowered::default(),
    };
    for entry in &entries {
        let recode = recode_of(template, settings, entry);
        let lowered = recode.lowered(&facts(entry));
        if lowered.is_lower() {
            asked.lowered += 1;
            if !asked.example.is_lower() {
                asked.example = lowered;
            }
        }
        if let [only] = entries.as_slice() {
            asked.made = Some(recode_of(template, settings, only).label());
        }
    }
    if asked.count == 0 {
        return;
    }
    let clips = entries.iter().map(|entry| entry.id).collect();
    app.recodes.asking = Some(Asking { clips, asked, is_new: true });
}

/// What `template` makes of the clip of `entry`: its game's recording settings as they are now.
fn recode_of(
    template: Template,
    settings: &bsp_model::settings::Settings,
    entry: &ClipEntry,
) -> Recode {
    template.recode(&settings.recording_for(&entry.sidecar.game))
}

fn facts(entry: &ClipEntry) -> bsp_model::settings::ClipFacts {
    let sidecar = &entry.sidecar;
    clip_facts(sidecar, sidecar.duration, sidecar.audio.len())
}

/// The add-ons whose copy of `entry` stands for its video.
fn standing_copies(entry: &ClipEntry) -> impl Iterator<Item = String> + '_ {
    let mut seen: Vec<&str> = Vec::new();
    entry.sidecar.copies.iter().filter(|copy| copy.stands_for_video).filter_map(move |copy| {
        let addon = copy.addon.as_str();
        if seen.contains(&addon) {
            return None;
        }
        seen.push(addon);
        Some(addon.to_owned())
    })
}

/// In the drawn pass: the question while it stands (module doc, Asking).
pub fn show(app: &mut App, ctx: &Context) {
    let Some(asking) = &mut app.recodes.asking else { return };
    let words = words::question(&asking.asked);
    let lines: Vec<&str> = words.lines.iter().map(String::as_str).collect();
    let question = dialog::Question {
        id: Id::unique("recode question"),
        title: &words.title,
        lines: &lines,
        yes: &words.yes,
        is_destructive: true,
        focus: Focus::Yes,
        is_new: asking.is_new,
    };
    let answer = dialog::ask(ctx, &question);
    asking.is_new = false;
    match answer {
        Answer::Open => {}
        Answer::No => app.recodes.asking = None,
        Answer::Yes => {
            if let Some(asking) = app.recodes.asking.take() {
                begin(app, ctx, asking.clips, asking.asked.template);
            }
        }
    }
}

/// Starts the batch the user said yes to.
fn begin(app: &mut App, ctx: &Context, clips: Vec<ClipId>, template: Template) {
    let items: Vec<Item> = clips
        .into_iter()
        .map(|clip| Item {
            clip,
            title: app.library.entry(clip).map_or_else(
                || t!("a_clip").to_owned(),
                |entry| ui_library::logic::words::title(&entry.sidecar),
            ),
            outcome: Outcome::Waiting,
        })
        .collect();
    app.recodes.batch = Some(Batch {
        template,
        waiting: (0..items.len()).collect(),
        clips: items,
        step: Step::Idle,
        uploads: Vec::new(),
        front: None,
        cancelled: false,
        started: ctx.input(|input| input.time),
        ended: None,
    });
    ctx.request_repaint();
}

/// Names the batch's clips again, in the language in use now.
pub fn retitle(app: &mut App) {
    for item in app.recodes.batch.iter_mut().flat_map(|batch| &mut batch.clips) {
        if let Some(entry) = app.library.entry(item.clip) {
            item.title = ui_library::logic::words::title(&entry.sidecar);
        }
    }
}

/// Once per pass, in its logic: the game in front, what the runs told, the uploads that are up,
/// the next clip, and the card's model for the export card to draw.
pub fn every_pass(app: &mut App, ctx: &Context) {
    if app.recodes.batch.as_ref().is_none_or(|batch| batch.ended.is_some()) {
        app.exports.recode_card = card(app);
        return;
    }
    follow_front(app);
    let mut has_ended = false;
    while let Ok((run, told)) = app.recodes.told.try_recv() {
        has_ended |= !matches!(told, Told::Progress(_));
        on_told(app, ctx, run, told);
    }
    follow_uploads(app, ctx);
    next(app, ctx);
    if has_ended && !app.recodes.encodes() {
        app.recodes.runs.rest();
    }
    end_when_done(app, ctx);
    app.exports.recode_card = card(app);
    if app.recodes.is_running() {
        ctx.request_repaint_after_secs(LOOK);
    }
}

/// Says pause or resume when the game in front changed.
fn follow_front(app: &mut App) {
    let front = super::exports::game_in_front(app);
    let Some(batch) = &mut app.recodes.batch else { return };
    if batch.front == front {
        return;
    }
    if let Step::Encoding { input, .. } = &batch.step {
        input.say(if front.is_some() { Word::Pause } else { Word::Resume });
    }
    batch.front = front;
}

/// Starts the next clip while nothing runs and no game is in front.
fn next(app: &mut App, ctx: &Context) {
    loop {
        let Some(batch) = &mut app.recodes.batch else { return };
        if !matches!(batch.step, Step::Idle) || batch.front.is_some() {
            return;
        }
        let Some(at) = batch.waiting.pop_front() else { return };
        let template = batch.template;
        let Some(item) = batch.clips.get(at) else { continue };
        let clip = item.clip;
        let Some(entry) = app.library.entry(clip).cloned() else {
            set(app, at, Outcome::Failed(text!("clip_gone").into()));
            continue;
        };
        if super::addons::moving::holds(app, clip) {
            let why = text!("recode.moving").into();
            set(app, at, Outcome::Failed(why));
            continue;
        }
        let recode = recode_of(template, app.settings.settings(), &entry);
        if recode.gains_nothing(entry.sidecar.video.codec, &facts(&entry)) {
            set(app, at, Outcome::Kept);
            continue;
        }
        if app.library.is_here(clip) {
            start_run(app, ctx, at, (&entry, recode), None);
            return;
        }
        let Some(addon) = standing_copies(&entry).next() else {
            set(app, at, Outcome::Failed(text!("recode.no_copy").into()));
            continue;
        };
        match app.addons.start(&addon, FETCH_VIDEO, Some(clip.to_string())) {
            Ok(job) => {
                if let Some(batch) = &mut app.recodes.batch {
                    batch.step = Step::Fetching { at, addon, job };
                }
                return;
            }
            Err(sentence) => set(app, at, Outcome::Failed(sentence)),
        }
    }
}

/// Starts the run of item `at` on `entry`; `fetched` is the add-on its video came from.
fn start_run(
    app: &mut App,
    ctx: &Context,
    at: usize,
    (entry, recode): (&ClipEntry, Recode),
    fetched: Option<String>,
) {
    app.recodes.count += 1;
    let run = app.recodes.count;
    let (tell, wake) = (app.recodes.tell.clone(), ctx.clone());
    let tell: Tell = Arc::new(move |told| {
        // The app is gone when nobody listens.
        if tell.send((run, told)).is_ok() {
            wake.request_repaint();
        }
    });
    let input = app.recodes.runs.start(entry.video_path.clone(), recode, tell);
    if let Some(batch) = &mut app.recodes.batch {
        if batch.front.is_some() {
            input.say(Word::Pause);
        }
        batch.step = Step::Encoding { at, run, input, part: 0.0, fetched };
    }
}

/// Records item `at`'s outcome.
fn set(app: &mut App, at: usize, outcome: Outcome) {
    if let Some(item) = app.recodes.batch.as_mut().and_then(|batch| batch.clips.get_mut(at)) {
        item.outcome = outcome;
    }
}

/// What run `run` told.
fn on_told(app: &mut App, ctx: &Context, run: u64, told: Told) {
    let Some(batch) = &mut app.recodes.batch else { return };
    let Step::Encoding { at, run: running, part, fetched, .. } = &mut batch.step else { return };
    if *running != run {
        return;
    }
    if let Told::Progress(now) = told {
        *part = now;
        return;
    }
    let (at, fetched) = (*at, fetched.take());
    batch.step = Step::Idle;
    let now = ctx.input(|input| input.time);
    match told {
        Told::Progress(_) => {}
        Told::Replaced(entry, before) => {
            let entry = *entry;
            let clip = entry.id;
            let saved =
                ByteSize::from_bytes(before.as_bytes().saturating_sub(entry.size.as_bytes()));
            set(app, at, Outcome::Replaced(saved));
            let addons: Vec<String> = standing_copies(&entry).collect();
            let (size, modified) = (entry.size, entry.modified);
            app.library.put(entry);
            app.library.refresh(&app.background);
            app.stage.let_go(clip);
            app.stage.reload(&app.library, clip);
            let mut sent = Vec::new();
            for addon in addons {
                match app.addons.start(&addon, UPLOAD_EDITED, Some(clip.to_string())) {
                    Ok(_) => sent.push(addon),
                    Err(sentence) => upload_failed(app, at, &sentence),
                }
            }
            if sent.is_empty() {
                if let Some(addon) = fetched {
                    remove(app, &addon, clip, now);
                }
            } else if let Some(batch) = &mut app.recodes.batch {
                batch.uploads.push(Upload {
                    at,
                    clip,
                    size,
                    modified,
                    addons: sent,
                    remove: fetched,
                });
            }
        }
        Told::NotSmaller | Told::Failed(_) | Told::Cancelled => {
            let outcome = match told {
                Told::NotSmaller => Outcome::Kept,
                Told::Failed(sentence) => Outcome::Failed(sentence),
                _ => Outcome::Cancelled,
            };
            set(app, at, outcome);
            // The video fetched for the run leaves again; the clip is as it was.
            let clip = app
                .recodes
                .batch
                .as_ref()
                .and_then(|batch| batch.clips.get(at))
                .map(|item| item.clip);
            if let (Some(addon), Some(clip)) = (fetched, clip) {
                remove(app, &addon, clip, now);
            }
        }
    }
}

/// Item `at` is re-encoded here, but a copy did not take the new video.
fn upload_failed(app: &mut App, at: usize, why: &Kept) {
    set(app, at, Outcome::Failed(kept!("recode.copy_old", why)));
}

/// Asks add-on `addon` to take the video of `clip` off this PC; its end is no toast.
fn remove(app: &mut App, addon: &str, clip: ClipId, now: f64) {
    match app.addons.start(addon, REMOVE_FROM_PC, Some(clip.to_string())) {
        Ok(job) => app.recodes.quiet.push(job),
        Err(sentence) => app.toasts.info(now, t!("video_stays", why = &sentence)),
    }
}

/// The uploads whose copies now name the new video, or whose add-on says they failed.
fn follow_uploads(app: &mut App, ctx: &Context) {
    let now = ctx.input(|input| input.time);
    let Some(batch) = &mut app.recodes.batch else { return };
    let mut uploads = std::mem::take(&mut batch.uploads);
    let mut failed = Vec::new();
    for upload in &mut uploads {
        let (entry, sent) = (app.library.entry(upload.clip), (upload.size, upload.modified));
        upload.addons.retain(|addon| !entry.is_some_and(|entry| is_up(entry, addon, sent)));
        let slot = app.addons.live(&upload.clip.to_string()).map(|on| on.slot);
        if let Some(slot) = slot.filter(|slot| slot.phase == Some(Phase::Failed)) {
            let sentence =
                slot.line.map_or_else(|| text!("upload_failed").into(), |l| l.text.into());
            failed.push((upload.at, sentence));
            upload.addons.clear();
            upload.remove = None;
        }
    }
    let (up, going): (Vec<Upload>, Vec<Upload>) =
        uploads.into_iter().partition(|upload| upload.addons.is_empty());
    if let Some(batch) = &mut app.recodes.batch {
        batch.uploads = going;
    }
    for (at, sentence) in failed {
        upload_failed(app, at, &sentence);
    }
    for upload in up {
        if let Some(addon) = upload.remove {
            remove(app, &addon, upload.clip, now);
        }
    }
}

/// Whether `addon`'s copy of the clip of `entry` names the video sent, by its size and
/// modified time: the add-on writes that entry and says the clip changed (as `addons::trim`
/// reads an upload's end).
fn is_up(entry: &ClipEntry, addon: &str, (size, modified): (ByteSize, WallTime)) -> bool {
    entry.sidecar.copies.iter().any(|copy| {
        copy.addon.as_str() == addon
            && copy.stands_for_video
            && copy.size == size
            && copy.file_modified == modified
    })
}

/// Takes `note` when it ends a job of the batch (a fetch, a removal); whether it did.
pub fn on_note(app: &mut App, ctx: &Context, note: &Note) -> bool {
    let Note::Finished { job: number, result, .. } = note else { return false };
    if let Some(at) = app.recodes.quiet.iter().position(|quiet| quiet == number) {
        app.recodes.quiet.swap_remove(at);
        if let Err(sentence) = result {
            let now = ctx.input(|input| input.time);
            app.toasts.info(now, t!("video_stays", why = sentence));
        }
        app.library.refresh(&app.background);
        return true;
    }
    let Some(batch) = &mut app.recodes.batch else { return false };
    let Step::Fetching { at, addon, job } = &batch.step else { return false };
    if job != number {
        return false;
    }
    let (at, addon, template, cancelled) = (*at, addon.clone(), batch.template, batch.cancelled);
    let clip = batch.clips.get(at).map(|item| item.clip);
    batch.step = Step::Idle;
    match result {
        Ok(_) if cancelled => {
            // The fetch ended as the user cancelled: the video leaves again, nothing changed.
            set(app, at, Outcome::Cancelled);
            if let Some(clip) = clip {
                let now = ctx.input(|input| input.time);
                remove(app, &addon, clip, now);
            }
        }
        Ok(_) => {
            let entry = clip.and_then(|clip| app.library.entry(clip).cloned());
            app.library.refresh(&app.background);
            if let Some(entry) = entry {
                let recode = recode_of(template, app.settings.settings(), &entry);
                start_run(app, ctx, at, (&entry, recode), Some(addon));
            } else {
                let gone = text!("clip_gone").into();
                set(app, at, Outcome::Failed(gone));
            }
        }
        Err(_) if cancelled => set(app, at, Outcome::Cancelled),
        Err(sentence) => set(app, at, Outcome::Failed(sentence.clone())),
    }
    true
}

/// The card's X while the batch runs: the clips not reached stay, the running one ends. The
/// uploads that began go on in their add-ons, which the batch no longer waits for; a video
/// fetched for one stays on this PC, where the add-on's own rules find it.
fn cancel(app: &mut App) {
    let Some(batch) = &mut app.recodes.batch else { return };
    batch.cancelled = true;
    batch.uploads.clear();
    for at in std::mem::take(&mut batch.waiting) {
        if let Some(item) = batch.clips.get_mut(at) {
            item.outcome = Outcome::Cancelled;
        }
    }
    match &batch.step {
        Step::Encoding { input, .. } => input.say(Word::Cancel),
        Step::Fetching { at, addon, job } => {
            if let Some(item) = batch.clips.get_mut(*at) {
                item.outcome = Outcome::Cancelled;
            }
            app.addons.cancel(addon, *job);
        }
        Step::Idle => {}
    }
}

/// The batch ended once every clip ran and every upload is up.
fn end_when_done(app: &mut App, ctx: &Context) {
    let now = ctx.input(|input| input.time);
    let Some(batch) = &mut app.recodes.batch else { return };
    let busy = !batch.waiting.is_empty() || !matches!(batch.step, Step::Idle);
    if busy || !batch.uploads.is_empty() || batch.ended.is_some() {
        return;
    }
    #[expect(clippy::cast_possible_truncation, reason = "seconds of a batch")]
    let took = TimeSpan::from_millis(((now - batch.started).max(0.0) * 1000.0) as i64);
    batch.ended = Some(time_text::clock(took));
}

/// What came of the clips of a batch that ended and took `took`.
fn sum(clips: &[Item], took: &str) -> Ended {
    let mut ended = Ended { of: clips.len(), took: took.to_owned(), ..Ended::default() };
    for item in clips {
        match &item.outcome {
            Outcome::Replaced(saved) => {
                ended.replaced += 1;
                ended.saved = ByteSize::from_bytes(ended.saved.as_bytes() + saved.as_bytes());
            }
            Outcome::Kept => ended.kept += 1,
            Outcome::Failed(sentence) => {
                ended.failures.push((item.title.clone(), sentence.said()));
            }
            Outcome::Cancelled | Outcome::Waiting => ended.cancelled += 1,
        }
    }
    ended
}

/// The card's model now, for the export card to draw above its own (module doc, The card).
fn card(app: &App) -> Option<Standing> {
    let batch = app.recodes.batch.as_ref()?;
    if let Some(took) = &batch.ended {
        return Some(Standing::Ended(sum(&batch.clips, took)));
    }
    let (at, doing) = match &batch.step {
        Step::Fetching { at, .. } => {
            let clip = batch.clips.get(*at).map(|item| item.clip.to_string()).unwrap_or_default();
            (*at, Doing::Getting(fetched(app, &clip)))
        }
        Step::Encoding { at, part, .. } => (*at, Doing::Encoding(*part)),
        Step::Idle if batch.waiting.is_empty() => {
            return Some(Standing::Uploading(batch.uploads.len()));
        }
        Step::Idle => (batch.waiting.front().copied().unwrap_or(0), Doing::Encoding(0.0)),
    };
    let done =
        batch.clips.len() - batch.waiting.len() - usize::from(!matches!(batch.step, Step::Idle));
    Some(Standing::Running {
        at: done + 1,
        of: batch.clips.len(),
        clip: batch.clips.get(at).map(|item| item.title.clone()).unwrap_or_default(),
        template: batch.template.name(),
        doing,
        waits_for: batch.front.clone(),
    })
}

/// The part of `clip` its fetch brought, 0 to 1, once the add-on says.
fn fetched(app: &App, clip: &str) -> Option<f32> {
    let slot = app.addons.live(clip)?.slot;
    let progress = slot.progress.filter(|_| slot.phase.is_none())?;
    #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
    let part =
        (progress.done.min(progress.total) as f32 / progress.total.max(1) as f32).clamp(0.0, 1.0);
    Some(part)
}

/// What the user took on the card: its X cancels a running batch or closes an ended one.
pub fn on_act(app: &mut App, act: Act) {
    match act {
        Act::CancelAll | Act::Cancel => cancel(app),
        Act::Close if app.recodes.batch.as_ref().is_some_and(|batch| batch.ended.is_some()) => {
            app.recodes.batch = None;
        }
        _ => {}
    }
}
