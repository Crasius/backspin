//! The way of one clip from X to where it goes ([`Way::go`]), from its first look to its last word, on
//! a thread of its own. What comes next is decided from the clip's files each time
//! (`bsp_store::library::clip_move::step`), so a move that goes on after a crash repeats nothing.
//!
//! # The order of a clip
//! 1. The bytes go to Y, right from X or from the video on this PC (`bsp_cloud::transfer`). Its journal
//!    is on the disk before the first byte, so what a crash leaves there is gone on with.
//! 2. Y proves what it has against what passed by, and that is held against what X had recorded.
//! 3. **One write into the clip's sidecar**: the copy at Y, and that the clip was moved away from X, so X
//!    does not take it again by itself. From here on Y's copy counts.
//! 4. X's copy goes, that very one (`crate::deletes`), with those of the clips that come to it at the
//!    same time (`together`), and then its entry in the sidecar.
//!
//! Two clips share no step, so many at once change nothing in this order. A crash after 1 goes on with
//! the journal; after 2 it finds the object there and proves it; after 3 it asks Y once more and
//! deletes at X; after 4 a copy that is gone already counts as deleted.
//!
//! # The last video
//! Before X's copy goes, what stays on this PC is made safe from the limits of Storage and from the
//! add-ons' own rules, in an order that leaves no gap (`bsp_store::retention`, Decided again): the mark
//! is written (`Sidecar::brought_back`), then the video is looked for once more, and only then the
//! delete is asked for. So is a video that came to this PC, and one whose clip is in the folder and
//! nowhere else.
//!
mod leave;
mod out;
mod together;
mod unable;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::{Target, TargetError};
use bsp_cloud::transfer::{Backoff, ClipUpload, Lanes, Next, Stored, Transfer, TransferError};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_cloud::{CloudCopy, journal};
use bsp_i18n::kept;
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::folder::find_in_folder;
use bsp_store::library::clip_move::step::{Case, Facts, Goal, Held, Said, Source, Step};
use bsp_store::library::{ClipEntry, CopyPatch, input, patch_copy, picture};

use self::leave::{Word, tidy};
use self::out::keep;
use self::unable::{unable, unmarked, unsaved};
use super::ends::End;
use super::index::Index;
use super::room::Room;
use crate::beside::bring;
use crate::claims::Claim;
use crate::copies::forget_journal_of;
use crate::deletes::delete_copy;

pub(super) use self::leave::name_of_this_pc;
pub(super) use self::together::Together;
pub(super) use self::unable::Unable;

/// Where the clips go, while it is there.
pub(super) enum To {
    Place(Arc<dyn End>),
    ThisPc,
    Folder(PathBuf),
}

impl To {
    const fn goal(&self) -> Goal {
        match self {
            Self::Place(_) => Goal::Place,
            Self::ThisPc => Goal::ThisPc,
            Self::Folder(_) => Goal::Folder,
        }
    }
}

/// What every clip of a move goes with.
pub(super) struct Way {
    pub(super) clock: Arc<dyn Clock>,
    pub(super) from: Arc<dyn End>,
    pub(super) to: To,
    pub(super) delete: bool,
    /// The connections that carry the clips' bytes.
    pub(super) lanes: Arc<Lanes>,
    pub(super) part_size: ByteSize,
    /// On the drive of the clips folder, or of the folder they go to.
    pub(super) room: Arc<Room>,
    pub(super) stop: StopSignal,
    pub(super) index: Index,
    /// What this PC calls itself to others (`leave`).
    pub(super) name: String,
    /// The deletes at X.
    pub(super) together: Together,
    /// The targets the clips talk to now, for a stop.
    pub(super) calls: Mutex<Vec<Weak<dyn Target>>>,
}

/// How far a clip is, and what of it is on the disk.
pub(super) struct Seat {
    pub(super) progress: Progress,
}

impl Way {
    /// Clips that go at once at most.
    pub(super) fn at_once(&self) -> usize {
        match &self.to {
            To::Place(end) => end.at_once().min(self.from.at_once()),
            To::ThisPc | To::Folder(_) => self.from.at_once(),
        }
    }

    /// Ends every call that is under way, and with it every clip.
    pub(super) fn halt(&self) {
        self.stop.stop();
        let calls = std::mem::take(&mut *self.calls.lock().unwrap_or_else(PoisonError::into_inner));
        calls.iter().filter_map(Weak::upgrade).for_each(|target| target.hang_up());
        self.lanes.wake();
    }

    fn talks(&self, target: Arc<dyn Target>) -> Arc<dyn Target> {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        calls.retain(|own| own.strong_count() > 0);
        calls.push(Arc::downgrade(&target));
        drop(calls);
        if self.stop.stopped() {
            target.hang_up();
        }
        target
    }

