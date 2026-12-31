//! Retention at start (rule `desktop`, Clip library): once the library's first scan is in and no
//! game runs, the plan (`bsp_store::retention::plan`, pure, on the UI thread: one pass over the
//! clips) picks what goes, and a worker deletes those clips for good. The activity log names what
//! went and what stayed; the library reads the folder again. Nothing toasts: the user did not ask
//! (UW-02).
//!
//! # While a game runs
//! The pass touches the disk (a delete per file, then a read of the folder), so it keeps that work
//! away from a game: it waits while the recorder reports a game (`RecorderState::game` over the
//! link) and runs [`AFTER_GAME`] after the app first saw the game gone. The delay is our own: the
//! game's own writes at its exit are done by then, and a game that comes back at once (a crash and
//! a restart, a launcher that starts it again) holds the pass again. While the link still looks for
//! the recorder or waits for its first status, the pass waits as well, because the recorder may be
//! running a game the app has not heard of yet. With no recorder (not running, missing, failed)
//! nothing can tell of a game, and the pass runs at once, as it did before. The delay counts the
//! frames' input time, like the settings' debounce, and a pass that waits for it asks for one
//! repaint when it is due.
//!
//! A clip whose copy stands for its video keeps that video while the copy's add-on is missing or
//! switched off (`bsp_store::retention`, Held): the shell hands in the usable add-ons.
//!
//! A clip the move of clips has on its way is not the limits': it is neither counted nor taken
//! (`super::addons::moving`), and each clip is looked at again directly before its delete
//! (`bsp_store::retention`, Decided again).
//!
//! The delete is a seam ([`Delete`]): [`delete_for_good`] in the app and the walkthroughs, a
//! refusal in a shot start (`crate::shot`).

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bsp_i18n::t;
use bsp_model::ids::ClipId;
use bsp_model::settings::StorageSettings;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, DeleteOutcome, KeptReason};
use bsp_store::retention::{self, Limits, Reason, RetentionPlan, UsableAddons};
use ui_base::runtime::{Background, Task, TaskPoll};
use ui_settings::Level;

use super::link::{Link, LinkState};

/// Deletes clips and says which went; an error when it may not delete at all (a shot start).
pub type Delete = fn(&Catalogue, &[ClipEntry], &Limits) -> io::Result<DeleteOutcome>;

/// Retention's delete in the app: the clips' files go for good ([`Limits::enforce`]).
#[expect(
    clippy::unnecessary_wraps,
    reason = "it fills the Delete seam, whose shot start refuses with an error"
)]
pub fn delete_for_good(
    library: &Catalogue,
    entries: &[ClipEntry],
    limits: &Limits,
) -> io::Result<DeleteOutcome> {
    Ok(limits.enforce(library, entries))
}

/// How long after a game's end the pass waits, in seconds of input time (module doc, our own).
const AFTER_GAME: f64 = 10.0;

struct Outcome {
    plan: RetentionPlan,
    result: io::Result<DeleteOutcome>,
}

enum Run {
    /// Until the library's first scan is in.
    Waiting,
    /// The first scan is in; the pass waits for no game (module doc, While a game runs).
    Held(Seen),
    Running(Task<Outcome>),
    Done,
}

/// What the recorder link tells of games now (module doc, While a game runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorder {
    /// The link looks for the recorder or waits for its first status.
    Unknown,
    Game,
    NoGame,
}

impl Recorder {
    pub fn of(link: &Link) -> Self {
        match (link.state(), link.status()) {
            (LinkState::Connected, Some(status)) if status.state.game().is_some() => Self::Game,
            (LinkState::Connected, None) | (LinkState::Connecting | LinkState::Starting, _) => {
                Self::Unknown
            }
            (LinkState::Connected, Some(_))
            | (LinkState::Offline | LinkState::Missing | LinkState::Failed(_), _) => Self::NoGame,
        }
    }
}

/// Whether a game may run now: the recorder reports one, or the link does not know yet.
pub fn game_may_run(link: &Link) -> bool {
    Recorder::of(link) != Recorder::NoGame
}

/// What the held pass has seen of games.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    NoGame,
    Game,
    /// The game was first seen gone at this input time.
    GoneSince(f64),
}

/// What the held pass does in this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gate {
    Hold,
    /// Hold, and look again in this many seconds.
    HoldFor(f64),
    Go,
}

/// One frame of the held pass (module doc, While a game runs): what it has seen next, and whether
/// it runs.
pub fn gate(seen: Seen, recorder: Recorder, now: f64) -> (Seen, Gate) {
    match (seen, recorder) {
        (_, Recorder::Unknown) => (seen, Gate::Hold),
        (_, Recorder::Game) => (Seen::Game, Gate::Hold),
        (Seen::NoGame, Recorder::NoGame) => (Seen::NoGame, Gate::Go),
        (Seen::Game, Recorder::NoGame) => (Seen::GoneSince(now), Gate::HoldFor(AFTER_GAME)),
        (Seen::GoneSince(since), Recorder::NoGame) => {
            let left = AFTER_GAME - (now - since);
            (seen, if left > 0.0 { Gate::HoldFor(left) } else { Gate::Go })
        }
    }
}

