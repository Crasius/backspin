//! What lies beside a clip's video at X when the clip begins its way (`super`, The order of a clip,
//! step 1). It goes with the video or X keeps its copy: nothing is deleted there that is nowhere else.
//!
//! - **What the user wrote.** The sidecar at X is another one than this PC sent when another PC changed it.
//!   When nothing was changed here since, that one is the clip's from now on. When both were changed only the
//!   user can say which one is wanted, and the copy stays; what counts is what the user writes
//!   ([`is_same_to_the_user`]). The rest is Backspin's own and keeps no copy: what is here counts, and of the
//!   add-ons' facts those that only X has come here. A copy that does not say what was sent of it is from
//!   before 0.8.0 or was found at the place. A sidecar there from before [`SENT_AGAIN`] is the one of the
//!   first upload and nothing newer (`bsp_cloud::beside`, Which version sent a sidecar), so what is here
//!   counts.
//! - **The picture and the input track** go to Y from here, so what is missing here comes here first. What
//!   X does not give, or this PC cannot write, keeps the copy there. Under a name that was given once lies
//!   the clip's own file, whoever put it there last, and it goes along as it is; under any other name it may
//!   be another clip's. A picture that X says is gone keeps nothing: it is nowhere any more, and is made of
//!   the video.
//! - **What is deleted is what was looked at.** The copy that comes back records each file as it was read,
//!   so one that somebody puts there after this look stays. A copy from before records were kept names
//!   none of its files: one of them that holds the very bytes the clip has here is the clip's, and any
//!   other one stays there and is told.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SENT_AGAIN, SIDECAR, digest};
use bsp_cloud::source::LAYOUT_EXTENSION;
use bsp_cloud::target::names::LARGEST_SIDECAR;
use bsp_cloud::target::{Recorded, RemoteStat, Target, read_named, there};
use bsp_cloud::transfer::HELD;
use bsp_cloud::verify::{PartHasher, bare_etag};
use bsp_i18n::{kept, text};
use bsp_model::clip::Sidecar;
use bsp_store::library::clip_move::folder::CopyError;
use bsp_store::library::{ClipEntry, update_sidecar};

use super::unable::{Unable, is_full, unable, unmarked};
use super::{Leaves, Turn, Way};
use crate::beside::{LARGEST, put};

/// How long a picture is taken to be that nobody recorded the length of (our own).
const PICTURE_LEN: u64 = 1 << 20;
/// Bytes of a file here that are read at once (our own).
const STEP: usize = 1 << 16;

#[expect(clippy::multiple_inherent_impl, reason = "what goes with a clip's video")]
impl Way {
    /// Has the clip of `entry` here with all that X has beside its video, and remembers in `turn` what of
    /// it goes there (module doc); the clip as its files are now. A copy that deletes nothing takes along
    /// what is missing here and leaves the rest as it is.
    pub(super) fn agrees(&self, entry: ClipEntry, turn: &mut Turn) -> Result<ClipEntry, Unable> {
        let copy = self.from.copy_of(&entry).map_err(Unable::Move)?;
        let Some(mut copy) = copy.filter(|copy| copy.verified) else { return Ok(entry) };
        let at = self.reach(&copy)?;
        // One that records its sidecar records everything that is there.
        let is_recorded = at.names_objects() || copy.stored(SIDECAR).is_some();
        if !self.delete {
            self.brings(at.as_ref(), &entry, &mut copy)?;
            turn.leaves = Some(Leaves { copy, is_unsure: false });
            return Ok(entry);
        }
        let (entry, sidecar) = self.told_there(at.as_ref(), entry, &copy)?;
        self.brings(at.as_ref(), &entry, &mut copy)?;
        let is_unsure = !is_recorded && self.notes(at.as_ref(), &entry, &mut copy)?;
        if let Some(own) = sidecar.filter(|_| !at.names_objects()) {
            copy.objects.beside.insert(SIDECAR.to_owned(), own);
        }
        turn.leaves = Some(Leaves { copy, is_unsure });
        Ok(entry)
    }

    /// Records in `copy`, which names none of its files, those that are the clip's own (module doc).
    /// Whether another one lies there.
    fn notes(
        &self,
        at: &dyn Target,
        entry: &ClipEntry,
        copy: &mut CloudCopy,
    ) -> Result<bool, Unable> {
        let mut is_unsure = false;
        for extension in [PICTURE, INPUT, LAYOUT_EXTENSION] {
            let Some(object) = copy.sibling(extension) else { continue };
            let Some(stat) = self.ask(|| there(at, &object))? else { continue };
            let is_own = is_of(&stat, &entry.video_path.with_extension(extension));
            if is_own.unwrap_or(false) {
                copy.objects.beside.insert(extension.to_owned(), Recorded { object, stat });
            } else {
                is_unsure = true;
            }
        }
        Ok(is_unsure)
    }

