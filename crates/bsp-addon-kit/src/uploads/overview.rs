//! What a storage add-on's page shows of its uploads ([`Overview`], drawn by
//! `crate::view::uploads`), and what the control thread keeps from round to round to know it
//! ([`Counting`]). Both upload loops, the S3 add-on's and the kit's, hand over what a round found
//! ([`Look`]) and show what comes back.
//!
//! - **The line** ([`State`]) is true whatever holds the uploads. Everything is up only when
//!   neither a clip nor a file beside one is left, and before the first read of the library the
//!   figures are not known, which is not zero.
//! - **The figures** come from the library as it was last read; a clip that went since counts at
//!   once. A page that opens wants them now ([`Counting::want`]), also while a game runs or the
//!   uploads are paused: the loop reads the library once for it and starts nothing by that.
//! - **The run** (`crate::uploads::stretch`) is what goes up in one stretch, from the first clip to
//!   the last of the queue. A clip a gate holds counts only once it may go.
//! - **The page is drawn** at most once per [`TICK`] while something moves by itself, and at once
//!   for what the user did ([`Drawn`]).
//!
//! What is kept is bounded by the library: an id per clip with a copy, a number per clip on its way.

use std::collections::HashSet;

use bsp_cloud::gate::WaitReason;
use bsp_cloud::plan::Plan;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Text, text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::Timestamp;
use bsp_store::library::ClipEntry;

use super::gates::TICK;
use super::jobs::{Row, Running, What};
use super::stretch::{Bar, Flight, Next, Stretch};
pub use super::stretch::{Left, Run, Share};
use crate::beside::Behind;

/// Why clips the user asked for wait while their video still changes.
pub const SETTLING: Text = text!("uploads.settling");

/// What the page shows of the uploads (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    pub state: State,
    /// The clips on their way, in the order they started.
    pub going: Vec<Going>,
    /// The clips that are due and not on their way; `None` before the library was read.
    pub queued: Option<usize>,
    /// The clips of this library with a checked copy at the place; `None` before it was read.
    pub stored: Option<usize>,
    /// While clips are on their way.
    pub run: Option<Run>,
    /// While files beside videos that are up are left to send.
    pub details: Option<Details>,
    pub failed: Option<Failed>,
    /// What an upload on its way waits out now.
    pub trouble: Option<String>,
    /// The user's asks to try again the control thread took.
    pub tries: u64,
}

/// What the uploads do now; each reason in the user's words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// The library was not read yet.
    #[default]
    Looking,
    UpToDate,
    /// Nothing is left but what failed.
    Partly,
    /// Clips are on their way; what holds the others, if anything does.
    Going(Option<String>),
    /// Files beside videos alone.
    Details,
    /// The speed test before the first clip.
    Testing,
    /// What goes first ends before the first clip starts.
    Starting,
    /// The place is not ready.
    NotReady(String),
    /// A gate that opens by itself.
    Held(String),
    /// A wait whose sentence says it all: the clips still change, or a game just ended.
    Waiting(String),
    Paused,
    Stopped(String),
}

/// A clip on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Going {
    pub clip: String,
    pub title: String,
    pub done: u64,
    pub total: u64,
}

/// The clips whose files beside the video went in this stretch, of all that are to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Details {
    pub share: Share,
    pub done: usize,
    pub total: usize,
}

/// What did not go and rests for a while.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub clips: usize,
    /// The clips of which only files beside the video did not go.
    pub details: usize,
    pub why: String,
}

/// What a round found, for [`Counting::overview`].
pub struct Look<'a> {
    pub now: Timestamp,
    /// `None` before a place is set up.
    pub target: Option<&'a TargetId>,
    pub row: &'a Row,
    /// The clips here as the library was last read, and the plan over them.
    pub entries: &'a [ClipEntry],
    pub plan: &'a Plan,
    pub behind: &'a Behind,
    /// How many clips failed, and why the last one did.
    pub failed: (usize, Option<String>),
    /// The refusal that stops the uploads.
    pub halted: Option<String>,
    pub is_paused: bool,
    /// The closed gate and its words.
    pub reason: Option<(WaitReason, String)>,
}

