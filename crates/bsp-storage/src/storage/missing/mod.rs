//! The clips that lie at the place and are missing from this PC's library: after Windows was set up
//! again, on a second PC, after the clips folder was lost. Each joins the library as a clip that is
//! only at the place, with its picture, its input track, title and tags; its video stays there and
//! plays from there.
//!
//! - **What is there** is the place's list of files ([`lying`]). A clip is a video with the sidecar
//!   that went up after it; a video without one never finished.
//! - **What is missing** is a clip whose video no sidecar here names and whose id no clip here has.
//!   Only its sidecar tells the id, so the sidecars of unknown videos are read once and remembered
//!   ([`Known`]).
//! - **What does not come** is a clip whose video the place cannot prove ([`Reach::looks_at`]): a clip
//!   that is only at a place is as good as its copy there. It is counted and told
//!   ([`Looked::unproven`]), and stays where it is; an older upload of the same clip takes its turn. Nor
//!   does one whose video went while its sidecar was read: the place is asked for each video once more right
//!   before its clip joins the library, and the checksum it has of the video goes into the copy.
//! - **An entry that is only at the place and whose video is gone there**, because another PC sent the
//!   clip again, gives way to the newer copy of the same clip ([`Batch::makes_way`]).
//! - **What came so is nobody's to delete by himself** (`bsp_cloud::Objects::stays`): the PC that sent it
//!   may have nothing else.
//! - **What comes back by itself** ([`Wanted::Unknown`], for a place the storage signs in to) is what
//!   this PC never knew. A clip it knew and that is gone was deleted here while its copy stayed, so
//!   it is only counted, and the user's word ([`Wanted::Everything`]) brings it back too. On a PC
//!   that used the account before this was kept nobody can tell the two apart: there the first look
//!   only counts.
//! - **A clip that is here** and lost its picture or its input track gets it back in the same look
//!   (`complete`); the counts are of the missing clips alone. An input track that was removed stays
//!   out in both cases, and the copy names it until it is deleted there (`crate::beside`).
//! - **Copies whose clip is gone** at a service, because a plan ended, leave the sidecars
//!   ([`Look::forget_gone`]), in a look that [`Look::is_recheck`] alone: the add-on said that files
//!   may have been deleted, or a clip was not there. A clip that is only at the place leaves the
//!   library with its copy, so a list without it decides nothing by itself: the place is asked for the
//!   very file, and has to say that it is gone. The sidecars are read
//!   first and the list second, so a clip that goes up meanwhile is not judged, and only a list that
//!   came whole decides. A folder or a bucket is never judged so: an empty one may be another disk
//!   under the same name. [`Wanted::Gone`] looks for them alone.
//! - **How.** The small files of [`BATCH`] clips are read side by side, newest clips first; the app
//!   hears of each batch, so the library fills while it goes on. What was added stays when a call
//!   fails, and the next look goes on from there. It never waits for a game.
//! - **In memory** are the list, the sidecars of one batch, together no longer than one may be
//!   ([`next_batch`]), and pictures and input tracks as far as the transfers leave room ([`HELD`]).

#[cfg(test)]
mod bucket_tests;
mod complete;
mod known;
mod lying;
#[cfg(test)]
mod two_pcs_tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR, digest};
use bsp_cloud::target::names::{LARGEST_SIDECAR, bare};
use bsp_cloud::transfer::{HELD, Holding};
use bsp_cloud::verify::bare_etag;
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_cloud::{CloudCopy, Objects, TargetId};
use bsp_i18n::{Kept, kept};
use bsp_model::addon::AddonId;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, Beside, ClipEntry, HeldClip, Trigger, add_remote, delete_clips_if};

use self::known::Memory;
use self::lying::{File, Files, Lying};
use super::Alive;
use super::place::Reach;
use crate::library::patch_own_copy;
use crate::restore::{in_lanes, stem_of};

pub(super) use self::known::Known;

/// Clips whose small files one call signs, three each at most (our own; Backspin Cloud signs 500
/// objects).
const BATCH: usize = 160;

/// How a look goes on.
#[derive(Debug)]
pub(super) enum Step {
    /// So many clips of those it reads were looked at; after a batch one of those added, for the
    /// app.
    Adding {
        done: usize,
        total: usize,
        added: Option<ClipId>,
    },
    /// The copies of these clips are gone.
    Gone(Vec<ClipId>),
    Ended(Looked),
}

