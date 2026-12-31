//! Clips on a NAS or another PC: the user says which folder and which clips, the app copies them,
//! checks each copy and plays it from there.

mod page;
mod place;

use backspin::prelude::*;
use backspin::storage::{Folder, Storage};
use kit_storage::Chosen;
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub struct NetworkShare {
    share: Saved<Share>,
    /// Which clips go, and what becomes of their videos here.
    chosen: Saved<Chosen>,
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

impl Share {
    fn is_set_up(&self) -> bool {
        !self.folder.is_empty()
    }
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
        if !share.is_set_up() {
            return None;
        }
        // A clip keeps this name of the place, so it is the folder and no word of a language.
        let name = share.folder.clone();
        let mut folder = Folder { path: share.folder, ..Folder::default() };
        if share.signs_in {
            folder.user = share.user;
            folder.password = settings::<Prefs>().password.name();
        }
        let rules = self.chosen.get().rules;
        Some(Storage { rules, ..Storage::new(name, folder) })
    }
}

backspin::export!(NetworkShare);