pub struct Retention {
    run: Run,
    delete: Delete,
}

/// What a finished run tells the shell.
pub struct Finished {
    /// The activity log's lines.
    pub lines: Vec<(Level, String)>,
    /// Clips went, so the library reads the folder again.
    pub changed: bool,
}

impl Retention {
    pub fn new(delete: Delete) -> Self {
        Self { run: Run::Waiting, delete }
    }

    /// Plans over `entries` (the library once its first scan is in, without the clips on their way,
    /// which the file `moving` names) with the add-ons usable now
    /// and starts the removal, once per start, as soon as no game runs (module doc, While a game
    /// runs); until then every call holds it, and a call that holds it for the delay after a game
    /// asks `ctx` for one repaint when the delay is over. A call that holds it asks for no entries.
    pub fn start(
        &mut self,
        library: &Arc<Catalogue>,
        (entries, addons): (impl FnOnce() -> Vec<Arc<ClipEntry>>, &UsableAddons),
        (storage, moving): (&StorageSettings, PathBuf),
        now: WallTime,
        link: &Link,
        (ctx, background): (&egui::Context, &Background),
    ) {
        let seen = match self.run {
            Run::Waiting => Seen::NoGame,
            Run::Held(seen) => seen,
            Run::Running(_) | Run::Done => return,
        };
        let (seen, decision) = gate(seen, Recorder::of(link), ctx.input(|input| input.time));
        match decision {
            Gate::Hold => self.run = Run::Held(seen),
            Gate::HoldFor(secs) => {
                self.run = Run::Held(seen);
                ctx.request_repaint_after(Duration::from_secs_f64(secs));
            }
            Gate::Go => {
                self.remove(library, (&entries(), addons), (storage, moving), now, background);
            }
        }
    }

    fn remove(
        &mut self,
        library: &Arc<Catalogue>,
        (entries, addons): (&[Arc<ClipEntry>], &UsableAddons),
        (storage, moving): (&StorageSettings, PathBuf),
        now: WallTime,
        background: &Background,
    ) {
        let plan = retention::plan(entries, storage, addons, now);
        if plan.remove.is_empty() {
            self.run = Run::Done;
            return;
        }
        let chosen: HashSet<ClipId> = plan.remove.iter().map(|removal| removal.id).collect();
        let going = entries.iter().filter(|entry| chosen.contains(&entry.id));
        let going: Vec<ClipEntry> = going.map(|entry| ClipEntry::clone(entry)).collect();
        let (delete, library) = (self.delete, Arc::clone(library));
        let rule = rule(&plan, storage.max_age_days);
        let limits = Limits { usable: addons.clone(), moving, rule };
        self.run = Run::Running(
            background.spawn(move || Outcome { result: delete(&library, &going, &limits), plan }),
        );
    }

    /// Whether the run still waits for the library's first scan (the walkthroughs' settle).
    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        matches!(self.run, Run::Waiting)
    }

    /// Whether the pass has not started yet: [`Self::start`] still has work.
    pub fn is_pending(&self) -> bool {
        matches!(self.run, Run::Waiting | Run::Held(_))
    }

    /// Whether the first scan is in and the pass waits for no game.
    #[cfg(test)]
    pub fn is_held(&self) -> bool {
        matches!(self.run, Run::Held(_))
    }

    /// The finished run, once.
    pub fn poll(&mut self, max_age_days: Option<u32>) -> Option<Finished> {
        let Run::Running(task) = &mut self.run else { return None };
        let outcome = match task.poll() {
            TaskPoll::Pending => return None,
            TaskPoll::Done(outcome) => outcome,
            TaskPoll::Lost => {
                self.run = Run::Done;
                let line = (Level::Error, t!("retention.stopped").to_owned());
                return Some(Finished { lines: vec![line], changed: true });
            }
        };
        self.run = Run::Done;
        let changed = outcome.result.as_ref().is_ok_and(|done| !done.deleted.is_empty());
        Some(Finished { lines: report(&outcome.plan, &outcome.result, max_age_days), changed })
    }
}

/// The activity log's words for a run.
fn report(
    plan: &RetentionPlan,
    result: &io::Result<DeleteOutcome>,
    max_age_days: Option<u32>,
) -> Vec<(Level, String)> {
    let done = match result {
        Ok(done) => done,
        Err(error) => {
            let line = t!("retention.failed", error = error.to_string());
            return vec![(Level::Error, line)];
        }
    };
    let mut lines = Vec::new();
    let went: HashSet<ClipId> = done.deleted.iter().copied().collect();
    let removed = plan.remove.iter().filter(|removal| went.contains(&removal.id));
    let (mut old, mut over, mut freed) = (0_usize, 0_usize, ByteSize::default());
    for removal in removed {
        match removal.reason {
            Reason::TooOld => old += 1,
            Reason::OverBudget => over += 1,
        }
        freed = freed.saturating_add(removal.size);
    }
    if old + over > 0 {
        lines.push((
            Level::Info,
            t!(
                "retention.deleted",
                count = old + over,
                freed = freed.to_string(),
                why = why(old, over, max_age_days)
            ),
        ));
    }
    // A clip that changed since the plan stays by the rules, not for a file that is in use.
    let held = done.kept.iter().filter(|kept| kept.reason != KeptReason::Changed).count();
    if held > 0 {
        lines.push((Level::Warning, t!("retention.kept", count = held)));
    }
    lines
}

