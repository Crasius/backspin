//! Clips in a bucket of the user's own, at any S3-compatible service: the user says which bucket
//! and which clips, the app uploads them, checks each copy and plays it from there.

mod bucket;
mod page;
mod place;

use backspin::prelude::*;
use backspin::storage::Storage;
use kit_storage::Chosen;

use bucket::Bucket;

#[derive(Default)]
pub struct S3Storage {
    bucket: Saved<Bucket>,
    /// Which clips go, when and how fast.
    chosen: Saved<Chosen>,
}

#[derive(Settings)]
struct Prefs {
    #[setting(hidden)]
    key_id: Secret,
    #[setting(hidden)]
    key: Secret,
}

impl Prefs {
    fn are_keys_stored(&self) -> bool {
        self.key_id.is_set() && self.key.is_set()
    }
}

impl Addon for S3Storage {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.settings_page(t!("page.title"), Self::page).icon(Icon::CLOUD).group(group::UPLOADS);
        app.storage(t!("addon.name"), Self::storage).icon(Icon::CLOUD);
        app.may(Permission::Storage, t!("may.clips"));
        app.may(Permission::SendClips, t!("may.clips"));
        app.rule(Matter::Network, t!("may.network"));
        app.rule(Matter::Clips, t!("may.clips"));
        app.rule(Matter::RemoveVideos, t!("may.remove_videos"));
        app.rule(Matter::Credentials, t!("may.credentials"));
        app.rule(Matter::Background, t!("may.background"));
    }
}

impl S3Storage {
    fn storage(&self) -> Option<Storage> {
        let bucket = self.bucket.get();
        if !bucket.is_set_up() {
            return None;
        }
        let prefs = settings::<Prefs>();
        let target = bucket.target(&prefs.key_id, &prefs.key);
        let chosen = self.chosen.get();
        Some(Storage {
            rules: chosen.rules,
            line: Some(chosen.line),
            cache: bucket.cache,
            ..Storage::new(bucket.title(), target)
        })
    }
}

backspin::export!(S3Storage);
