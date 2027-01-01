//! The clips of one batch of uploads or downloads and how far they are together. Plain state over
//! what the storages told, so the tests need no window and no storage.
//!
//! - **An upload** is only asked for by its job. From the first slots that come after the job's end
//!   the storage's slot for the clip says how it stands. Slots from before say nothing of it: they
//!   may still hold an earlier upload of the same clip. A clip the slots no longer name is up when its
//!   copy is, else the user stopped it.
//! - **A Bring back** is its job: its progress, and its end.
//! - **How far** ([`Sum`]) counts bytes. A clip that failed or was stopped leaves the sum: the bar
//!   is over what still goes or went.
//! - **The speed** is what moved within the last [`WINDOW`] seconds. What a clip had already when it
//!   began, as one that goes on where it was stopped does, did not move now.

use std::collections::{HashMap, VecDeque};

use bsp_i18n::{Kept, text};
use bsp_ipc::storage::message::Progress;
use bsp_ipc::storage::message::slot::{ClipSlot, Phase};
use bsp_model::ids::ClipId;

/// The speed is over this many seconds (our own: a download tells once per percent of a clip, so
/// less would jump).
const WINDOW: f64 = 10.0;
/// Seconds between two samples, and how long a batch goes before it has a speed (our own).
const STEP: f64 = 0.5;
const FIRST: f64 = 2.0;

/// To a storage or back to this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Back,
}

/// How a clip of the batch stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stand {
    /// In line, or held back with the storage's few words for why.
    Waits(Option<String>),
    /// On its way with so many of its bytes.
    Goes(u64),
    Done,
    Failed(Kept),
    /// Stopped by the user, or its storage was switched off.
    Left,
}

pub struct Item {
    pub clip: ClipId,
    pub addon: String,
    job: u64,
    /// The clip's id as the slots name it.
    key: String,
    size: u64,
    /// What it had when it was first seen on its way (module doc, The speed).
    had: Option<u64>,
    pub stand: Stand,
    /// The round of slots at which the storage took the upload (module doc).
    pub taken_at: Option<u64>,
    /// Why a clip that came back is at its storage too.
    pub stays: Option<Kept>,
}

impl Item {
    pub fn new(clip: ClipId, addon: String, (job, size): (u64, u64)) -> Self {
        Self {
            clip,
            addon,
            job,
            key: clip.to_string(),
            size,
            had: None,
            stand: Stand::Waits(None),
            taken_at: None,
            stays: None,
        }
    }

    const fn is_open(&self) -> bool {
        matches!(self.stand, Stand::Waits(_) | Stand::Goes(_))
    }

    /// On its way with `progress`, whose parts are of the clip's size.
    fn goes(&mut self, progress: Option<Progress>) {
        let Progress { done, total } = progress.unwrap_or(Progress { done: 0, total: 0 });
        if self.size == 0 {
            self.size = total;
        }
        let part = u128::from(self.size) * u128::from(done.min(total));
        let done = part.checked_div(u128::from(total)).unwrap_or(0);
        let done = u64::try_from(done).unwrap_or(self.size);
        self.had.get_or_insert(done);
        self.stand = Stand::Goes(done);
    }
}

/// What a storage told last.
pub struct Seen<'a> {
    /// Why it is not there.
    pub gone: Option<Kept>,
    /// How often its slots came.
    pub round: u64,
    /// The slots name as many clips as they may: one they do not name may still wait.
    pub is_full: bool,
    pub slots: HashMap<&'a str, &'a ClipSlot>,
    /// The running jobs, each with how far it is once it says.
    pub jobs: HashMap<u64, Option<Progress>>,
}

/// A batch (module doc).
pub struct Batch {
    pub way: Way,
    items: Vec<Item>,
    started: f64,
    ended: Option<f64>,
    /// What had moved at a time, the oldest first, over [`WINDOW`].
    samples: VecDeque<(f64, u64)>,
}

/// How far a batch is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sum {
    pub way: Way,
    pub clips: usize,
    pub done: usize,
    pub moved: u64,
    pub bytes: u64,
    /// Bytes a second, once known.
    pub rate: Option<u64>,
    /// Nothing goes: what the storage says it waits for.
    pub waits: Option<String>,
}

