//! What the storage does with one clip the app names: play it from the place (`stream`) and the
//! user's actions on its copy (`actions`). Both run on threads of their own, started by the front
//! (`super::front`), never on the control thread or the pipe's dispatch thread.
//!
//! [`Site`] is what they share: the folders, the place, the cache of clips that play and the facts the control
//! thread keeps (`super::front::Facts`). Each call asks the place anew, so a setting the user just
//! saved is the one used, and finds the clip by its id (`crate::library::entries`): from the video paths of the control thread's last
//! library read, read fresh from the disk without a scan, also a clip whose video went and that
//! lives on as its sidecar and its copy; else, for a clip that read did not list, by a scan of
//! the library. A menu's ask names every selected clip at once (`super::front`): a known clip
//! never costs a scan, and the unknown ones of an ask cost one together.

pub(super) mod actions;
pub(super) mod stream;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::source::Cache;
use bsp_cloud::target::Target;
use bsp_cloud::transfer::{
    Bringing, CONNECTIONS, Downloaded, Lanes, PART_SIZE, Transfer, TransferError, forget_download,
};
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_i18n::Kept;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;

use super::front::Facts;
use super::{Files, Kind, Place};
use crate::library;
use crate::uploads::count::Count;

/// What the clip's threads share (module doc).
pub struct Site {
    pub(crate) paths: AppPaths,
    pub(crate) library: Arc<Catalogue>,
    pub(crate) clock: Arc<dyn Clock>,
    /// How the waits of the clip's threads follow `clock`.
    pub(crate) timing: Timing,
    pub(crate) place: Arc<dyn Place>,
    pub(crate) facts: Arc<Facts>,
    files: Files,
    cache: OnceLock<Arc<Cache>>,
    /// The connections the next video comes back over (`crate::uploads::count`).
    brings: AtomicUsize,
}

impl Site {
    pub(crate) fn new(
        (paths, library): (AppPaths, Arc<Catalogue>),
        (clock, timing): (Arc<dyn Clock>, Timing),
        place: Arc<dyn Place>,
        facts: Arc<Facts>,
    ) -> Self {
        let files = Files::new(&paths, &place.addon());
        let (cache, brings) = (OnceLock::new(), AtomicUsize::new(CONNECTIONS));
        Self { paths, library, clock, timing, place, facts, files, cache, brings }
    }

    /// The cache, under the place's budget; the first call reads its folder.
    pub(crate) fn cache(&self) -> &Arc<Cache> {
        let budget = self.place.playback().cache_budget;
        let cache = self.cache.get_or_init(|| Cache::open(self.files.cache_dir(), budget));
        cache.set_budget(budget);
        cache
    }

    /// Where the Bring back of `clip` keeps what it has.
    pub(crate) fn download_file(&self, clip: ClipId) -> PathBuf {
        self.files.download_file(clip)
    }

    /// Removes what a Bring back of `clip` has so far.
    pub(crate) fn forget_download(&self, clip: &str) {
        if let Ok(clip) = clip.parse() {
            forget_download(&self.files.download_file(clip));
        }
    }

    /// Downloads a video from `line`, over as many connections as that carries unless it is a folder's
    /// (`crate::uploads::count`); `told` hears the bytes done of the copy's size.
    pub(super) fn downloads(
        &self,
        line: &dyn Target,
        bringing: Bringing<'_>,
        (stop, told): (&StopSignal, &dyn Fn(u64, u64)),
    ) -> Result<Downloaded, TransferError> {
        let (pace, progress) = (Pace::new(self.clock.as_ref(), stop), Progress::new());
        let is_folder = self.place.words().kind() == Kind::Folder;
        let count = RefCell::new(Count::of_clips(self.brings.load(Ordering::Relaxed)));
        let (lanes, facts) = (Lanes::new(count.borrow().now()), Arc::clone(&self.facts));
        // Beside a game all of its threads run on the recorder's processors.
        let lanes = Arc::new(lanes.entering(move || facts.threads.place_current()));
        let transfer = Transfer::new(line, &pace, &progress).sharing(Arc::clone(&lanes), false);
        let began = self.clock.now();
        let came = transfer.download(bringing, &|done, size| {
            if !is_folder {
                count.borrow_mut().follow(&lanes, self.clock.now(), (done, PART_SIZE));
            }
            told(done, size);
        })?;
        let mut count = count.into_inner();
        // What this PC had of it did not come over the line.
        if !is_folder && bringing.held.is_none() {
            count.went(progress.sent(), self.clock.now().since(began), PART_SIZE);
        }
        self.brings.store(count.now(), Ordering::Relaxed);
        Ok(came)
    }