/// Which clips a look brings back (module doc, What comes back by itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Wanted {
    /// None: only the copies whose clip is gone are looked for.
    Gone,
    Unknown,
    Everything,
}

/// What a look came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Looked {
    pub(super) added: usize,
    /// Clips at the place that the library does not have.
    pub(super) missing: usize,
    /// Those of them the place cannot prove (module doc, What does not come).
    pub(super) unproven: usize,
    /// Why it did not get to the end.
    pub(super) why: Option<Kept>,
}

impl Looked {
    /// What came of a batch, whose clips count as missing already.
    fn count(&mut self, came: &Came) {
        self.missing -= came.settled + came.added.len();
        self.unproven += came.unproven;
        self.added += came.added.len();
    }
}

/// One look (module doc).
pub(super) struct Look {
    pub(super) library: Arc<Catalogue>,
    pub(super) addon: AddonId,
    pub(super) place: TargetId,
    /// The place's name on a copy.
    pub(super) label: String,
    pub(super) reach: Reach,
    pub(super) known: Arc<Known>,
    pub(super) wanted: Wanted,
    /// The copies whose clip is gone are looked for too (module doc).
    pub(super) is_recheck: bool,
    pub(super) now: WallTime,
    pub(super) stop: Arc<StopSignal>,
    pub(super) _alive: Alive,
}

impl Look {
    /// Looks, adds what is missing and tells each step.
    pub(super) fn run(&self, told: &(dyn Fn(Step) + Sync)) {
        let mut looked = Looked::default();
        looked.why = self.look(&mut looked, told).err();
        told(Step::Ended(looked));
    }

    fn look(&self, looked: &mut Looked, told: &(dyn Fn(Step) + Sync)) -> Result<(), Kept> {
        let library = self.library.now();
        let is_judged = self.is_recheck && matches!(self.reach, Reach::Signed(_));
        let before = is_judged.then(|| library::scan(library));
        let is_named = before.as_ref().is_some_and(|scan| !self.named(scan).is_empty());
        if self.wanted == Wanted::Gone && !is_named {
            return Ok(());
        }
        // The list before the library is read: a clip that goes up meanwhile is not in it, or its
        // sidecar here names it.
        let files = lying::files(&self.reach).map_err(|error| error.what)?;
        if let Some(before) = before {
            let there: HashSet<&str> = files.iter().map(|file| &*file.object).collect();
            let recorded = before.entries.iter().chain(&before.remote_only);
            let gone = self.forget_gone(recorded, &there);
            if !gone.is_empty() {
                told(Step::Gone(gone));
            }
        }
        if self.wanted == Wanted::Gone {
            return Ok(());
        }
        let clips = lying::clips(&self.reach, files);
        let scan = library::scan(library);
        let named = self.named(&scan);
        let strays = self.strays(&scan.remote_only, &clips);
        let all = scan.entries.iter().chain(&scan.remote_only).map(|entry| entry.id);
        let mut here: HashSet<ClipId> = all.filter(|id| !strays.contains_key(id)).collect();
        let adds = self.wanted == Wanted::Everything
            || self.known.was_looked_at(&self.place)
            || named.is_empty();
        self.known.keep(&self.place, clips.iter().map(|clip| &*clip.video.object), &named);
        if adds {
            // Before the first clip: a look that breaks off goes on, it does not only count.
            self.known.looked_at(&self.place);
        }
        complete::run(self, &clips, (&scan.entries, &scan.remote_only), &named)?;
        let mut unread = Vec::new();
        for clip in clips.iter().filter(|clip| !named.contains_key(&clip.video.object)) {
            match self.known.memory_of(&clip.video.object) {
                Memory::Clip(id) if here.contains(&id) => {}
                Memory::Clip(_) | Memory::Upload if self.wanted == Wanted::Unknown => {
                    looked.missing += 1;
                }
                _ => unread.push(clip),
            }
        }
        let total = unread.len();
        let (mut unread, mut done) = (&*unread, 0);
        while let Some(batch) = next_batch(&mut unread) {
            if self.stop.stopped() {
                return Ok(());
            }
            looked.missing += batch.len();
            let count = AtomicUsize::new(done);
            let tell = || {
                let done = count.fetch_add(1, Ordering::Relaxed);
                // About a hundred times in all, however many there are.
                if adds && done.is_multiple_of((total / 100).max(1)) {
                    told(Step::Adding { done, total, added: None });
                }
            };
            let (here, strays) = (&mut here, &strays);
            let mut batch = Batch { look: self, here, strays, clips: batch, told: &tell };
            let came = batch.run(adds)?;
            looked.count(&came);
            done += batch.clips.len();
            if adds {
                told(Step::Adding { done, total, added: came.added.last().copied() });
            }
            if let Some(why) = came.failed {
                looked.missing += total - done;
                return Err(why);
            }
        }
        self.known.looked_at(&self.place);
        Ok(())
    }