impl Sum {
    /// The seconds the rest takes at this speed.
    pub fn left(&self) -> Option<u64> {
        let rate = self.rate.filter(|rate| *rate > 0)?;
        Some(self.bytes.saturating_sub(self.moved).div_ceil(rate))
    }

    pub fn fraction(&self) -> f32 {
        Progress { done: self.moved, total: self.bytes }.fraction()
    }
}

impl Batch {
    pub fn new(way: Way, first: Item, now: f64) -> Self {
        let samples = VecDeque::new();
        Self { way, items: vec![first], started: now, ended: None, samples }
    }

    /// Whether `clip` joins this batch: while it goes, and after it for a clip that failed in it.
    pub fn takes(&self, clip: ClipId) -> bool {
        self.ended.is_none() || self.failed().any(|item| item.clip == clip)
    }

    /// Adds `item`, in the place of the same clip asked for before.
    pub fn add(&mut self, item: Item, now: f64) {
        // The time it stood ended is none it took.
        if let Some(ended) = self.ended.take() {
            self.started += now - ended;
        }
        // What moved counts anew with the clip that starts over.
        self.samples.clear();
        match self.items.iter_mut().find(|own| own.clip == item.clip) {
            Some(own) => *own = item,
            None => self.items.push(item),
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Whether it has a card (`super`, From two clips on).
    pub fn is_shown(&self) -> bool {
        self.items.len() > 1
    }

    pub const fn has_ended(&self) -> bool {
        self.ended.is_some()
    }

    /// Whether anything came of it: a batch stopped before its first clip went just goes.
    pub fn has_anything_to_say(&self) -> bool {
        self.items.iter().any(|item| matches!(item.stand, Stand::Done | Stand::Failed(_)))
    }

    /// The clip whose open job is `job`.
    pub fn item_of(&mut self, job: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.job == job && item.is_open())
    }

    pub fn failed(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| matches!(item.stand, Stand::Failed(_)))
    }

    /// The storages the batch still has to do with.
    pub fn addons(&self) -> Vec<String> {
        let mut addons: Vec<String> = Vec::new();
        for item in self.items.iter().filter(|item| item.stand != Stand::Done) {
            if !addons.contains(&item.addon) {
                addons.push(item.addon.clone());
            }
        }
        addons
    }

    /// The storage `addon` was switched off.
    pub fn leave(&mut self, addon: &str) {
        for item in self.items.iter_mut().filter(|item| item.addon == addon && item.is_open()) {
            item.stand = Stand::Left;
        }
    }

    /// Takes what `addon` told last; `is_up` says whether a clip's copy there is the clip as it is.
    pub fn follow(&mut self, addon: &str, seen: &Seen<'_>, is_up: impl Fn(ClipId, &str) -> bool) {
        let way = self.way;
        for item in self.items.iter_mut().filter(|item| item.addon == addon) {
            if let Some(why) = &seen.gone {
                if item.is_open() {
                    item.stand = Stand::Failed(why.clone());
                }
                continue;
            }
            match way {
                Way::Back if item.is_open() => {
                    if let Some(Some(progress)) = seen.jobs.get(&item.job) {
                        item.goes(Some(*progress));
                    }
                }
                Way::Up if item.stand != Stand::Done => {
                    if item.taken_at.is_none_or(|round| seen.round <= round) {
                        continue;
                    }
                    let clip = item.clip;
                    follow_slot(item, seen, || is_up(clip, addon));
                }
                _ => {}
            }
        }
    }

    /// Stops what is still open: its clips with their storages and jobs.
    pub fn stop(&mut self) -> Vec<(ClipId, String, u64)> {
        let mut stopped = Vec::new();
        for item in self.items.iter_mut().filter(|item| item.is_open()) {
            item.stand = Stand::Left;
            // Its slot may still say that it goes, until the storage has stopped it.
            item.taken_at = None;
            stopped.push((item.clip, item.addon.clone(), item.job));
        }
        stopped
    }

