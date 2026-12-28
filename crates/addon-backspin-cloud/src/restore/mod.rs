//! The clips that lie in Backspin Cloud and are missing from this PC's library: after Windows was
//! set up again, on a second PC, after the clips folder was lost. Each joins the library as a clip
//! that is only in the cloud, with its picture, its input track, title and tags; its video stays
//! there and plays from there.
//!
//! - **What is there** is the service's list of objects ([`clips_of`]). A clip is a video with the
//!   sidecar that went up after it; a video without one never finished, and what a link plays has
//!   none either.
//! - **What is missing** is a clip whose object no sidecar here names and whose id no clip here
//!   has. Only its sidecar tells the id, so the sidecars of unknown objects are read once and
//!   remembered ([`Known`]).
//! - **What comes back by itself** is what this PC never knew. A clip it knew and that is gone was
//!   deleted here while its copy stayed, so it is only counted; the page offers those, and the
//!   user's word ([`Wanted::Everything`]) brings them back too. On a PC that used the account before
//!   this file was kept nobody can tell the two apart: there the first look only counts.
//! - **A clip that is here** and lost its picture or its input track gets it back in the same look
//!   (`complete`); the counts are of the missing clips alone. An input track that was removed stays
//!   out in both cases, and the copy names it until it is deleted there (`bsp_addon_kit::beside`).
//! - **How far it is** is told from the first clip on, about a hundred times in a look
//!   ([`Batch::told`]).
//! - **How.** The service signs the addresses of the small files of [`BATCH`] clips in one call, the
//!   store gives them on several threads ([`in_lanes`]), newest clips first; an input track the
//!   service does not give out this way is read as a video is (`files`). The app hears of
//!   each batch, so the library fills while it goes on. What was added stays when a call fails, and
//!   the next look goes on from there.

mod complete;
mod files;
mod known;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsp_addon_kit::restore::{in_lanes, stem_of};
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR, digest, video_of};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, kept};
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::{self, Beside, add_remote};
use bsp_store::{AppPaths, settings_file};

use self::files::Files;
pub(crate) use self::known::Known;
use self::known::Memory;
use crate::addon::{BACKSPIN_CLOUD, LABEL, addon_id};
use crate::service::answers::Stored;
use crate::target::CloudTarget;

/// Clips whose small files one call signs, three each at most (our own; the service signs 500
/// objects).
const BATCH: usize = 160;

/// A clip as it lies in the cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CloudClip {
    video: Stored,
    /// The objects beside the video by their extension; `json` is among them.
    beside: BTreeMap<String, Stored>,
}

/// How a look goes on.
#[derive(Debug)]
pub(crate) enum Step {
    /// So many clips of those it reads were looked at; after a batch one of those added, for the
    /// app.
    Adding {
        done: usize,
        total: usize,
        added: Option<ClipId>,
    },
    Ended(Looked),
}

/// The looks as the control thread keeps them (`crate::desk`).
#[derive(Debug, Default)]
pub(crate) struct Looks {
    /// The next one waits for a read of the account.
    pub(crate) due: Option<Wanted>,
    /// What the one that runs brings back.
    pub(crate) running: Option<Wanted>,
    /// The clips the running one adds, so many of so many.
    pub(crate) adding: Option<(usize, usize)>,
    /// The user asked for the clips and has no answer yet; until then another click is the same
    /// one.
    pub(crate) is_asked: bool,
    /// The clips the last look the user asked for added, until the page opens anew.
    pub(crate) added: Option<usize>,
    /// What the last one came to.
    pub(crate) looked: Looked,
}

/// Which clips a look brings back (module doc, What comes back by itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Wanted {
    Unknown,
    /// The user asked for the clips this PC knew, too.
    Everything,
}

/// What a look came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Looked {
    pub(crate) added: usize,
    /// Clips in the cloud that the library does not have.
    pub(crate) missing: usize,
    /// Why it did not get to the end.
    pub(crate) why: Option<Kept>,
}

