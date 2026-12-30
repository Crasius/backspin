//! Clips in a bucket of the user's own, at any S3-compatible service: the user says which bucket
//! and which clips, the app uploads them, checks each copy and plays it from there.

mod bucket;
mod page;

use backspin::prelude::*;
use backspin::storage::{Line, Storage};
use kit_storage::{Page, Place, Words};

use bucket::Bucket;
use page::Form;

#[derive(Default)]
pub struct S3Storage {
    bucket: Saved<Bucket>,
    page: Page,
    /// What the user types; none while the page shows what is saved.
    form: State<Option<Form>>,
    /// "Save and test" was clicked and the test has not ended.
    is_saving: State<bool>,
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
        let chosen = self.page.chosen.get();
        Some(Storage {
            rules: chosen.rules,
            line: Some(chosen.line),
            cache: bucket.cache,
            ..Storage::new(bucket.title(), target)
        })
    }
}

impl Place for S3Storage {
    fn page(&self) -> &Page {
        &self.page
    }

    fn words() -> Words {
        Words {
            uploads: t!("uploads.title"),
            switch: t!("uploads.switch"),
            stored: t!("uploads.stored"),
            no_place: t!("uploads.no_place"),
            is_copy: false,
            what: t!("rules.what"),
            age: t!("rules.age"),
            after: t!("rules.after"),
            kept: t!("rules.kept"),
            remove_explained: t!("rules.remove_explained"),
            question: t!("rules.question"),
            confirm: t!("rules.confirm"),
            tested: t!("speed.line", free = Line::FREE),
            typed: t!("speed.typed", free = Line::FREE),
            to: t!("speed.to"),
            at: t!("speed.at"),
        }
    }
}

backspin::export!(S3Storage);