    /// Notes at `now` what moved, and the end once no clip is open.
    pub fn measure(&mut self, now: f64) {
        if !self.items.iter().any(Item::is_open) {
            self.ended = Some(now);
            return;
        }
        if self.samples.back().is_some_and(|(at, _)| now - at < STEP) {
            return;
        }
        let moved = self.items.iter().map(|item| {
            let done = match item.stand {
                Stand::Goes(done) => done,
                Stand::Done => item.size,
                _ => 0,
            };
            done.saturating_sub(item.had.unwrap_or(0))
        });
        self.samples.push_back((now, moved.sum()));
        // One from before the window stays: the speed is over all of it.
        while self.samples.get(1).is_some_and(|(at, _)| now - at >= WINDOW) {
            self.samples.pop_front();
        }
    }

    fn rate(&self) -> Option<u64> {
        let ((from, before), (to, after)) = self.samples.front().zip(self.samples.back())?;
        let took = to - from;
        if took < FIRST {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "a speed for the user's eyes")]
        let rate = after.saturating_sub(*before) as f64 / took;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive number of bytes"
        )]
        Some(rate as u64).filter(|rate| *rate > 0)
    }

    /// How many seconds it took.
    pub fn took(&self) -> u64 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "whole seconds of a batch, never below 0"
        )]
        let took = (self.ended.unwrap_or(self.started) - self.started).max(0.0) as u64;
        took
    }

    pub fn sum(&self) -> Sum {
        let mut sum = Sum {
            way: self.way,
            clips: self.items.len(),
            done: 0,
            moved: 0,
            bytes: 0,
            rate: self.rate(),
            waits: None,
        };
        let mut goes = false;
        for item in &self.items {
            match &item.stand {
                Stand::Failed(_) | Stand::Left => continue,
                Stand::Waits(why) => sum.waits = sum.waits.take().or_else(|| why.clone()),
                Stand::Goes(done) => {
                    goes = true;
                    sum.moved += done;
                }
                Stand::Done => {
                    sum.done += 1;
                    sum.moved += item.size;
                }
            }
            sum.bytes += item.size;
        }
        if goes {
            sum.waits = None;
        }
        sum
    }
}

