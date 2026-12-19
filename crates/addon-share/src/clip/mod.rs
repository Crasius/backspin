//! What the add-on does with one clip the app names: play it from the share (`stream`) and the
//! user's actions on its copy (`actions`), as the S3 add-on's (`addon_cloud_s3`'s `clip`).
//! Both run on threads of their own, started by the front (`crate::front`), never on the
//! control thread or the pipe's dispatch thread.
//!
//! [`Site`] is what they share: the folders, the key store, the block cache and the facts the
//! control thread keeps (`crate::front::Facts`). Each call reads the add-on's settings file
//! again, so a folder the user just saved is the one used, and finds the clip by its id
//! (`bsp_addon_kit::library::entries`): from the video paths of the control thread's last
//! library read, read fresh from the disk without a scan, also a clip whose video went and that
//! lives on as its sidecar and its copy; else, for a clip that read did not list, by a scan of
//! the library. A menu's ask names every selected clip at once (`crate::front`): a known clip
//! never costs a scan, and the unknown ones of an ask cost one together.

pub(crate) mod actions;
pub(crate) mod stream;

use std::sync::{Arc, OnceLock};

use bsp_addon_kit::library;
use bsp_cloud::settings::CloudPlayback;
use bsp_cloud::source::Cache;
use bsp_cloud::target::Target;
use bsp_cloud::{CloudCopy, KeyStore};
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;

use crate::control::place;
use crate::front::Facts;
use crate::settings::{self, SHARE, SharePlace, ShareSettings};

/// What the clip's threads share (module doc).
pub(crate) struct Site {
    pub(crate) paths: AppPaths,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) keys: KeyStore,
    pub(crate) facts: Arc<Facts>,
    cache: OnceLock<Arc<Cache>>,
}

impl Site {
    pub(crate) fn new(
        paths: AppPaths,
        clock: Arc<dyn Clock>,
        keys: KeyStore,
        facts: Arc<Facts>,
    ) -> Self {
        Self { paths, clock, keys, facts, cache: OnceLock::new() }
    }

    /// The add-on's settings as the file holds them now.
    pub(crate) fn settings(&self) -> ShareSettings {
        settings::load(&self.paths).settings
    }

    /// The block cache, under the S3 add-on's default budget (our own: the share is on the
    /// local network, so few blocks are worth keeping); the first call reads its folder.
    pub(crate) fn cache(&self) -> &Arc<Cache> {
        self.cache.get_or_init(|| {
            let (dir, clock) = (settings::cache_dir(&self.paths), Arc::clone(&self.clock));
            let budget = CloudPlayback::default().cache_budget;
            Cache::open_lingering(dir, budget, clock, bsp_cloud::source::cache::LINGER)
        })
    }

    /// The clip `clip` as its sidecar says now (module doc), or why not in the user's words.
    pub(crate) fn entry(&self, clip: &str) -> Result<ClipEntry, String> {
        library::entry(&self.paths, |id| self.facts.video_path(id), clip)
    }

    /// The clips `clips` as [`Self::entry`] finds each, in the order named, with one scan of
    /// the library at most for them all (module doc).
    pub(crate) fn entries<'a>(
        &self,
        clips: impl IntoIterator<Item = &'a str>,
    ) -> Vec<Result<ClipEntry, String>> {
        library::entries(&self.paths, |id| self.facts.video_path(id), clips)
    }

    /// The share's copy of `entry`, when it has one.
    pub(crate) fn copy_of(entry: &ClipEntry) -> Option<CloudCopy> {
        CloudCopy::on_addon(&entry.sidecar, SHARE, &settings::place_id())
    }

    /// The share as `settings` name it, with its login from the Credential Manager; building
    /// it touches nothing. The failure is the sentence for the user.
    pub(crate) fn target(&self, settings: &ShareSettings) -> Result<Arc<dyn Target>, String> {
        let place: &SharePlace = settings
            .place
            .as_ref()
            .ok_or_else(|| "The network share is not in the settings any more.".to_owned())?;
        Ok(Arc::new(place::target(place, &self.keys)?))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bsp_model::addon::AddonId;
    use bsp_model::clip::ClipCopy;
    use bsp_model::time::{Clock as _, QpcClock};
    use bsp_store::AppPaths;
    use bsp_store::library;

    use super::Site;
    use crate::front::Facts;
    use crate::settings::{PLACE_ID, SHARE};

    /// Regression (Bring back came late or never on a selection of clips on a copy): a clip only on
    /// its copy that the control thread's last read listed is read from its sidecar alone, without
    /// a scan of the library. The clip lies outside every folder a scan reads, so only the known
    /// path finds it.
    #[test]
    fn a_known_clip_only_on_its_copy_is_read_without_a_scan() {
        let dir = std::env::temp_dir().join(format!("bsp-share-known-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let elsewhere = dir.join("not-scanned");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let video = elsewhere.join("clip.mp4");
        std::fs::write(&video, b"video").unwrap();
        let sidecar: bsp_model::clip::Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"7","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .unwrap();
        let entry = library::write_new(&sidecar, &video).unwrap();
        let copy = ClipCopy {
            addon: AddonId::new(SHARE).unwrap(),
            label: "Share".to_owned(),
            target: PLACE_ID.to_owned(),
            size: entry.size,
            file_modified: entry.modified,
            recorded: QpcClock.wall_now(),
            stands_for_video: true,
            plays: true,
            detail: serde_json::Value::Null,
        };
        library::update_sidecar(&entry, |kept| kept.copies = vec![copy]).unwrap();
        std::fs::remove_file(&video).unwrap();
        let facts = Arc::new(Facts::default());
        facts.set_clips([(entry.id, video.clone())].into());
        let keys = bsp_cloud::KeyStore::for_tests("BackspinTest/share-site-known");
        let site = Site::new(paths, Arc::new(QpcClock), keys, facts);
        let found = site.entry(&entry.id.to_string()).expect("read by its known path");
        assert_eq!((found.id, found.video_path), (entry.id, video), "where its video was");
        assert_eq!((found.size, found.modified), (entry.size, entry.modified), "the copy's");
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