/// One look for `account` (module doc).
pub(crate) struct Look<'a> {
    pub(crate) paths: &'a AppPaths,
    pub(crate) account: &'a TargetId,
    pub(crate) target: &'a CloudTarget,
    pub(crate) known: &'a Known,
    pub(crate) wanted: Wanted,
}

impl Look<'_> {
    /// Looks, adds what is missing and tells each step.
    pub(crate) fn run(&self, told: &(dyn Fn(Step) + Sync)) {
        let mut looked = Looked::default();
        looked.why = self.look(&mut looked, told).err();
        told(Step::Ended(looked));
    }

    fn look(&self, looked: &mut Looked, told: &(dyn Fn(Step) + Sync)) -> Result<(), Kept> {
        // The list first: a clip that goes up meanwhile is not in it, or its sidecar here names it.
        let objects = self.target.objects().map_err(|error| error.what)?;
        if self.target.account().map_err(|error| error.what)? != *self.account {
            return Err(kept!("place.other_account"));
        }
        let clips = clips_of(objects);
        let storage = settings_file::load(self.paths).settings.storage;
        let paths = self.paths.clone().with_storage(&storage);
        let scan = library::scan(&paths);
        let mut here = HashSet::new();
        let mut named = HashMap::new();
        for entry in scan.entries.iter().chain(&scan.remote_only) {
            here.insert(entry.id);
            if let Some(copy) = CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, self.account) {
                named.insert(copy.object, entry.id);
            }
        }
        let adds = self.wanted == Wanted::Everything
            || self.known.was_looked_at(self.account)
            || named.is_empty();
        self.known.keep(self.account, clips.iter().map(|clip| &*clip.video.id), &named);
        if adds {
            // Before the first clip: a look that breaks off goes on, it does not only count.
            self.known.looked_at(self.account);
        }
        let of_library = (&*scan.entries, &*scan.remote_only);
        complete::run((self.target, self.known), &clips, of_library, &named)?;
        let mut unread = Vec::new();
        for clip in clips.iter().filter(|clip| !named.contains_key(&clip.video.id)) {
            match self.known.memory_of(&clip.video.id) {
                Memory::Clip(id) if here.contains(&id) => {}
                Memory::Clip(_) | Memory::Upload if self.wanted == Wanted::Unknown => {
                    looked.missing += 1;
                }
                _ => unread.push(clip),
            }
        }
        let total = unread.len();
        let mut done = 0;
        for batch in unread.chunks(BATCH) {
            looked.missing += batch.len();
            let count = AtomicUsize::new(done);
            let tell = || {
                let done = count.fetch_add(1, Ordering::Relaxed);
                if adds && done.is_multiple_of((total / 100).max(1)) {
                    told(Step::Adding { done, total, added: None });
                }
            };
            let mut batch =
                Batch { look: self, paths: &paths, here: &mut here, clips: batch, told: &tell };
            let (settled, added, failed) = batch.run(adds)?;
            looked.missing -= settled;
            looked.added += added.len();
            done += batch.clips.len();
            if adds {
                told(Step::Adding { done, total, added: added.last().copied() });
            }
            if let Some(why) = failed {
                looked.missing += total - done;
                return Err(why);
            }
        }
        self.known.looked_at(self.account);
        Ok(())
    }
}

/// The clips one call signs the addresses of.
struct Batch<'a, 'l> {
    look: &'a Look<'l>,
    paths: &'a AppPaths,
    /// The ids of the library's clips.
    here: &'a mut HashSet<ClipId>,
    clips: &'a [&'a CloudClip],
    /// Called before each clip is added.
    told: &'a (dyn Fn() + Sync),
}

