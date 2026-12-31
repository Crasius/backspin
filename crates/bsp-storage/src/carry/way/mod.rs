//! The way of one clip from X to where it goes ([`Way::go`]), from its first look to its last word, on
//! a thread of its own. What comes next is decided from the clip's files each time
//! (`bsp_store::library::clip_move::step`), so a move that goes on after a crash repeats nothing.
//!
//! # The rule
//! **A copy at X is deleted only behind a copy at Y that this PC made itself, from that very object of X.**
//! Its name was given to it alone, its bytes were held against what X records, and it is looked at once more
//! right before the delete, which names exactly the object that was read. So whatever other PCs do with the
//! same clip meanwhile, each delete rests on a copy that is younger than all its PC knew, and the youngest
//! one of all nobody deleted. No PC has to hear of another one for that, and it holds beside a version that
//! knows nothing of it.
//!
//! That this PC made the copy at Y, and of which object, the journal of its upload says
//! (`bsp_cloud::journal`, A receipt). It is there before the first byte and stays until X's copy is gone.
//!
//! # The order of a clip
//! 1. A move that deletes looks at what lies beside the video at X first: title and tags that another PC
//!    changed there come here, and files that are missing here too (`companions`).
//! 2. The journal, then the bytes, right from X or from the video on this PC (`bsp_cloud::transfer`). Y
//!    makes no object of another video than X's.
//! 3. Y proves what it has against what passed by. The files beside the video follow, the sidecar last.
//! 4. **One write into the clip's sidecar**: the copy at Y. From here on it counts.
//! 5. Y is asked for every file of the clip and holds it where it can; a share reads each back from its disk.
//!    What is missing beside the video by then, or is not what the clip has now, goes there first (`whole`).
//!    In a folder and on this PC the same files lie beside the video. A copy that deletes nothing ends here.
//! 6. The sidecar says that the clip leaves X, so X does not take it again by itself. Then X's copy goes,
//!    that very one (`crate::deletes`), with those of the clips that come to it at the same time
//!    (`together`), and then its entry in the sidecar. What X refuses to delete stays named there.
//! 7. An older copy at Y, which was the same video, goes when it may go by itself (`crate::deletes`), and
//!    then the journal.
//!
//! Two clips share no step, so many at once change nothing in this order. A crash after 2 goes on with
//! the journal; after 3 it finds the object there and proves it; after 4 it finds the receipt, looks at Y
//! and deletes at X; after 6 a copy that is gone already counts as deleted.
//!
//! # The last video
//! Before X's copy goes, what stays on this PC is made safe from the limits of Storage and from the
//! add-ons' own rules, in an order that leaves no gap (`bsp_store::retention`, Decided again): the mark
//! is written (`Sidecar::brought_back`), then the video is looked for once more, and only then the
//! delete is asked for. So is a video that came to this PC, and one whose clip is in the folder and
//! nowhere else. Until X's copy is gone nobody can change such a video or take it away: it is held.

mod companions;
mod compare;
mod leave;
mod out;
mod there;
mod together;
mod unable;
mod whole;

use std::sync::{Arc, Mutex, PoisonError, Weak};

use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::{Target, TargetError};
use bsp_cloud::transfer::{Backoff, HELD, Lanes, Next, Stored, TransferError};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_cloud::{CloudCopy, journal::Journal};
use bsp_i18n::{Kept, kept};
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::folder::lies_in_folder;
use bsp_store::library::clip_move::order::Pins;
use bsp_store::library::clip_move::step::{Case, Facts, Goal, Held, Said, Source, Step};
use bsp_store::library::{ClipEntry, HeldFile};

use self::leave::Gone;
use self::out::keep;
use self::unable::unable;
use self::whole::Found;
use super::ends::{End, Takes};
use super::index::Index;
use super::room::Room;
use crate::claims::Claim;

pub(super) use self::out::Folder;
pub(super) use self::together::Together;
pub(super) use self::unable::Unable;

/// Where the clips go, while it is there.
pub(super) enum To {
    Place(Arc<dyn End>),
    ThisPc,
    Folder(Folder),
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
    /// The very places the move is between.
    pub(super) pins: Pins,
    pub(super) delete: bool,
    /// The connections that carry the clips' bytes.
    pub(super) lanes: Arc<Lanes>,
    pub(super) part_size: ByteSize,
    /// On the drive of the clips folder, or of the folder they go to.
    pub(super) room: Arc<Room>,
    pub(super) stop: StopSignal,
    pub(super) index: Index,
    /// The deletes at X.
    pub(super) together: Together,
    /// The targets the clips talk to now, for a stop.
    pub(super) calls: Mutex<Vec<Weak<dyn Target>>>,
}