    /// Takes `clip` where it goes (module doc); its bytes. `None`: it is not in the library any more.
    pub(super) fn go(&self, clip: ClipId, seat: &Seat) -> Result<Option<u64>, Unable> {
        let _ours = self.claims(clip)?;
        let mut word = None;
        let went = self.steps(clip, seat, &mut word);
        if let Some(word) = word {
            self.takes_back(&word);
        }
        if went.is_err() {
            self.unmarks(clip);
        }
        went
    }

    fn steps(
        &self,
        clip: ClipId,
        seat: &Seat,
        word: &mut Option<Word>,
    ) -> Result<Option<u64>, Unable> {
        let Some(mut entry) = self.index.entry(clip) else { return Ok(None) };
        let size = entry.size.as_bytes();
        let mut case = Case { goal: self.to.goal(), delete: self.delete, said: Said::Nothing };
        loop {
            if self.stop.stopped() {
                return Err(Unable::Stopped);
            }
            let is_here = entry.video_path.exists();
            match self.facts(&entry, is_here)?.next(case) {
                Step::Carry(source) => {
                    self.carry(&entry, source, seat)?;
                    case.said = Said::Has;
                }
                Step::Prove => {
                    let has_it = self.proves(&entry, is_here, word)?;
                    case.said = if has_it { Said::Has } else { Said::HasNot };
                }
                Step::Delete => {
                    if self.delete(&entry, is_here, word)? {
                        return Ok(Some(size));
                    }
                }
                Step::Leave => {
                    self.leave(&entry)?;
                    return Ok(Some(size));
                }
                Step::Done => {
                    if case.goal == Goal::ThisPc {
                        keep(&entry)?;
                    }
                    return Ok(Some(size));
                }
                Step::Differs => return Err(self.of_x("carry.differs")),
                Step::Nowhere => return Err(self.of_x("carry.nowhere")),
            }
            // As its files are now.
            let Some(now) = self.index.entry(clip) else { return Ok(None) };
            entry = now;
        }
    }

    /// `clip` for this move alone at both ends (`crate::claims`).
    fn claims(&self, clip: ClipId) -> Result<Vec<Claim>, Unable> {
        let mut ends = vec![&self.from];
        if let To::Place(end) = &self.to {
            ends.push(end);
        }
        ends.sort_by_key(|end| end.addon());
        let claims = ends.iter().map(|end| end.claim(clip, &self.stop));
        claims.collect::<Option<_>>().ok_or(Unable::Stopped)
    }

    fn of_x(&self, words: &'static str) -> Unable {
        let name = self.from.name();
        Unable::Clip(match words {
            "carry.differs" => kept!("carry.differs", name = name),
            _ => kept!("carry.nowhere", name = name),
        })
    }

    /// What the files of `entry` say; a folder is asked for its own copy.
    fn facts(&self, entry: &ClipEntry, is_here: bool) -> Result<Facts, Unable> {
        let x = self.from.addon();
        let y = match &self.to {
            To::Place(end) => Some(end.addon()),
            To::ThisPc | To::Folder(_) => None,
        };
        let y = y.as_ref().map_or("", AddonId::as_str);
        let mut facts = Facts::of(entry, is_here, (x.as_str(), y));
        if let To::Place(end) = &self.to {
            let copies = self.from.copy_of(entry).map_err(Unable::Move)?;
            let copies = copies.zip(end.copy_of(entry).map_err(Unable::Move)?);
            facts.is_same = copies.and_then(|(x, y)| x.is_of_the_same_bytes(&y));
        }
        if let To::Folder(folder) = &self.to {
            let found = find_in_folder(folder, entry).map_err(|why| unable(folder, why))?;
            // It is there as the clip is now, whatever the drive made of its time.
            facts.in_y = found.map(|_| Held {
                size: entry.size,
                modified: entry.modified,
                recorded: entry.modified,
                stands: true,
            });
        }
        Ok(facts)
    }

    /// The bytes of `entry` go to Y (module doc, steps 1 to 3).
    fn carry(&self, entry: &ClipEntry, source: Source, seat: &Seat) -> Result<(), Unable> {
        let copy = match source {
            Source::Here => None,
            Source::X => Some(self.at_x(entry)?),
        };
        let x = copy.as_ref().map(|copy| self.reach(self.from.as_ref(), copy)).transpose()?;
        let stored = x.as_deref().zip(copy.as_ref()).map(|(at, copy)| Stored { at, copy });
        if let Some(Stored { at, copy }) = stored {
            // What lies beside the video goes from here, as with any clip.
            bring(at, copy, entry).map_err(TransferError::Source)?;
        }
        let _room = match (&self.to, entry.video_path.parent()) {
            (To::ThisPc, Some(folder)) => Some(self.makes_room(folder, entry)?),
            (To::Folder(folder), _) => Some(self.makes_room(folder, entry)?),
            _ => None,
        };
        match &self.to {
            To::Place(end) => self.to_a_place(end.as_ref(), (entry, stored), seat),
            To::ThisPc => {
                let Some(stored) = stored else { return Ok(()) };
                self.download((entry.id, stored), &entry.video_path, seat)?;
                keep(entry)
            }
            To::Folder(folder) => self.to_a_folder(folder, (entry, stored), seat),
        }
    }