    /// The clip `clip` as its sidecar says now (module doc), or why not in the user's words.
    pub(crate) fn entry(&self, clip: &str) -> Result<ClipEntry, Kept> {
        library::entry(&self.library, |id| self.facts.video_path(id), clip)
    }

    /// The clips `clips` as [`Self::entry`] finds each, in the order named, with one scan of
    /// the library at most for them all (module doc).
    pub(crate) fn entries<'a>(
        &self,
        clips: impl IntoIterator<Item = &'a str>,
    ) -> Vec<Result<ClipEntry, Kept>> {
        library::entries(&self.library, |id| self.facts.video_path(id), clips)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bsp_cloud::wait::Timing;
    use bsp_model::addon::AddonId;
    use bsp_model::clip::ClipCopy;
    use bsp_model::scratch::Folder;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};
    use bsp_store::AppPaths;
    use bsp_store::library;
    use bsp_store::library::catalogue::Catalogue;

    use super::Site;
    use crate::copies::front::Facts;
    use crate::copies::test_support::{SHELF, Shelf};

    /// Regression (Bring back came late or never on a selection of clips on a copy): a clip only on
    /// its copy that the control thread's last read listed is read from its sidecar alone, without
    /// a scan of the library. The clip lies outside every folder a scan reads, so only the known
    /// path finds it.
    #[test]
    fn a_known_clip_only_on_its_copy_is_read_without_a_scan() {
        let dir = Folder::new("bsp-copies-known");
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let library = Catalogue::of(&paths);
        let elsewhere = dir.join("not-scanned");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let video = elsewhere.join("clip.mp4");
        std::fs::write(&video, b"video").unwrap();
        let mut sidecar: bsp_model::clip::Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"7","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .unwrap();
        // An id of this process: the clip's lock is named by it and shared by the whole session.
        sidecar.id = bsp_model::ids::ClipId::from_u128(u128::from(std::process::id()) << 64);
        let entry = library::write_new(&library, &sidecar, &video).unwrap();
        let copy = ClipCopy {
            addon: AddonId::new(SHELF).unwrap(),
            label: "Shelf".to_owned(),
            target: SHELF.to_owned(),
            size: entry.size,
            file_modified: entry.modified,
            recorded: WallTime::from_unix_millis(1),
            stands_for_video: true,
            plays: true,
            detail: serde_json::Value::Null,
        };
        library::update_sidecar(&library, &entry, |kept| kept.copies = vec![copy]).unwrap();
        std::fs::remove_file(&video).unwrap();
        let facts = Arc::new(Facts::default());
        // The app says where a clip lies that no read of the library listed yet.
        let id = entry.id.to_string();
        facts.learn(Some(&id), Some(video.to_string_lossy().into_owned()));
        let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1));
        let site =
            Site::new((paths, library), (Arc::new(clock), Timing::real()), Arc::new(Shelf), facts);
        let found = site.entry(&entry.id.to_string()).expect("read by its known path");
        assert_eq!((found.id, found.video_path), (entry.id, video), "where its video was");
        assert_eq!((found.size, found.modified), (entry.size, entry.modified), "the copy's");
    }
}
