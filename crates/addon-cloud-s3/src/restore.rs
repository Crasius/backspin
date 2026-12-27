//! The clips that lie in the user's bucket and are missing from this PC's library: after Windows was
//! set up again, on a second PC, after the clips folder was lost. Each joins the library as a clip
//! that is only in the bucket, with its picture, title and tags; its video stays there and plays
//! from there.
//!
//! - **Only on the user's click**, on the page's "Where clips go" card once the connection test
//!   passed. It brings back every clip the library does not have, one the user deleted here while
//!   its copy stayed included.
//! - **What is there** is the listing of the target's folder ([`clips_of`]). The sidecar goes up
//!   last, so a video with one beside it is whole; anything else in the bucket is no clip.
//! - **What is missing** is a clip whose video no sidecar here names and whose id no clip here has.
//! - **How.** The sidecars and pictures of [`BATCH`] clips are read side by side
//!   (`bsp_addon_kit::restore`), newest clips first, on connections of its own. The app hears of
//!   each batch, so the library fills while it goes on. What was added stays when a call fails, and
//!   the next click goes on from there. It never waits for a game.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsp_addon_kit::restore::{in_lanes, stem_of};
use bsp_cloud::settings::CloudTarget;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::s3::list::Listed;
use bsp_cloud::target::{ByteRange, Problem, RemoteRef, Target as _};
use bsp_cloud::verify::bare_etag;
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, kept};
use bsp_model::clip::{ClipCopy, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_store::library::{self, add_remote};
use bsp_store::{AppPaths, settings_file};

/// Clips that are read before the app hears of them (our own).
const BATCH: usize = 64;
/// The longest sidecar or picture that is read (our own; both are far below it).
const SMALL_MOST: u64 = 1 << 20;

/// How it goes on.
#[derive(Debug)]
pub(crate) enum Step {
    /// So many of the missing clips were read; after a batch one of those added, for the app.
    Clips { done: usize, total: usize, added: Option<ClipId> },
    /// So many were added, and why it did not get to the end.
    Ended { added: usize, why: Option<Kept> },
}

/// One reading of the bucket (module doc).
pub(crate) struct Restore<'a> {
    pub(crate) paths: &'a AppPaths,
    pub(crate) config: &'a CloudTarget,
    pub(crate) target: &'a S3Target,
    pub(crate) stop: &'a StopSignal,
    pub(crate) now: WallTime,
}

/// A clip as it lies in the bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
struct BucketClip {
    video: Listed,
    sidecar: Listed,
    picture: Option<Listed>,
}

/// A clip whose sidecar was read.
struct Read<'a> {
    clip: &'a BucketClip,
    id: ClipId,
    json: Vec<u8>,
    copy: ClipCopy,
}