    /// Room in memory for `files`, once it is free; `None` when the look was stopped.
    fn holds<'f>(&self, files: impl IntoIterator<Item = &'f File>) -> Option<Holding<'static>> {
        HELD.take(self.stop.as_ref(), files.into_iter().map(|file| file.bytes).sum())
    }

    /// The copy of the clip of `entry` at this place.
    fn copy_of(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        CloudCopy::on_addon(&entry.sidecar, self.addon.as_str(), &self.place)
    }

    /// The videos at this place that the clips of `scan` name.
    fn named(&self, scan: &library::LibraryScan) -> HashMap<String, ClipId> {
        let all = scan.entries.iter().chain(&scan.remote_only);
        all.filter_map(|entry| Some((self.copy_of(entry)?.object, entry.id))).collect()
    }

    /// The clips of `away` that are only at this place and whose video is not among `clips`.
    fn strays<'a>(
        &self,
        away: &'a [ClipEntry],
        clips: &[Lying],
    ) -> HashMap<ClipId, (&'a ClipEntry, CloudCopy)> {
        let listed: HashSet<&str> = clips.iter().map(|clip| &*clip.video.object).collect();
        let alone = away.iter().filter(|entry| entry.sidecar.copies.len() == 1);
        let own = alone.filter_map(|entry| Some((entry.id, (entry, self.copy_of(entry)?))));
        own.filter(|(_, (_, copy))| !listed.contains(&*copy.object)).collect()
    }

    /// Takes the copies out of the sidecars whose video is not `there` any more (module doc); the
    /// clips they were of.
    fn forget_gone<'a>(
        &self,
        recorded: impl Iterator<Item = &'a ClipEntry>,
        there: &HashSet<&str>,
    ) -> Vec<ClipId> {
        let unlisted: Vec<(&ClipEntry, CloudCopy)> = recorded
            .filter_map(|entry| Some((entry, self.copy_of(entry)?)))
            .filter(|(_, copy)| !there.contains(&*copy.object))
            .collect();
        let forget = |(entry, copy): &(&ClipEntry, CloudCopy)| {
            let is_gone = || matches!(self.reach.target().hold(&copy.video()), Ok(None));
            if !entry.video_path.exists() && !is_gone() {
                tracing::warn!("The list lacks clip {}, which is only there; it stays.", entry.id);
                return None;
            }
            let own = (*entry, &self.addon);
            let patched = patch_own_copy(&self.library, own, copy, |_gone| None);
            if let Err(error) = &patched {
                tracing::warn!("The sidecar of clip {} still names its copy: {error}", entry.id);
            }
            patched.is_ok().then_some(entry.id)
        };
        in_lanes(&unlisted, forget).into_iter().flatten().collect()
    }

    /// The copy of `clip`, which the place can prove, by `crc64nvme` where it keeps one, as the library
    /// records it. Its sidecar went up after the place had taken the whole video, so what lies there stands
    /// for it. When the file was last written nobody noted; a video that is brought back gets the clip's time.
    fn copy(&self, clip: &Lying, sidecar: &Sidecar, crc64nvme: Option<u64>) -> CloudCopy {
        let is_signed = matches!(self.reach, Reach::Signed(_));
        // In a bucket a track is the clip's by its name alone. One that lies there though the clip has
        // none any more may be anybody's, and what is recorded here is deleted with the clip.
        let is_own = |extension: &str| is_signed || extension != INPUT || !sidecar.input_removed;
        let own = || clip.beside.iter().filter(|(extension, _)| is_own(extension));
        let mut beside = std::collections::BTreeMap::new();
        if is_signed {
            beside.extend(own().map(|(extension, file)| (extension.clone(), file.object.clone())));
        }
        // Another PC sent it (module doc).
        let mut objects = Objects { stays: true, ..Objects::default() };
        if beside.is_empty() {
            objects
                .beside
                .extend(own().map(|(extension, file)| (extension.clone(), file.recorded())));
        }
        let mark = |extension: &str| match extension {
            SIDECAR => Some(digest(sidecar)),
            _ => clip.beside.get(extension).filter(|_| is_own(extension)).map(|file| file.bytes),
        };
        let sent = [PICTURE, INPUT, SIDECAR]
            .into_iter()
            .filter_map(|extension| Some((extension.to_owned(), mark(extension)?)));
        CloudCopy {
            target: self.place.clone(),
            object: clip.video.object.clone(),
            beside,
            sent: sent.collect(),
            objects,
            size: ByteSize::from_bytes(clip.video.bytes),
            file_modified: sidecar.created,
            etag: bare_etag(&clip.video.etag),
            crc64nvme,
            uploaded: clip.video.at.unwrap_or(self.now),
            verified: true,
            left: Vec::new(),
        }
    }
}