    fn to_a_place(
        &self,
        end: &dyn End,
        (entry, stored): (&ClipEntry, Option<Stored<'_>>),
        seat: &Seat,
    ) -> Result<(), Unable> {
        let takes = end.takes().map_err(Unable::Move)?;
        let target = self.talks(Arc::clone(&takes.target));
        let journal = end.journal(entry.id);
        let before = end.copy_of(entry).map_err(Unable::Move)?;
        begin_journal(before.as_ref(), &journal).map_err(|error| unsaved(&error))?;
        let picture = picture::picture_path(&entry.video_path);
        let input = input::input_path(&entry.video_path);
        let has_input = !entry.sidecar.input_removed && input.exists();
        let pace = Pace::new(self.clock.as_ref(), &self.stop);
        let mut transfer = Transfer::new(target.as_ref(), &pace, &seat.progress)
            .sharing(Arc::clone(&self.lanes), false)
            .asking_freely()
            .reading(stored);
        transfer.part_size = self.part_size;
        let copy = transfer.upload_clip(&ClipUpload {
            clip: entry.id,
            target: &takes.id,
            video: &entry.video_path,
            picture: picture.exists().then_some(&picture),
            input: has_input.then_some(&input),
            sidecar: &entry.sidecar_path,
            recording: entry.sidecar.kind == ClipKind::Recording,
            journal: &journal,
            checksum: takes.checksum,
        })?;
        let is_checked = copy.verified;
        // What Y had of the clip before goes once the new copy is there and checked.
        let mut copy = copy.in_place_of(before);
        self.record(end, (entry, &copy), (target.as_ref(), &takes.label))?;
        if let Err(error) = journal::remove(&journal) {
            tracing::warn!("The journal of clip {} stays: {error}", entry.id);
        }
        if is_checked && !copy.left.is_empty() {
            tidy(end, (entry, &mut copy), (target.as_ref(), &takes.label));
        }
        let name = end.name();
        if is_checked { Ok(()) } else { Err(Unable::Clip(kept!("carry.unproven", name = name))) }
    }

    /// Writes down that Y has `copy` of the clip (module doc, step 3). Where the clip is gone, so is
    /// what was sent of it.
    fn record(
        &self,
        end: &dyn End,
        (entry, copy): (&ClipEntry, &CloudCopy),
        (target, label): (&dyn Target, &str),
    ) -> Result<(), Unable> {
        let now = copy.clone().into_copy_of(end.addon(), label);
        let patch = if self.delete && copy.verified {
            CopyPatch::Moved { now, from: self.from.addon() }
        } else {
            CopyPatch::Record(now)
        };
        let mut recorded = patch_copy(&entry.sidecar_path, entry.id, &patch);
        if recorded.is_err()
            && let Some(renamed) = self.index.look_again(entry)
        {
            recorded = patch_copy(&renamed.sidecar_path, entry.id, &patch);
        }
        let Err(error) = recorded else { return Ok(()) };
        if self.index.entry(entry.id).is_none() {
            tracing::info!("Clip {} was deleted while it was carried.", entry.id);
            if let Err(error) = delete_copy(target, entry.id, copy) {
                tracing::warn!("What was sent of clip {} stays: {error}", entry.id);
            }
        }
        Err(unmarked(&error))
    }

    /// The copy X has of `entry` on the place as it is now.
    fn at_x(&self, entry: &ClipEntry) -> Result<CloudCopy, Unable> {
        let copy = self.from.copy_of(entry).map_err(Unable::Move)?;
        copy.ok_or_else(|| self.of_x("carry.nowhere"))
    }

    fn reach(&self, end: &dyn End, copy: &CloudCopy) -> Result<Arc<dyn Target>, Unable> {
        end.reach(copy).map(|target| self.talks(target)).map_err(Unable::Move)
    }

    /// Asks a place, and waits out what may pass, as the transfers do.
    fn ask<T>(&self, mut call: impl FnMut() -> Result<T, TargetError>) -> Result<T, Unable> {
        let mut backoff = Backoff::new(self.clock.now().as_hns().cast_unsigned());
        loop {
            let error = match call() {
                Ok(value) => return Ok(value),
                Err(error) => error,
            };
            let Next::RetryIn(wait) = backoff.after(&error) else {
                return Err(TransferError::Target(error).into());
            };
            if self.stop.wait(self.clock.now(), wait) {
                return Err(Unable::Stopped);
            }
        }
    }
}

/// Makes room for the `journal` of an upload. One that a crash left right after the copy `before` was
/// recorded is over: its objects are that copy's.
fn begin_journal(before: Option<&CloudCopy>, journal: &Path) -> io::Result<()> {
    if let Some(folder) = journal.parent() {
        std::fs::create_dir_all(folder)?;
    }
    forget_journal_of(before, journal)
}