/// What the control thread keeps for the overview (module doc).
#[derive(Debug, Default)]
pub struct Counting {
    /// The clips with a checked copy at this place, by the last read and what went since.
    stored: Option<(TargetId, HashSet<ClipId>)>,
    run: Stretch,
    details: Bar,
    tries: u64,
    is_wanted: bool,
}

impl Counting {
    /// The page wants the figures now (module doc).
    pub const fn want(&mut self) {
        self.is_wanted = true;
    }

    pub const fn is_wanted(&self) -> bool {
        self.is_wanted
    }

    /// The user asked to try again what failed.
    pub const fn tried(&mut self) {
        self.tries += 1;
        self.is_wanted = true;
    }

    /// The library was read: the clips whose video is `here`, and those only on a copy (`away`).
    pub fn read(
        &mut self,
        (here, away): (&[ClipEntry], &[ClipEntry]),
        (addon, target): (&AddonId, &TargetId),
    ) {
        self.is_wanted = false;
        let is_stored = |entry: &&ClipEntry| {
            CloudCopy::on_addon(&entry.sidecar, addon.as_str(), target)
                .is_some_and(|copy| copy.verified)
        };
        let stored = here.iter().chain(away).filter(is_stored).map(|entry| entry.id).collect();
        self.stored = Some((target.clone(), stored));
    }

    /// `clip` of `size` bytes went to `target`; `verified` when its copy was checked.
    pub fn went(&mut self, target: &TargetId, (clip, size): (ClipId, u64), verified: bool) {
        self.run.went(clip, size);
        if let Some((of, stored)) = &mut self.stored
            && of == target
            && verified
        {
            stored.insert(clip);
        }
    }

    /// What the page shows from now on.
    pub fn overview(&mut self, look: &Look<'_>) -> Overview {
        let flights: Vec<Flight> = look.row.jobs().iter().filter_map(flight).collect();
        let stored = self.stored.as_ref().filter(|(of, _)| Some(of) == look.target);
        let stored = stored.map(|(_, clips)| clips.len());
        let flies = |clip| flights.iter().any(|flight| flight.clip == clip);
        let due = look.plan.due.iter().filter(|due| !flies(due.clip));
        let queued = stored.map(|_| due.clone().count() + look.plan.held.len());
        let holds_own = look.reason.as_ref().is_some_and(|(reason, _)| reason.automatic_only());
        let next = due.filter_map(|due| {
            let size = look.entries.get(due.entry)?.size.as_bytes();
            Some((due.clip, size, due.asked || !holds_own))
        });
        let next: Vec<Next> = next.collect();
        let run = self.run.sample(look.now, (&flights, &next), look.row.own_sent());
        let (done, left) = (look.behind.done(), look.behind.left());
        let share = self.details.step(count(done), count(left));
        let details = (left > 0).then_some(Details { share, done, total: done + left });
        let entry = |clip| look.entries.iter().find(|entry| entry.id == clip);
        let going = flights.iter().map(|flight| Going {
            clip: flight.clip.to_string(),
            title: entry(flight.clip).map(|entry| entry.sidecar.shown_title()).unwrap_or_default(),
            done: flight.done,
            total: flight.total,
        });
        let mut jobs = look.row.jobs().iter().filter(|job| !job.is_stopping());
        Overview {
            state: state(look, !flights.is_empty(), (queued, left)),
            going: going.collect(),
            queued,
            stored,
            run,
            details,
            failed: failed(look),
            trouble: jobs.find_map(|job| job.progress().problem()).map(|why| why.said()),
            tries: self.tries,
        }
    }
}

fn failed(look: &Look<'_>) -> Option<Failed> {
    let (clips, why) = &look.failed;
    let details = look.behind.resting();
    let why = why.clone().or_else(|| look.behind.why())?;
    Some(Failed { clips: *clips, details, why })
}