impl Restore<'_> {
    /// Adds what is missing and tells each step.
    pub(crate) fn run(&self, told: &(dyn Fn(Step) + Sync)) {
        let mut added = 0;
        let why = self.add(&mut added, told).err();
        told(Step::Ended { added, why });
    }

    fn add(&self, added: &mut usize, told: &(dyn Fn(Step) + Sync)) -> Result<(), Kept> {
        let clips = clips_of(self.target.objects().map_err(|error| error.what)?);
        let storage = settings_file::load(self.paths).settings.storage;
        let paths = self.paths.clone().with_storage(&storage);
        let scan = library::scan(&paths);
        let mut here = HashSet::new();
        let mut named = HashSet::new();
        for entry in scan.entries.iter().chain(&scan.remote_only) {
            here.insert(entry.id);
            named.extend(CloudCopy::on(&entry.sidecar, &self.config.id).map(|copy| copy.object));
        }
        let missing: Vec<BucketClip> =
            clips.into_iter().filter(|clip| !named.contains(&clip.video.object)).collect();
        let total = missing.len();
        let mut done = 0;
        for batch in missing.chunks(BATCH) {
            if self.stop.stopped() {
                return Ok(());
            }
            let count = AtomicUsize::new(done);
            // About a hundred times in all, however many there are.
            let tell = || {
                let done = count.fetch_add(1, Ordering::Relaxed);
                if done.is_multiple_of((total / 100).max(1)) {
                    told(Step::Clips { done, total, added: None });
                }
            };
            let (ids, failed) = self.batch(&paths, &mut here, (batch, &tell));
            *added += ids.len();
            done += batch.len();
            told(Step::Clips { done, total, added: ids.last().copied() });
            if let Some(why) = failed {
                return Err(why);
            }
        }
        Ok(())
    }

    /// Reads the clips of `batch` and puts those into the library whose id is not `here`: the ids
    /// it added, and why it cannot go on. `tell` is called before each clip that is added.
    fn batch(
        &self,
        paths: &AppPaths,
        here: &mut HashSet<ClipId>,
        (batch, tell): (&[BucketClip], &(dyn Fn() + Sync)),
    ) -> (Vec<ClipId>, Option<Kept>) {
        let mut failed = None;
        let mut wanted = Vec::new();
        for read in in_lanes(batch, |clip| self.sidecar(clip)) {
            match read {
                Ok(Some(read)) if here.insert(read.id) => wanted.push(read),
                Ok(_) => {}
                Err(why) => {
                    failed.get_or_insert(why);
                }
            }
        }
        let put = in_lanes(&wanted, |read| {
            tell();
            let picture = match &read.clip.picture {
                Some(picture) => self.small(picture)?,
                None => None,
            };
            let name = stem_of(&read.clip.video.object);
            add_remote(paths, &read.json, (name, picture.as_deref()), &read.copy)
                .map(|entry| entry.id)
                .map_err(|error| kept!("restore.not_written", error = error.to_string()))
        });
        let mut ids = Vec::with_capacity(put.len());
        for put in put {
            match put {
                Ok(id) => ids.push(id),
                Err(why) => {
                    failed.get_or_insert(why);
                }
            }
        }
        (ids, failed)
    }

    /// The sidecar of `clip`; `None` when it is not one of Backspin's.
    fn sidecar<'a>(&self, clip: &'a BucketClip) -> Result<Option<Read<'a>>, Kept> {
        let Some(json) = self.small(&clip.sidecar)? else { return Ok(None) };
        match serde_json::from_slice::<Sidecar>(&json) {
            Ok(sidecar) => {
                let copy = clip.copy(&self.config.id, &sidecar, self.now);
                let copy = copy.into_copy(&self.config.name);
                Ok(Some(Read { clip, id: sidecar.id, json, copy }))
            }
            Err(error) => {
                tracing::warn!("The sidecar of {} does not read: {error}", clip.video.object);
                Ok(None)
            }
        }
    }

    /// The bytes of a sidecar or a picture; `None` when it is gone or too long to be one.
    fn small(&self, listed: &Listed) -> Result<Option<Vec<u8>>, Kept> {
        let len = listed.size.as_bytes();
        let Some(len) = usize::try_from(len).ok().filter(|_| (1..=SMALL_MOST).contains(&len))
        else {
            return Ok(None);
        };
        let remote = RemoteRef { object: listed.object.clone(), etag: Some(listed.etag.clone()) };
        let mut bytes = vec![0; len];
        let range = ByteRange { start: 0, len: listed.size.as_bytes() };
        match self.target.read(&remote, range, &mut bytes) {
            Ok(read) if read == len => Ok(Some(bytes)),
            Ok(_) => Ok(None),
            // Deleted or replaced since the listing: that clip's alone.
            Err(error) if matches!(error.problem, Problem::Missing | Problem::Replaced) => Ok(None),
            Err(error) => Err(error.what),
        }
    }
}

impl BucketClip {
    /// The copy the library records. The sidecar went up after the target had taken the whole
    /// video, so the object stands for it. When the file was last written nobody noted; a video
    /// that is brought back gets the clip's time.
    fn copy(&self, target: &TargetId, sidecar: &Sidecar, now: WallTime) -> CloudCopy {
        CloudCopy {
            target: target.clone(),
            object: self.video.object.clone(),
            beside: BTreeMap::new(),
            size: self.video.size,
            file_modified: sidecar.created,
            etag: bare_etag(&self.video.etag),
            crc64nvme: None,
            uploaded: now,
            verified: true,
        }
    }
}

/// The clips among `objects`, the newest video first (module doc).
fn clips_of(objects: Vec<Listed>) -> Vec<BucketClip> {
    let mut beside: HashMap<String, Listed> = HashMap::new();
    let mut videos = Vec::new();
    for listed in objects {
        match listed.object.rsplit_once('.') {
            Some((stem, "mp4")) => videos.push((stem.to_owned(), listed)),
            Some((_, "json" | "jpg")) => {
                beside.insert(listed.object.clone(), listed);
            }
            _ => {}
        }
    }
    videos.sort_by(|(_, a), (_, b)| b.modified.cmp(&a.modified));
    videos
        .into_iter()
        .filter_map(|(stem, video)| {
            let sidecar = beside.remove(&format!("{stem}.json"))?;
            let picture = beside.remove(&format!("{stem}.jpg"));
            Some(BucketClip { video, sidecar, picture })
        })
        .collect()
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