    /// The sidecar at X, held against what this PC sent and what it has now; the clip after that, and the
    /// sidecar that was looked at.
    fn told_there(
        &self,
        at: &dyn Target,
        entry: ClipEntry,
        copy: &CloudCopy,
    ) -> Result<(ClipEntry, Option<Recorded>), Unable> {
        if let Some(own) = copy.stored(SIDECAR).filter(|own| !own.stat.etag.is_empty())
            && self.ask(|| at.hold(&own))?.is_some()
        {
            return Ok((entry, Some(own)));
        }
        let Some(object) = copy.sibling(SIDECAR) else { return Ok((entry, None)) };
        let read = self.ask(|| read_named(at, &object, LARGEST_SIDECAR))?;
        let theirs = read.and_then(|(stat, bytes)| {
            let own: Sidecar = serde_json::from_slice(&bytes).ok()?;
            (own.id == entry.id).then_some((stat, own))
        });
        // There is none, or it is another clip's: it stays, and says nothing of this one.
        let Some((stat, theirs)) = theirs else { return Ok((entry, None)) };
        let sent = copy.sent.get(SIDECAR).copied();
        let (here, there) = (digest(&entry.sidecar), digest(&theirs));
        let is_ours = match sent {
            Some(sent) => sent == there,
            None => theirs.version < SENT_AGAIN,
        };
        let library = self.index.library();
        let entry = if here == there || is_ours {
            Ok(entry)
        } else if sent == Some(here) {
            tracing::info!("Clip {} takes what another PC changed of it.", entry.id);
            let mut is_as_read = false;
            let taken = update_sidecar(library, &entry, |own| {
                // The user may have changed it while X was asked.
                is_as_read = digest(own) == here;
                if is_as_read {
                    let was = std::mem::replace(own, theirs);
                    // What only this library knows of its copies.
                    (own.version, own.copies) = (was.version, was.copies);
                    (own.brought_back, own.moved_from) = (was.brought_back, was.moved_from);
                }
            });
            if taken.is_ok() && !is_as_read {
                return Err(Unable::Again(kept!("carry.changed", name = self.from.name())));
            }
            taken
        } else if !is_same_to_the_user(&entry.sidecar, &theirs) {
            return Err(Unable::Stays(text!("carry.two_details").into()));
        } else if theirs.ext.keys().all(|own| entry.sidecar.ext.contains_key(own)) {
            Ok(entry)
        } else {
            update_sidecar(library, &entry, |own| {
                for (name, fact) in theirs.ext {
                    own.ext.entry(name).or_insert(fact);
                }
            })
        };
        Ok((entry.map_err(|error| unmarked(&error))?, Some(Recorded { object, stat })))
    }

    /// Brings here what X has beside the video and this PC does not, and records in `copy` what it was
    /// (module doc).
    fn brings(
        &self,
        at: &dyn Target,
        entry: &ClipEntry,
        copy: &mut CloudCopy,
    ) -> Result<(), Unable> {
        let folder = entry.video_path.parent().unwrap_or(&entry.video_path);
        for extension in [PICTURE, INPUT] {
            let path = entry.video_path.with_extension(extension);
            let is_removed = extension == INPUT && entry.sidecar.input_removed;
            if is_removed || path.exists() || copy.has_none(extension) {
                continue;
            }
            let own = copy.stored(extension);
            let named = own.as_ref().map(|own| own.object.clone());
            let Some(object) = named.or_else(|| copy.sibling(extension)) else { continue };
            // An input track of an unknown length may be as long as any.
            let most = if extension == INPUT { LARGEST } else { PICTURE_LEN };
            let len = own.as_ref().map(|own| own.stat.size.as_bytes()).filter(|len| *len > 0);
            let len = len.or_else(|| copy.sent.get(extension).copied()).unwrap_or(most);
            let _held = HELD.take(&self.stop, len).ok_or(Unable::Stopped)?;
            let read = self.ask(|| read_named(at, &object, LARGEST))?;
            let Some((stat, bytes)) = read else {
                match own {
                    Some(_) if extension == INPUT => return Err(self.does_not_come(INPUT)),
                    Some(_) => copy.drops(extension),
                    None => {}
                }
                continue;
            };
            if let Some(own) = own.filter(|own| !own.is(&stat)) {
                if !at.is_once(&own.object) {
                    return Err(self.does_not_come(extension));
                }
                copy.objects.beside.insert(extension.to_owned(), Recorded { stat, ..own });
            }
            put(entry, extension, &bytes).map_err(|error| {
                let is_full = is_full(&error);
                unable(folder, if is_full { CopyError::Full } else { CopyError::Failed(error) })
            })?;
        }
        Ok(())
    }
}

/// Whether two sidecars of a clip say the same of what the user writes: its name, where it is filed, what they
/// said of its moments, the look over it, and whether its input track was removed.
fn is_same_to_the_user(own: &Sidecar, other: &Sidecar) -> bool {
    own.title == other.title
        && own.tags == other.tags
        && own.favourite == other.favourite
        && own.collections == other.collections
        && own.labels == other.labels
        && own.overlay == other.overlay
        && own.input_removed == other.input_removed
}

/// Whether the file here holds the very bytes `stat` is of.
fn is_of(stat: &RemoteStat, here: &Path) -> io::Result<bool> {
    let mut file = File::open(here)?;
    let (mut sum, mut buffer) = (PartHasher::new(), vec![0_u8; STEP]);
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(sum.finish().to_string() == bare_etag(&stat.etag));
        }
        sum.update(buffer.get(..read).unwrap_or_default());
    }
}