/// Takes the next batch off `clips` (module doc, In memory).
fn next_batch<'a>(clips: &mut &'a [&'a Lying]) -> Option<&'a [&'a Lying]> {
    let mut bytes = 0;
    let fits = |clip: &&&Lying| {
        bytes += clip.beside.get(SIDECAR).map_or(0, |own| own.bytes);
        bytes <= LARGEST_SIDECAR
    };
    let count = clips.iter().take(BATCH).take_while(fits).count();
    let (batch, rest) = clips.split_at_checked(count).filter(|_| count > 0)?;
    *clips = rest;
    Some(batch)
}

/// The clips one call signs the addresses of.
struct Batch<'a> {
    look: &'a Look,
    /// The ids of the library's clips, without the strays.
    here: &'a mut HashSet<ClipId>,
    /// The clips that may be nowhere any more ([`Look::strays`]).
    strays: &'a HashMap<ClipId, (&'a ClipEntry, CloudCopy)>,
    clips: &'a [&'a Lying],
    /// Called before each clip is added.
    told: &'a (dyn Fn() + Sync),
}

/// What came of a clip that is missing here.
enum Put {
    Added(ClipId),
    /// The library has it, as a newer copy of it.
    Settled,
    /// Its video is gone, or the look was stopped: the next one reads it anew.
    Stays,
    /// The place cannot prove its video.
    Unproven,
}

/// What came of the clips of a batch.
#[derive(Default)]
struct Came {
    /// How many are in the library already or never will be (a sidecar that does not read).
    settled: usize,
    /// How many are not there because the place cannot prove them.
    unproven: usize,
    /// Those it added.
    added: Vec<ClipId>,
    /// Why it cannot go on.
    failed: Option<Kept>,
}

/// A clip with its sidecar and what that was read from.
type Read<'a> = (&'a Lying, Sidecar, Vec<u8>);