/// The rule a plan enforces, for the log, over the whole plan.
fn rule(plan: &RetentionPlan, max_age_days: Option<u32>) -> String {
    let count = |wanted| plan.remove.iter().filter(|removal| removal.reason == wanted).count();
    let (old, over) = (count(Reason::TooOld), count(Reason::OverBudget));
    let days = max_age_days.unwrap_or_default();
    format!("{old} older than {days} days, {over} over their storage budget")
}

/// "1 older than 30 days, 2 over their storage budget": the parts that are not zero.
fn why(old: usize, over: usize, max_age_days: Option<u32>) -> String {
    let mut parts = Vec::new();
    if old > 0 {
        let days = max_age_days.unwrap_or_default();
        parts.push(t!("retention.old", old, days));
    }
    if over > 0 {
        parts.push(t!("retention.over", over));
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use std::io;

    use bsp_model::ids::ClipId;
    use bsp_model::time::WallTime;
    use bsp_model::units::ByteSize;
    use bsp_store::library::{DeleteOutcome, KeptClip, KeptReason, Removes};
    use bsp_store::retention::{Reason, Removal, RetentionPlan};
    use ui_settings::Level;

    use super::{AFTER_GAME, Gate, Recorder, Seen, gate, report};

    /// What the held pass does in each frame of `frames`: what the link tells, at which input time.
    fn gates(frames: &[(Recorder, f64)]) -> Vec<Gate> {
        let mut seen = Seen::NoGame;
        let mut out = Vec::new();
        for &(recorder, now) in frames {
            let (next, decision) = gate(seen, recorder, now);
            seen = next;
            out.push(decision);
        }
        out
    }

    #[test]
    fn the_pass_waits_while_a_game_runs_and_for_the_delay_after_it() {
        use Recorder::{Game, NoGame, Unknown};
        assert_eq!(gates(&[(NoGame, 0.0)]), [Gate::Go], "no game: at once");
        assert_eq!(
            gates(&[(Unknown, 0.0), (Unknown, 30.0), (NoGame, 31.0)]),
            [Gate::Hold, Gate::Hold, Gate::Go],
            "the link had not told yet, and then no game ran"
        );
        let game_ends_at_100 = [(Game, 1.0), (Game, 99.0), (NoGame, 100.0), (NoGame, 104.0)];
        assert_eq!(
            gates(&game_ends_at_100),
            [Gate::Hold, Gate::Hold, Gate::HoldFor(AFTER_GAME), Gate::HoldFor(AFTER_GAME - 4.0)]
        );
        let mut done = game_ends_at_100.to_vec();
        done.push((NoGame, 100.0 + AFTER_GAME));
        assert_eq!(gates(&done).last(), Some(&Gate::Go));
        // A game that comes back within the delay holds the pass again; its own end starts the
        // delay anew, counted from the first frame that saw it gone, however long it ran unseen.
        let back = [(Game, 1.0), (NoGame, 100.0), (Game, 105.0), (NoGame, 4_000.0)];
        assert_eq!(gates(&back)[2..], [Gate::Hold, Gate::HoldFor(AFTER_GAME)]);
    }

    fn removal(id: u128, reason: Reason) -> Removal {
        Removal {
            id: ClipId::from_u128(id),
            reason,
            removes: Removes::WholeClip,
            size: ByteSize::from_mib(500),
            created: WallTime::default(),
        }
    }

    #[test]
    fn the_log_names_what_went_why_and_what_stayed() {
        let plan = RetentionPlan {
            remove: vec![
                removal(1, Reason::TooOld),
                removal(2, Reason::OverBudget),
                removal(3, Reason::OverBudget),
                removal(4, Reason::OverBudget),
            ],
            freed: ByteSize::from_mib(2_000),
        };
        let kept = |id, reason| KeptClip { id: ClipId::from_u128(id), reason };
        let done = DeleteOutcome {
            deleted: vec![ClipId::from_u128(1), ClipId::from_u128(2)],
            kept: vec![
                kept(3, KeptReason::Failed("in use".to_owned())),
                kept(4, KeptReason::Failed("access denied".to_owned())),
                kept(5, KeptReason::Changed),
            ],
        };
        let lines = report(&plan, &Ok(done), Some(30));
        assert_eq!(
            lines,
            [
                (
                    Level::Info,
                    "Retention deleted 2 clips (1.0\u{a0}GB): 1 older than 30\u{a0}days, 1 over their storage budget.".to_owned()
                ),
                (
                    Level::Warning,
                    "Retention left 2 clips in place: Windows kept the files, another program may have them open.".to_owned()
                ),
            ]
        );
        let failed = report(&plan, &Err(io::Error::other("the shell refused")), None);
        assert_eq!(failed[0].0, Level::Error);
    }
}
