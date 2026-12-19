//! What the add-on does with one clip the app names: play it from the bucket (`stream`) and the
//! user's actions on its copy (`actions`). Both run on threads of their own, started by the
//! front (`crate::front`), never on the control thread or the pipe's dispatch thread.
//!
//! [`Site`] is what they share: the folders, the keys, the block cache and the facts the control
//! thread keeps (`crate::front::Facts`). Each call reads the add-on's settings file again, so a
//! target the user just saved is the one used, and finds the clip by its id
//! (`bsp_addon_kit::library::entries`): from the video paths of the control thread's last
//! library read, read fresh from the disk without a scan, also a clip whose video went and that
//! lives on as its sidecar and its copy; else, for a clip that read did not list, by a scan of
//! the library. A menu's ask names every selected clip at once (`crate::front`): a known clip
//! never costs a scan, and the unknown ones of an ask cost one together.

pub(crate) mod actions;
pub(crate) mod stream;

use std::sync::{Arc, OnceLock};

use bsp_addon_kit::library;
use bsp_cloud::settings::CloudSettings;
use bsp_cloud::source::Cache;
use bsp_cloud::target::Target;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::{CloudCopy, KeyStore, TargetId, files};
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;

use crate::front::Facts;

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
    pub(crate) fn settings(&self) -> CloudSettings {
        files::load_settings(&self.paths).settings
    }

    /// The block cache under `settings`' budget; the first call reads its folder.
    pub(crate) fn cache(&self, settings: &CloudSettings) -> &Arc<Cache> {
        let budget = settings.playback.cache_budget;
        let cache = self.cache.get_or_init(|| {
            let (dir, clock) = (files::cache_dir(&self.paths), Arc::clone(&self.clock));
            Cache::open_lingering(dir, budget, clock, bsp_cloud::source::cache::LINGER)
        });
        cache.set_budget(budget);
        cache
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

    /// The copy of `entry` an action works on: a verified one on a target of `settings`, else
    /// any on one.
    pub(crate) fn copy_of(settings: &CloudSettings, entry: &ClipEntry) -> Option<CloudCopy> {
        let mut configured =
            CloudCopy::all(&entry.sidecar).filter(|copy| settings.target(&copy.target).is_some());
        let first = configured.next()?;
        if first.verified {
            Some(first)
        } else {
            configured.find(|copy| copy.verified).or(Some(first))
        }
    }

    /// The target `id` of `settings` with its keys from the Credential Manager; building it
    /// sends nothing. The failure is the sentence for the user.
    pub(crate) fn target(
        &self,
        settings: &CloudSettings,
        id: &TargetId,
    ) -> Result<Arc<dyn Target>, String> {
        let config = settings.target(id).ok_or_else(|| {
            "The clip's cloud storage is not in the settings any more.".to_owned()
        })?;
        let name = &config.name;
        let keys = self
            .keys
            .load(&config.id)
            .map_err(|error| format!("Windows did not return the keys of {name}: {error}."))?
            .ok_or_else(|| {
                format!("The keys of {name} are missing. Enter them in the settings.")
            })?;
        let line = S3Target::of(config, &keys)
            .map_err(|error| format!("{name} cannot be used as it is set up: {error}."))?;
        Ok(Arc::new(line))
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

    /// Regression (found by the app's end-to-end check): a clip whose video left this PC lives on
    /// as a sidecar with its copy, and the add-on still finds it, so it plays from the bucket and
    /// can be brought back.
    #[test]
    fn a_clip_only_on_its_copy_is_found_by_its_sidecar() {
        let dir = std::env::temp_dir().join(format!("bsp-s3-site-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let video = paths.clips_dir().join("clip.mp4");
        std::fs::write(&video, b"video").unwrap();
        let sidecar: bsp_model::clip::Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .unwrap();
        let entry = library::write_new(&sidecar, &video).unwrap();
        let copies = vec![ClipCopy {
            addon: AddonId::cloud_s3(),
            label: "Test".to_owned(),
            target: "main".to_owned(),
            size: entry.size,
            file_modified: entry.modified,
            recorded: QpcClock.wall_now(),
            stands_for_video: true,
            plays: true,
            detail: serde_json::Value::Null,
        }];
        library::update_sidecar(&entry, |kept| kept.copies = copies).unwrap();
        std::fs::remove_file(&video).unwrap();
        let site = Site::new(
            paths,
            Arc::new(QpcClock),
            bsp_cloud::KeyStore::for_tests("BackspinTest/site"),
            Arc::new(Facts::default()),
        );
        let found = site.entry(&entry.id.to_string()).expect("found by its sidecar");
        assert_eq!((found.id, found.sidecar.copies.len()), (entry.id, 1));
        let _cleaned = std::fs::remove_dir_all(&dir);
    }

    /// Regression (Bring back came late or never on a selection of clips in the cloud): a clip only
    /// on its copy that the control thread's last read listed is read from its sidecar alone,
    /// without a scan of the library. The clip lies outside every folder a scan reads, so only the
    /// known path finds it.
    #[test]
    fn a_known_clip_only_on_its_copy_is_read_without_a_scan() {
        let dir = std::env::temp_dir().join(format!("bsp-s3-known-{}", std::process::id()));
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
            addon: AddonId::cloud_s3(),
            label: "Test".to_owned(),
            target: "main".to_owned(),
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
        let keys = bsp_cloud::KeyStore::for_tests("BackspinTest/site-known");
        let site = Site::new(paths, Arc::new(QpcClock), keys, facts);
        let found = site.entry(&entry.id.to_string()).expect("read by its known path");
        assert_eq!((found.id, found.video_path), (entry.id, video), "where its video was");
        assert_eq!((found.size, found.modified), (entry.size, entry.modified), "the copy's");
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