impl<'a> Batch<'a> {
    /// The clips whose sidecar reads, the newest first; the others are settled, or why one did not come.
    fn reads(&self, files: &Files<'_>, came: &mut Came) -> Vec<Read<'a>> {
        let sidecars = in_lanes(self.clips, |clip| files.read(clip.beside.get(SIDECAR)));
        let mut read = Vec::new();
        for (clip, json) in self.clips.iter().zip(sidecars) {
            let json = match json {
                Ok(Some(json)) => json,
                Err(why) => {
                    came.failed.get_or_insert(why);
                    continue;
                }
                Ok(None) => {
                    tracing::warn!("The sidecar of {} is not given out.", clip.video.object);
                    came.settled += 1;
                    continue;
                }
            };
            match serde_json::from_slice::<Sidecar>(&json) {
                Ok(sidecar) => read.push((*clip, sidecar, json)),
                Err(error) => {
                    tracing::warn!("The sidecar of {} does not read: {error}", clip.video.object);
                    came.settled += 1;
                }
            }
        }
        read
    }

    /// Reads the sidecars and, when it `adds`, puts the clips into the library.
    fn run(&mut self, adds: bool) -> Result<Came, Kept> {
        let look = self.look;
        let wanted: &[&str] = if adds { &[SIDECAR, PICTURE, INPUT] } else { &[SIDECAR] };
        let stored = self
            .clips
            .iter()
            .flat_map(|clip| wanted.iter().filter_map(|extension| clip.beside.get(*extension)));
        let files = Files::of(&look.reach, stored)?;
        let mut came = Came::default();
        let mut left = self.reads(&files, &mut came);
        let named = |(clip, sidecar, _): &Read<'_>| (clip.video.object.clone(), sidecar.id);
        let mut read: Vec<(String, ClipId)> = left.iter().map(named).collect();
        let mut open = Vec::new();
        loop {
            // The newest of two uploads of one clip is the clip. The older one is settled with it, unless
            // the place cannot prove the newest.
            let (mut wanted, mut older) = (Vec::new(), Vec::new());
            for own in left {
                if self.here.contains(&own.1.id) {
                    older.push(own);
                } else if !look.reach.proves(&own.0.video.etag) {
                    came.unproven += 1;
                } else if adds {
                    self.here.insert(own.1.id);
                    wanted.push(own);
                }
            }
            left = older;
            if wanted.is_empty() {
                break;
            }
            let puts = in_lanes(&wanted, |(clip, sidecar, json)| {
                (self.told)();
                self.put(&files, clip, (sidecar, json))
            });
            for ((clip, sidecar, _), put) in wanted.iter().zip(puts) {
                match put {
                    Ok(Put::Added(id)) => came.added.push(id),
                    Ok(Put::Settled) => came.settled += 1,
                    Ok(Put::Unproven) => {
                        came.unproven += 1;
                        self.here.remove(&sidecar.id);
                    }
                    Ok(Put::Stays) => open.push((&clip.video.object, sidecar.id)),
                    Err(why) => {
                        came.failed.get_or_insert(why);
                        open.push((&clip.video.object, sidecar.id));
                    }
                }
            }
        }
        came.settled += left.len();
        for (object, id) in open {
            self.here.remove(&id);
            read.retain(|(own, _)| own != object);
        }
        look.known.read(&look.place, read);
        Ok(came)
    }

    /// Puts `clip` into the library, when its video is there at this moment as it was listed.
    fn put(
        &self,
        files: &Files<'_>,
        clip: &Lying,
        (sidecar, json): (&Sidecar, &[u8]),
    ) -> Result<Put, Kept> {
        let look = self.look;
        let picture = clip.beside.get(PICTURE);
        let input = clip.beside.get(INPUT).filter(|_| !sidecar.input_removed);
        let Some(_held) = look.holds(picture.into_iter().chain(input)) else {
            return Ok(Put::Stays);
        };
        let (picture, input) = (files.read(picture)?, files.read(input)?);
        let there = look.reach.looks_at(&clip.video.recorded());
        let Some((now, is_proven)) = there.map_err(|error| error.what)? else {
            return Ok(Put::Stays);
        };
        if !is_proven {
            return Ok(Put::Unproven);
        }
        if !self.makes_way(sidecar.id)? {
            return Ok(Put::Settled);
        }
        let beside = Beside { picture: picture.as_deref(), input: input.as_deref() };
        let copy = look.copy(clip, sidecar, now.crc64nvme);
        let copy = copy.into_copy_of(look.addon.clone(), &look.label);
        let name = bare(&clip.video.name);
        add_remote(&look.library, json, (stem_of(&name), beside), &copy)
            .map(|entry| Put::Added(entry.id))
            .map_err(|error| kept!("storage.not_written", error = error.to_string()))
    }

    /// Whether the clip `id` may join the library: also in the place of a stray, once the place says that
    /// its video is gone and while nothing else of it changed (module doc).
    fn makes_way(&self, id: ClipId) -> Result<bool, Kept> {
        let Some((stray, copy)) = self.strays.get(&id) else { return Ok(true) };
        let held = self.look.reach.target().hold(&copy.video()).map_err(|error| error.what)?;
        if held.is_some() {
            return Ok(false);
        }
        let is_same = |seen: &ClipEntry, now: &HeldClip| {
            now.video().is_none() && now.entry().sidecar.copies == seen.sidecar.copies
        };
        let (library, stray) = (&self.look.library, std::slice::from_ref(*stray));
        let went = delete_clips_if(library, stray, Trigger::CopyGone, &is_same);
        Ok(went.kept.is_empty())
    }
}