impl Batch<'_, '_> {
    /// Reads the sidecars and, when it `adds`, puts the clips into the library: how many are there
    /// now or never will be (a sidecar that does not read), those it added, and why it cannot go
    /// on.
    fn run(&mut self, adds: bool) -> Result<(usize, Vec<ClipId>, Option<Kept>), Kept> {
        let known = self.look.known;
        let wanted: &[&str] = if adds { &[SIDECAR, PICTURE, INPUT] } else { &[SIDECAR] };
        let stored = self
            .clips
            .iter()
            .flat_map(|clip| wanted.iter().filter_map(|extension| clip.beside.get(*extension)));
        let files = Files::of(self.look.target, stored)?;
        let sidecars = in_lanes(self.clips, |clip| files.read(clip.beside.get(SIDECAR)));
        let (mut settled, mut failed) = (0, None);
        let mut wanted = Vec::new();
        let mut read = Vec::new();
        for (clip, json) in self.clips.iter().zip(sidecars) {
            let json = match json {
                Ok(Some(json)) => json,
                Err(why) => {
                    failed.get_or_insert(why);
                    continue;
                }
                Ok(None) => {
                    tracing::warn!("The sidecar of {} is not given out.", clip.video.id);
                    settled += 1;
                    continue;
                }
            };
            let sidecar = match serde_json::from_slice::<Sidecar>(&json) {
                Ok(sidecar) => sidecar,
                Err(error) => {
                    tracing::warn!("The sidecar of {} does not read: {error}", clip.video.id);
                    settled += 1;
                    continue;
                }
            };
            read.push((clip.video.id.clone(), sidecar.id));
            // The newest of two uploads of one clip is the clip; the older one is settled with it.
            if self.here.contains(&sidecar.id) {
                settled += 1;
            } else if adds {
                self.here.insert(sidecar.id);
                wanted.push((*clip, sidecar, json));
            }
        }
        let account = self.look.account;
        let told = self.told;
        let put = in_lanes(&wanted, |(clip, sidecar, json)| {
            told();
            let picture = files.read(clip.beside.get(PICTURE))?;
            let input = clip.beside.get(INPUT).filter(|_| !sidecar.input_removed);
            let input = files.read(input)?;
            let beside = Beside { picture: picture.as_deref(), input: input.as_deref() };
            let copy = clip.copy(account, sidecar).into_copy_of(addon_id(), LABEL);
            add_remote(self.paths, json, (stem_of(&clip.video.name), beside), &copy)
                .map(|entry| entry.id)
                .map_err(|error| kept!("restore.not_written", error = error.to_string()))
        });
        let mut added = Vec::new();
        for ((clip, sidecar, _), put) in wanted.iter().zip(put) {
            match put {
                Ok(id) => added.push(id),
                Err(why) => {
                    self.here.remove(&sidecar.id);
                    read.retain(|(object, _)| *object != clip.video.id);
                    failed.get_or_insert(why);
                }
            }
        }
        known.read(account, read);
        Ok((settled + added.len(), added, failed))
    }
}

impl CloudClip {
    /// The copy the library records. The service completed the object only at the size the upload
    /// named, after the store took each part by its checksum, so it stands for the video. When
    /// the file was last written nobody noted; a video that is brought back gets the clip's time.
    fn copy(&self, account: &TargetId, sidecar: &Sidecar) -> CloudCopy {
        let beside =
            self.beside.iter().map(|(extension, stored)| (extension.clone(), stored.id.clone()));
        let mark = |extension: &str| match extension {
            SIDECAR => Some(digest(sidecar)),
            _ => self.beside.get(extension).map(|stored| stored.size),
        };
        let sent = [PICTURE, INPUT, SIDECAR]
            .into_iter()
            .filter_map(|extension| Some((extension.to_owned(), mark(extension)?)));
        CloudCopy {
            target: account.clone(),
            object: self.video.id.clone(),
            beside: beside.collect(),
            sent: sent.collect(),
            size: ByteSize::from_bytes(self.video.size),
            file_modified: sidecar.created,
            etag: bsp_cloud::verify::bare_etag(&self.video.etag),
            crc64nvme: None,
            uploaded: self.video.created_at.unwrap_or(sidecar.created),
            verified: true,
        }
    }
}