/// How the upload `item` stands by the slots of its storage (module doc).
fn follow_slot(item: &mut Item, seen: &Seen<'_>, is_up: impl FnOnce() -> bool) {
    let slot = seen.slots.get(item.key.as_str());
    let Some((slot, phase)) = slot.and_then(|slot| Some((slot, slot.phase?))) else {
        item.stand = match () {
            () if is_up() => Stand::Done,
            () if seen.is_full => Stand::Waits(None),
            () => Stand::Left,
        };
        return;
    };
    let said = slot.line.as_ref().map(|line| line.text.clone());
    match phase {
        Phase::Queued => item.stand = Stand::Waits(None),
        Phase::Waiting => item.stand = Stand::Waits(slot.badge.clone().or(said)),
        Phase::Going => item.goes(slot.progress),
        Phase::Done => item.stand = Stand::Done,
        Phase::Failed => {
            let why = said.map_or_else(|| text!("upload_failed").into(), Kept::from);
            item.stand = Stand::Failed(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_ipc::storage::message::slot::Tone;

    use super::*;

    const MB: u64 = 1_000_000;

    fn clip(n: u128) -> ClipId {
        ClipId::from_u128(n)
    }

    /// Clips 1 to `count` of 100 MB, under the jobs of their numbers.
    fn batch(way: Way, count: u64) -> Batch {
        let item = |n| Item::new(clip(u128::from(n)), "cloud".to_owned(), (n, 100 * MB));
        let mut batch = Batch::new(way, item(1), 0.0);
        (2..=count).for_each(|n| batch.add(item(n), 0.0));
        batch
    }

    fn slot(n: u128, phase: Phase) -> ClipSlot {
        ClipSlot::upload(clip(n).to_string(), phase, "why".to_owned(), Tone::Neutral)
    }

    fn going(n: u128, done: u64) -> ClipSlot {
        let progress = Some(Progress { done, total: 100 * MB });
        ClipSlot { progress, ..slot(n, Phase::Going) }
    }

    /// Hands `slots` of round `round` to `batch`; the clips `up` have their copy.
    fn told(batch: &mut Batch, round: u64, slots: &[ClipSlot], up: &[u128]) {
        let seen = Seen {
            gone: None,
            round,
            is_full: false,
            slots: slots.iter().map(|slot| (slot.clip.as_str(), slot)).collect(),
            jobs: HashMap::new(),
        };
        batch.follow("cloud", &seen, |id, _| up.contains(&id.as_u128()));
    }

    fn taken(batch: &mut Batch, round: u64) {
        batch.items.iter_mut().for_each(|item| item.taken_at = Some(round));
    }

    #[test]
    fn uploads_count_bytes_over_all_clips_and_end_with_the_last_one() {
        let mut batch = batch(Way::Up, 4);
        taken(&mut batch, 3);
        // From before the ask: an earlier upload of clip 1.
        told(&mut batch, 3, &[slot(1, Phase::Done)], &[]);
        assert_eq!(batch.sum().done, 0, "old slots say nothing");

        let queued = |n| slot(n, Phase::Queued);
        let now = [slot(1, Phase::Done), going(2, 50 * MB), queued(3), queued(4)];
        told(&mut batch, 4, &now, &[]);
        batch.measure(1.0);
        let sum = batch.sum();
        assert_eq!((sum.done, sum.clips), (1, 4));
        assert_eq!((sum.moved, sum.bytes), (150 * MB, 400 * MB));

        // Clip 2 is up and its slot went already, clip 3 failed, the user stopped clip 4.
        told(&mut batch, 5, &[slot(3, Phase::Failed)], &[2]);
        batch.measure(2.0);
        assert!(batch.has_ended());
        let sum = batch.sum();
        assert_eq!((sum.done, sum.clips, sum.moved, sum.bytes), (2, 4, 200 * MB, 200 * MB));
        assert_eq!(batch.failed().map(|item| item.clip).collect::<Vec<_>>(), [clip(3)]);

        // Tried again it is the same batch; another clip begins one of its own.
        assert!(batch.takes(clip(3)) && !batch.takes(clip(9)));
        batch.add(Item::new(clip(3), "cloud".to_owned(), (9, 100 * MB)), 60.0);
        assert!(!batch.has_ended());
        assert_eq!(batch.sum().clips, 4);
    }

    #[test]
    fn the_speed_leaves_out_what_a_clip_had_when_it_began() {
        let mut batch = batch(Way::Up, 2);
        taken(&mut batch, 0);
        for second in 0..=4_u32 {
            // 60 MB were there from an earlier try.
            let done = (60 + 5 * u64::from(second)) * MB;
            told(&mut batch, 1, &[going(1, done), slot(2, Phase::Queued)], &[]);
            batch.measure(f64::from(second));
            if second == 1 {
                assert_eq!(batch.sum().rate, None, "too early to tell");
            }
        }
        let sum = batch.sum();
        assert_eq!(sum.rate, Some(5 * MB));
        assert_eq!(sum.left(), Some(24), "120 MB at 5 MB/s");
    }

    #[test]
    fn a_batch_waits_only_while_no_clip_goes() {
        let mut batch = batch(Way::Up, 2);
        taken(&mut batch, 0);
        let badge = Some("Waits: paused".to_owned());
        let waits = ClipSlot { badge: badge.clone(), ..slot(1, Phase::Waiting) };
        told(&mut batch, 1, &[waits.clone(), slot(2, Phase::Queued)], &[]);
        assert_eq!(batch.sum().waits, badge);
        told(&mut batch, 2, &[waits, going(2, MB)], &[]);
        assert_eq!(batch.sum().waits, None);
    }

    #[test]
    fn a_stop_leaves_what_is_open_and_keeps_what_went() {
        let mut batch = batch(Way::Up, 3);
        taken(&mut batch, 0);
        told(&mut batch, 1, &[slot(1, Phase::Done), going(2, MB), slot(3, Phase::Queued)], &[]);
        let stopped: Vec<ClipId> = batch.stop().into_iter().map(|(clip, ..)| clip).collect();
        assert_eq!(stopped, [clip(2), clip(3)]);
        // The storage has not stopped it yet.
        told(&mut batch, 2, &[going(2, 2 * MB)], &[]);
        batch.measure(1.0);
        assert!(batch.has_ended() && batch.has_anything_to_say());
        assert_eq!(batch.sum().done, 1);
    }
}
