//! The storages the user switches off ([`Leaving`]), and the clips whose only copy lies at one
//! ([`only_there`]). They play no more without its add-on, so the window asks before it goes. The clips
//! are read as the app reads its library (`bsp_store::library`), and none is changed.

use std::collections::{BTreeMap, VecDeque};
use std::fs;

use bsp_model::settings::StorageSettings;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::scan;
use bsp_store::library::view::storage_by_target;
use bsp_store::packages::with_name_in_sidecars;
use serde_json::Value;

/// The storages that went off, by their ids.
#[derive(Default)]
pub(super) struct Leaving {
    /// What [`only_there`] said, once it did.
    only_there: Option<BTreeMap<String, u32>>,
    /// Those the user was not asked about yet.
    asking: VecDeque<String>,
    /// Whether the first question stood in the pass before.
    stood: bool,
}

impl Leaving {
    pub(super) fn counted(&mut self, only_there: BTreeMap<String, u32>) {
        self.only_there = Some(only_there);
    }

    /// The storage `id` goes, or stays after all.
    pub(super) fn goes(&mut self, id: &str, goes: bool) {
        self.asking.retain(|own| own != id);
        if goes {
            self.asking.push_back(id.to_owned());
        }
    }

    /// Whether one went off and nobody knows yet what that means.
    pub(super) fn is_counting(&self) -> bool {
        self.only_there.is_none() && !self.asking.is_empty()
    }

    /// The one to ask about, how many clips are only there, and whether the question is new.
    pub(super) fn question(&mut self) -> Option<(&str, u32, bool)> {
        let counts = self.only_there.as_ref()?;
        self.asking.retain(|id| counts.get(id).is_some_and(|count| *count > 0));
        let id = self.asking.front()?;
        let is_new = !std::mem::replace(&mut self.stood, true);
        Some((id, *counts.get(id)?, is_new))
    }

    /// The question has its answer; which one it was about.
    pub(super) fn answered(&mut self) -> Option<String> {
        self.stood = false;
        self.asking.pop_front()
    }

    #[cfg(test)]
    pub(super) fn count_anew(&mut self) {
        self.only_there = None;
    }
}

/// By the id of its add-on how many clips are only at a storage.
pub fn only_there(paths: AppPaths) -> BTreeMap<String, u32> {
    // The file is the app's (`crate::language`).
    let settings: Option<Value> =
        fs::read(paths.settings_file()).ok().and_then(|own| serde_json::from_slice(&own).ok());
    let storage: StorageSettings = settings
        .and_then(|settings| serde_json::from_value(settings.get("storage")?.clone()).ok())
        .unwrap_or_default();
    let library = scan(&Catalogue::of(&paths.with_storage(&storage)));
    let mut all = BTreeMap::new();
    for place in storage_by_target(&library.remote_only, |_| false) {
        let addon = with_name_in_sidecars(place.addon.as_str()).to_owned();
        *all.entry(addon).or_default() += place.only_there.count;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use serde_json::json;

    /// The clips lie where the user moved them, and their files call the first storages by their names
    /// of before Backspin 2. A wrong count is no question.
    #[test]
    fn clips_that_are_only_at_a_storage_count_in_the_users_own_folder() {
        let dir = TestDir::new("copies");
        let own = |name: &str| dir.path().join(name);
        let paths = AppPaths::new(own("config"), own("local"), own("clips"));
        assert_eq!(only_there(paths.clone()), BTreeMap::new(), "there is no library yet");

        let clips = own("moved").join("cs2");
        for folder in [&own("config"), &clips] {
            fs::create_dir_all(folder).unwrap();
        }
        let settings = json!({ "storage": { "clips_folder": own("moved") } });
        fs::write(paths.settings_file(), settings.to_string()).unwrap();
        let put = |number: u32, addon: &str, has_video: bool| {
            let mut clip: Value =
                serde_json::from_str(include_str!("../../../bsp-host/tests/clip.json")).unwrap();
            clip["id"] = json!(format!("{number:032x}"));
            clip["copies"] = json!([{
                "addon": addon, "label": "Mine", "target": "one", "size": 7, "file_modified": 1,
                "recorded": 1, "stands_for_video": true, "plays": true
            }]);
            fs::write(clips.join(format!("{number}.json")), clip.to_string()).unwrap();
            if has_video {
                fs::write(clips.join(format!("{number}.mp4")), [7; 7]).unwrap();
            }
        };
        put(1, "share", false);
        put(2, "share", false);
        put(3, "share", true);
        put(4, "cloud-s3", false);
        let counts = [("network-share".to_owned(), 2), ("s3-storage".to_owned(), 1)];
        assert_eq!(only_there(paths), counts.into());
    }
}