/// The page's line (module doc); `queued` clips and the files beside `details` more are left.
fn state(look: &Look<'_>, is_going: bool, (queued, details): (Option<usize>, usize)) -> State {
    let runs = |wanted: fn(What) -> bool| {
        look.row.jobs().iter().any(|job| !job.is_stopping() && wanted(job.what()))
    };
    if let Some(why) = &look.halted {
        return State::Stopped(why.clone());
    }
    if look.is_paused {
        return State::Paused;
    }
    let held = look.reason.as_ref();
    if is_going {
        let is_left = queued.unwrap_or(0) + details > 0;
        return State::Going(held.filter(|_| is_left).map(|(_, why)| why.clone()));
    }
    if let Some((_, why)) = held.filter(|(reason, _)| is_module(*reason)) {
        return State::NotReady(why.clone());
    }
    let Some(queued) = queued else { return State::Looking };
    if runs(|what| matches!(what, What::Beside(_))) {
        return State::Details;
    }
    // What rests is left, and only the time or the user moves it.
    if queued == 0 && details == look.behind.resting() {
        let is_whole = details == 0 && look.failed.0 == 0;
        return if is_whole { State::UpToDate } else { State::Partly };
    }
    match held {
        Some((WaitReason::AfterGame, why)) => State::Waiting(why.clone()),
        Some((_, why)) => State::Held(why.clone()),
        None if runs(|what| what == What::Measure) => State::Testing,
        None if details == 0 && look.plan.due.is_empty() => {
            State::Waiting(SETTLING.get().to_owned())
        }
        None => State::Starting,
    }
}

/// The gates of the place itself, which hold whatever there is to send.
const fn is_module(reason: WaitReason) -> bool {
    matches!(
        reason,
        WaitReason::ModuleOff
            | WaitReason::NoTarget
            | WaitReason::KeysMissing
            | WaitReason::NotTested
    )
}

fn flight(job: &Running) -> Option<Flight> {
    let (clip, size) = job.going()?;
    let (done, total) = job.progress().bytes();
    let total = if total == 0 { size.as_bytes() } else { total };
    Some(Flight { clip, done: done.min(total), total })
}

fn count(clips: usize) -> u64 {
    u64::try_from(clips).unwrap_or(u64::MAX)
}

/// When the page was last drawn anew (module doc).
#[derive(Debug, Default)]
pub struct Drawn {
    at: Option<Timestamp>,
    is_owed: bool,
    is_told: bool,
}

impl Drawn {
    /// The user, or work they started, said something: what follows from it draws at once.
    pub const fn told(&mut self) {
        self.is_told = true;
    }

    /// Whether to draw now: `is_new` when the page shows another thing than before, `at_once` when
    /// no round follows by itself.
    pub fn is_due(&mut self, now: Timestamp, is_new: bool, at_once: bool) -> bool {
        let at_once = std::mem::take(&mut self.is_told) || at_once;
        self.is_owed |= is_new;
        let is_time = self.at.is_none_or(|at| now < at || now.since(at) >= TICK);
        if !self.is_owed || !(at_once || is_time) {
            return false;
        }
        self.is_owed = false;
        self.at = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;

    use super::*;

    /// What moves by itself draws the page once a second and is not lost; what the user did draws
    /// at once, and nothing new draws nothing.
    #[test]
    fn the_page_is_drawn_at_most_once_a_second_by_itself() {
        let at = |millis| Timestamp::from_hns(1) + TimeSpan::from_millis(millis);
        let mut drawn = Drawn::default();
        assert!(drawn.is_due(at(0), true, false));
        assert!(!drawn.is_due(at(500), true, false), "too soon");
        assert!(drawn.is_due(at(1_000), false, false), "what was owed");
        assert!(!drawn.is_due(at(9_000), false, true), "nothing new");
        assert!(drawn.is_due(at(9_000), true, true) && drawn.is_due(at(9_000), true, true));
        drawn.told();
        assert!(drawn.is_due(at(9_000), true, false) && !drawn.is_due(at(9_000), true, false));
    }
}
