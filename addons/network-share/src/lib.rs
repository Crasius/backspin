//! Clips on a NAS or another PC: the user says which folder and which clips, the app copies them,
//! checks each copy and plays it from there.

mod page;

use backspin::prelude::*;
use backspin::storage::{Folder, Storage};
use kit_storage::{Page, Place, Words};
use serde::{Deserialize, Serialize};

use page::Form;

#[derive(Default)]
pub struct NetworkShare {
    share: Saved<Share>,
    page: Page,
    /// What the user types; none while the page shows what is saved.
    form: State<Option<Form>>,
    /// "Save and test" was clicked and the test has not ended.
    is_saving: State<bool>,
}

/// The folder as the user set it up.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Share {
    /// `\\server\share\folder` or a drive's folder; empty while none is set up.
    folder: String,
    /// Windows reaches it with the user's name and password, not with its own sign-in.
    signs_in: bool,
    user: String,
}

#[derive(Settings)]
struct Prefs {
    #[setting(hidden)]
    password: Secret,
}

impl Addon for NetworkShare {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.settings_page(t!("page.title"), Self::page)
            .icon(Icon::HARD_DRIVES)
            .group(group::UPLOADS);
        app.storage(t!("addon.name"), Self::storage).icon(Icon::HARD_DRIVES);
        app.may(Permission::Storage, t!("may.clips"));
        app.may(Permission::SendClips, t!("may.clips"));
        app.rule(Matter::Network, t!("may.network"));
        app.rule(Matter::Clips, t!("may.clips"));
        app.rule(Matter::RemoveVideos, t!("may.remove_videos"));
        app.rule(Matter::Credentials, t!("may.credentials"));
        app.rule(Matter::Background, t!("may.background"));
    }
}

impl NetworkShare {
    fn storage(&self) -> Option<Storage> {
        let share = self.share.get();
        if share.folder.is_empty() {
            return None;
        }
        // A clip keeps this name of the place, so it is the folder and no word of a language.
        let name = share.folder.clone();
        let mut folder = Folder { path: share.folder, ..Folder::default() };
        if share.signs_in {
            let password = settings::<Prefs>().password.name();
            (folder.user, folder.password) = (share.user, password);
        }
        let rules = self.page.chosen.get().rules;
        Some(Storage { rules, ..Storage::new(name, folder) })
    }
}

impl Place for NetworkShare {
    fn page(&self) -> &Page {
        &self.page
    }

    fn words() -> Words {
        Words {
            uploads: t!("uploads.title"),
            switch: t!("uploads.switch"),
            stored: t!("uploads.stored"),
            no_place: t!("uploads.no_place"),
            is_copy: true,
            what: t!("rules.what"),
            age: t!("rules.age"),
            after: t!("rules.after"),
            kept: t!("rules.kept"),
            remove_explained: t!("rules.remove_explained"),
            question: t!("rules.question"),
            confirm: t!("rules.confirm"),
            ..Words::default()
        }
    }
}

backspin::export!(NetworkShare);
