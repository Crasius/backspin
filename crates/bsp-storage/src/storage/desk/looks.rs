//! The desk's part for clips that are missing here and copies whose clip is gone (`super`): when the
//! place is looked at, and what comes of it.

use std::sync::Arc;

use backspin_contract::op::FaultKind;
use backspin_contract::storage::{self as said, Bringing, Target as Said};
use backspin_contract::{Blob, answer};
use bsp_cloud::transfer::HELD;
use bsp_cloud::wait::StopSignal;
use bsp_i18n::{Kept, kept};
use bsp_model::time::{TimeSpan, Timestamp};

use super::super::missing::{Look, Looked, Step, Wanted};
use super::super::{Answer, fault};
use super::{Mail, PlaceDesk, count, refused};
use crate::copies::Desk as _;
use crate::copies::control::Moves;

/// How long after a look at a signed place broke off the next one is made by itself (our own).
const LOOK_AGAIN: TimeSpan = TimeSpan::from_secs(900);

/// The looks for clips that are missing here (module doc).
#[derive(Default)]
pub(super) struct Looks {
    /// The next one waits for the place, or for the end of the one that runs.
    pub(super) due: Option<Wanted>,
    /// It waits until then: the one before it broke off.
    pub(super) not_before: Option<Timestamp>,
    pub(super) running: Option<(Wanted, Arc<StopSignal>)>,
    pub(super) bringing: Option<Bringing>,
    /// How many clips the last one that was asked for brought.
    pub(super) brought: Option<u32>,
    /// Why the last one, asked for or not, did not look at every clip.
    pub(super) because: String,
    pub(super) missing: usize,
    /// Who asked for the clips.
    pub(super) waiting: Vec<Answer>,
    /// The copies whose clip is gone are to be looked for, and who asked for it.
    pub(super) is_recheck_due: bool,
    pub(super) rechecks: Vec<Answer>,
}

#[expect(clippy::multiple_inherent_impl, reason = "the desk's part for missing clips")]
impl PlaceDesk {
    /// Starts the look that is due, once the place is open.
    pub(super) fn look(&mut self, moves: &Moves<Mail>) {
        let Some(wanted) = self.next_wanted() else { return };
        // Whatever is looked for, the copies are compared with it once that is due.
        let is_recheck = std::mem::take(&mut self.looks.is_recheck_due);
        let (place, label) = (self.target_id(), self.way.standing().said.name.clone());
        let reach = match self.way.reach() {
            Ok(reach) => reach,
            Err(why) => return self.has_looked(wanted, (0, Some(&why))),
        };
        let stop = Arc::new(StopSignal::new());
        let hung = reach.clone();
        stop.on_stop(move || {
            hung.target().hang_up();
            HELD.wake();
        });
        self.looks.running = Some((wanted, Arc::clone(&stop)));
        self.looks.bringing = (wanted == Wanted::Everything).then(Bringing::default);
        let look = Look {
            library: Arc::clone(moves.library()),
            addon: self.way.id.clone(),
            place,
            label,
            reach,
            known: Arc::clone(&self.way.known),
            wanted,
            is_recheck,
            now: moves.wall(),
            stop,
            _alive: self.way.alive.clone(),
        };
        let (post, at) = (self.post.clone(), self.way.standing().place());
        let told = move |step| post.own(Mail::Looked { place: at.clone(), step });
        let spawned = std::thread::Builder::new()
            .name("storage-look".to_owned())
            .spawn(move || look.run(&told));
        if let Err(error) = spawned {
            self.looks.running = None;
            let why = kept!("storage.not_looked", error = error.to_string());
            self.has_looked(wanted, (0, Some(&why)));
        }
    }

    /// What the look that begins now is for.
    fn next_wanted(&mut self) -> Option<Wanted> {
        if self.looks.running.is_some() {
            return None;
        }
        let is_early = self.looks.not_before.is_some_and(|until| self.clock.now() < until);
        if !is_early && self.closed().is_none() {
            self.looks.not_before = None;
            if let Some(wanted) = self.looks.due.take() {
                return Some(wanted);
            }
        }
        self.looks.is_recheck_due.then_some(Wanted::Gone)
    }