/// The clips among `objects`, newest upload first (module doc). A name is a label and not unique:
/// the ids are in the order the uploads began, and what goes up with a video goes after it and
/// before the next one of its name. What was sent later for a video that was there names it
/// (`bsp_cloud::beside`, Labels), and the newest one holds.
fn clips_of(mut objects: Vec<Stored>) -> Vec<CloudClip> {
    objects.sort_by(|a, b| a.id.cmp(&b.id));
    let mut clips: Vec<CloudClip> = Vec::new();
    let mut last: HashMap<String, usize> = HashMap::new();
    let mut videos: HashMap<String, usize> = HashMap::new();
    for object in objects {
        let path = Path::new(&object.name);
        let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
            continue;
        };
        let name = path.with_extension("").to_string_lossy().into_owned();
        if extension == "mp4" {
            videos.insert(object.id.clone(), clips.len());
            last.insert(name, clips.len());
            clips.push(CloudClip { video: object, beside: BTreeMap::new() });
            continue;
        }
        let extension = extension.to_owned();
        if let Some(at) = video_of(&name).and_then(|video| videos.get(video)) {
            clips.get_mut(*at).map(|clip| clip.beside.insert(extension, object));
        } else if let Some(clip) = last.get(&name).and_then(|at| clips.get_mut(*at)) {
            clip.beside.entry(extension).or_insert(object);
        }
    }
    clips.retain(|clip| clip.beside.contains_key("json"));
    clips.reverse();
    clips
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of two uploads of one name each has what followed it; a video without a sidecar and a
    /// link's file are no clips.
    #[test]
    fn a_clip_is_a_video_with_the_sidecar_that_followed_it() {
        let object = |id: &str, name: &str| Stored {
            id: id.to_owned(),
            name: name.to_owned(),
            size: 1,
            etag: String::new(),
            created_at: None,
        };
        let clips = clips_of(vec![
            object("6", "Game/a.json"),
            object("1", "Game/a.mp4"),
            object("2", "Game/a.jpg"),
            object("3", "Game/a.json"),
            object("4", "Game/a.mp4"),
            object("5", "Game/a.v2.mp4"),
            object("7", "Game/a (link).mp4"),
            object("8", "Game/a.v2.json"),
            object("9", "Other/a.jpg"),
        ]);
        let id = |clip: &CloudClip, extension: &str| {
            clip.beside.get(extension).map(|stored| stored.id.clone())
        };
        let found: Vec<_> = clips
            .iter()
            .map(|clip| (&*clip.video.id, id(clip, "json").unwrap(), id(clip, "jpg")))
            .collect();
        let s = str::to_owned;
        assert_eq!(found, [("5", s("8"), None), ("4", s("6"), None), ("1", s("3"), Some(s("2")))]);
    }

    /// Two uploads of one name: what was sent later for the first one is its own though the second
    /// one went up in between, the newest one holds, and one for a video that is gone is nobody's.
    #[test]
    fn a_file_sent_later_belongs_to_the_video_it_names() {
        let object = |id: &str, name: String| Stored {
            id: id.to_owned(),
            name,
            size: 1,
            etag: String::new(),
            created_at: None,
        };
        let label =
            |video: &str, extension: &str| bsp_cloud::beside::label("G/a", video, extension);
        let clips = clips_of(vec![
            object("01", "G/a.mp4".to_owned()),
            object("02", "G/a.json".to_owned()),
            object("03", "G/a.mp4".to_owned()),
            object("04", "G/a.json".to_owned()),
            object("05", label("01", "bspinput")),
            object("06", label("01", "json")),
            object("07", label("01", "json")),
            object("08", label("00", "json")),
        ]);
        let of = |clip: &CloudClip| -> Vec<String> {
            clip.beside.values().map(|stored| stored.id.clone()).collect()
        };
        assert_eq!(clips.iter().map(of).collect::<Vec<_>>(), [vec!["04"], vec!["05", "07"]]);
    }
}