/// How far a clip is, and what of it is on the disk.
pub(super) struct Seat {
    pub(super) progress: Progress,
}

/// A clip that is where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Arrived {
    /// `None`: it is not in the library any more.
    pub(super) bytes: Option<u64>,
    /// Why something of it is still at X though its copy went.
    pub(super) left: Option<Kept>,
    /// An older copy of it stays at Y beside the new one (`crate::deletes`).
    pub(super) is_twice: bool,
}

/// X's copy, with what lies beside its video now (`companions`).
struct Leaves {
    copy: CloudCopy,
    /// A file lies beside it that nobody can tell the owner of.
    is_unsure: bool,
}

/// What is known of a clip for the length of its turn.
#[derive(Default)]
struct Turn {
    leaves: Option<Leaves>,
    /// The video on this PC or in the folder that X's delete rests on.
    rests: Option<HeldFile>,
    /// Y had lost something of its copy once already.
    is_lost: bool,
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
        HELD.wake();
    }

    /// Whether nobody stopped the move. The work on a long video asks with every block, and its thread looks
    /// where it may run now.
    fn is_on(&self) -> bool {
        self.lanes.entered();
        !self.stop.stopped()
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

    /// Takes `clip` where it goes (module doc).
    pub(super) fn go(&self, clip: ClipId, seat: &Seat) -> Result<Arrived, Unable> {
        let _ours = self.claims(clip)?;
        let went = self.steps(clip, seat);
        if went.is_err() {
            self.unmarks(clip);
        }
        went
    }

    fn steps(&self, clip: ClipId, seat: &Seat) -> Result<Arrived, Unable> {
        let nobodys = Arrived { bytes: None, left: None, is_twice: false };
        let Some(entry) = self.index.entry(clip) else { return Ok(nobodys) };
        let mut turn = Turn::default();
        let mut entry = self.agrees(entry, &mut turn)?;
        let mut arrived = Arrived { bytes: Some(entry.size.as_bytes()), ..nobodys.clone() };
        let mut case = Case { goal: self.to.goal(), delete: self.delete, said: Said::Nothing };
        loop {
            if self.stop.stopped() {
                return Err(Unable::Stopped);
            }
            let is_here = entry.video_path.exists();
            match self.facts(&entry, is_here)?.next(case) {
                Step::Carry(source) => {
                    turn.rests = self.carry(&entry, source, seat)?;
                    // What this PC or the folder has was held against X's copy just now.
                    case.said = if turn.rests.is_some() { Said::Same } else { Said::Nothing };
                }
                Step::Compare => case.said = self.compares(&entry, &mut turn)?,
                Step::Delete => match self.delete(&entry, is_here, &mut turn)? {
                    Gone::Copy(left) => arrived.left = left,
                    Gone::Clip(left) => return Ok(Arrived { left, ..arrived }),
                    // It goes once more, under another name.
                    Gone::Lost(_) if !turn.is_lost => {
                        (turn.is_lost, case.said) = (true, Said::Nothing);
                    }
                    Gone::Lost(why) => return Err(Unable::Again(why)),
                },
                Step::Leave => {
                    self.leave(&entry, &turn)?;
                    return Ok(arrived);
                }
                Step::Done => match self.ends(&entry, &turn)? {
                    None => {
                        if let To::Place(end) = &self.to {
                            arrived.is_twice = self.closes(end.as_ref(), &entry);
                        }
                        return Ok(arrived);
                    }
                    Some(_) if !turn.is_lost => {
                        (turn.is_lost, case.said) = (true, Said::Nothing);
                    }
                    Some(why) => return Err(Unable::Again(why)),
                },
                Step::Differs => return Err(self.differs(case.said)),
                Step::Nowhere => return Err(self.nowhere()),
            }
            // As its files are now.
            let Some(now) = self.index.entry(clip) else { return Ok(nobodys) };
            entry = now;
        }
    }

    /// The clip of `entry` had its turn and X's copy of it stays, or went before: one that was copied is
    /// where it goes with all it has (module doc, step 5), and a video on this PC stays. Else why the clip
    /// goes once more.
    fn ends(&self, entry: &ClipEntry, turn: &Turn) -> Result<Option<Kept>, Unable> {
        if !self.delete {
            let x = turn.leaves.as_ref().map(|own| &own.copy);
            if let Found::Lost(why) = self.finds(entry, turn.rests.as_ref(), x)? {
                return Ok(Some(why));
            }
        }
        if matches!(self.to, To::ThisPc) {
            keep(self.index.library(), entry)?;
        }
        Ok(None)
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

    fn nowhere(&self) -> Unable {
        Unable::Clip(kept!("carry.nowhere", name = self.from.name()))
    }

    /// What the files of `entry` say; a folder is asked for its own copy.
    fn facts(&self, entry: &ClipEntry, is_here: bool) -> Result<Facts, Unable> {
        let x = self.from.copy_of(entry).map_err(Unable::Move)?;
        let held = |copy: &CloudCopy| Held { size: copy.size, stands: copy.verified };
        let (mut in_y, mut is_ours, mut own) = (None, false, vec![(self.from.addon(), x.as_ref())]);
        let y = match &self.to {
            To::Place(end) => {
                let y = end.copy_of(entry).map_err(Unable::Move)?;
                in_y = y.as_ref().map(held);
                let receipt = Journal::load(&end.journal(entry.id));
                let both = receipt.zip(x.as_ref().zip(y.as_ref()));
                is_ours = both.is_some_and(|(own, (x, y))| own.is_receipt(y, &x.video()));
                Some((end.addon(), y))
            }
            To::Folder(folder) => {
                let there = lies_in_folder(&folder.at, entry);
                let there = there.map_err(|why| unable(&folder.at, why))?;
                in_y = there.map(|_| Held { size: entry.size, stands: true });
                None
            }
            To::ThisPc => None,
        };
        own.extend(y.as_ref().map(|(addon, y)| (addon.clone(), y.as_ref())));
        let is_one = |copy: &ClipCopy| {
            let is_it = |own: &CloudCopy| own.target.as_str() == copy.target;
            own.iter().any(|(addon, own)| copy.addon == *addon && own.is_some_and(is_it))
        };
        let mut copies = entry.sidecar.copies.iter();
        let elsewhere = copies.any(|copy| copy.stands_for_video && !is_one(copy));
        let here = is_here.then_some(entry.size);
        Ok(Facts { here, in_x: x.as_ref().map(held), in_y, is_ours, elsewhere })
    }

    /// The bytes of `entry` go to Y (module doc, steps 2 to 4). The file they became on this PC or in the
    /// folder, held.
    fn carry(
        &self,
        entry: &ClipEntry,
        source: Source,
        seat: &Seat,
    ) -> Result<Option<HeldFile>, Unable> {
        let x = self.from.copy_of(entry).map_err(Unable::Move)?.filter(|copy| copy.verified);
        let is_from_x = x.as_ref().filter(|_| source == Source::X);
        let at = is_from_x.map(|copy| self.reach(copy)).transpose()?;
        let stored = at.as_deref().zip(is_from_x).map(|(at, copy)| Stored { at, copy });
        match &self.to {
            To::Place(end) => {
                self.to_a_place(end.as_ref(), entry, (x.as_ref(), stored), seat)?;
                Ok(None)
            }
            To::ThisPc => {
                let stored = stored.ok_or_else(|| self.nowhere())?;
                self.to_this_pc(entry, stored, seat).map(Some)
            }
            To::Folder(folder) => {
                self.to_a_folder(folder, entry, (x.as_ref(), stored), seat).map(Some)
            }
        }
    }

    /// The copy X has of `entry`.
    fn at_x(&self, entry: &ClipEntry) -> Result<CloudCopy, Unable> {
        let copy = self.from.copy_of(entry).map_err(Unable::Move)?;
        copy.ok_or_else(|| self.nowhere())
    }

    /// The way to `copy`, which X has.
    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, Unable> {
        let target = self.from.reach(copy).map_err(Unable::Move)?;
        let pin = &self.pins.from;
        let is_it = pin.target == copy.target.as_str() && pin.place == target.place();
        is_it
            .then(|| self.talks(target))
            .ok_or_else(|| Unable::Move(other_place(self.from.as_ref())))
    }

    /// The way to Y, for a new copy and for the one it has.
    fn takes(&self, end: &dyn End) -> Result<Takes, Unable> {
        let takes = end.takes().map_err(Unable::Move)?;
        if self.pins.to != Some(takes.pin()) {
            return Err(Unable::Move(other_place(end)));
        }
        let target = self.talks(takes.target);
        Ok(Takes { target, ..takes })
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

    /// How the calls of a clip go that carry none of its video.
    fn pace(&self) -> Pace<'_> {
        Pace::new(self.clock.as_ref(), &self.stop)
    }
}

/// The storage `end` leads to another place than the move began with.
pub(super) fn other_place(end: &dyn End) -> Kept {
    kept!("carry.other_place", name = end.name())
}