    /// Whoever asked for the clips hears what came of it.
    fn has_looked(&mut self, wanted: Wanted, (added, why): (usize, Option<&Kept>)) {
        if !self.looks.is_recheck_due {
            for answer in std::mem::take(&mut self.looks.rechecks) {
                answer(why.map_or_else(
                    || Ok(Blob::default()),
                    |why| Err(fault(FaultKind::Failed, why.said())),
                ));
            }
        }
        if wanted == Wanted::Gone || self.looks.due == Some(Wanted::Everything) {
            return;
        }
        self.looks.bringing = None;
        self.looks.because = why.map(Kept::said).unwrap_or_default();
        if !self.looks.waiting.is_empty() {
            self.looks.brought = Some(count(added));
        }
        for answer in std::mem::take(&mut self.looks.waiting) {
            answer(match why {
                None => Ok(answer::COUNT.write(&count(added))),
                Some(why) => Err(fault(FaultKind::Failed, why.said())),
            });
        }
    }

    pub(super) fn on_look(&mut self, place: &str, step: Step, moves: &mut Moves<Mail>) {
        match step {
            Step::Adding { done, total, added } => {
                self.looks.bringing = Some(Bringing { done: count(done), total: count(total) });
                // One clip of the batch: the app reads its whole library again for it.
                if let Some(clip) = added {
                    moves.clip_changed(clip);
                }
            }
            Step::Gone(clips) => {
                tracing::info!("{} clips lie at {} no more.", clips.len(), self.way.id);
                for clip in clips {
                    moves.clip_changed(clip);
                }
                moves.look_again();
            }
            Step::Ended(looked) => {
                let Some((wanted, _)) = self.looks.running.take() else { return };
                let Looked { added, missing, unproven, why } = looked;
                tracing::info!(
                    "{added} clips of {} came back, {missing} are not here.",
                    self.way.id
                );
                if let Some(why) = &why {
                    tracing::warn!("Not every clip was looked at: {}", why.source());
                }
                let unproven = (unproven > 0).then(|| kept!("storage.unproven", count = unproven));
                self.has_looked(wanted, (added, why.as_ref().or(unproven.as_ref())));
                if wanted == Wanted::Gone {
                    return;
                }
                let is_here = self.way.standing().place() == place;
                if is_here {
                    self.looks.missing = missing;
                }
                if why.is_some() && self.looks.due.is_none() && is_here {
                    let is_again = by_itself(&self.way.standing().said).is_some();
                    self.looks.due = is_again.then_some(wanted);
                    self.looks.not_before = Some(self.clock.now() + LOOK_AGAIN);
                }
                if added > 0 {
                    // They count in the page's figures.
                    moves.show_figures();
                }
                moves.look_again();
            }
        }
    }

    /// Brings what this library is missing, once the place was looked through.
    pub(super) fn bring_back(&mut self, answer: Answer) {
        if let Some(reason) = self.closed() {
            return answer(refused(self.waits_text(reason)));
        }
        self.looks.due = Some(Wanted::Everything);
        (self.looks.brought, self.looks.not_before) = (None, None);
        self.looks.waiting.push(answer);
    }

    /// Compares the copies with what lies there, as soon as nothing else looks.
    pub(super) fn recheck(&mut self, answer: Answer) {
        if let Some(why) = self.way.standing().why_not() {
            return answer(refused(why));
        }
        self.looks.is_recheck_due = true;
        self.looks.rechecks.push(answer);
    }
}

/// What a place is looked at for by itself (module doc).
pub(super) fn by_itself(said: &said::Storage) -> Option<Wanted> {
    matches!(said.target, Said::Signed(_)).then_some(Wanted::Unknown)
}
