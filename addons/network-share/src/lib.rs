//! Clips on a NAS or another PC: the user says which folder and which clips, the app copies them,
//! checks each copy and plays it from there.

use backspin::prelude::*;
use backspin::storage::{Folder, Rules, Storage};

#[derive(Default)]
struct NetworkShare;

#[derive(Settings)]
struct Prefs {
    #[setting(placeholder = r"\\nas\clips", group = "place")]
    folder: String,
    #[setting(group = "place")]
    signs_in: bool,
    #[setting(placeholder = r"nas\clips", group = "place", needs = "signs_in")]
    user: String,
    #[setting(group = "place", needs = "signs_in")]
    password: Secret,

    #[setting(range = 0..=3650, default = 30, group = "clips")]
    after_days: u32,
    #[setting(default = true, group = "clips")]
    auto_clips: bool,
    #[setting(default = true, group = "clips")]
    own_clips: bool,
    #[setting(group = "clips")]
    recordings: bool,
    #[setting(group = "clips")]
    frees_space: bool,
}

impl Addon for NetworkShare {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.settings_page(t!("page.title"), Self::page);
        app.storage(t!("addon.name"), Self::storage).icon(Icon::HARD_DRIVES);
        app.may(Permission::Storage, t!("may.storage"));
        app.may(Permission::SendClips, t!("may.send_clips"));
    }
}

impl NetworkShare {
    fn storage(&self) -> Option<Storage> {
        let prefs = settings::<Prefs>();
        if prefs.folder.is_empty() {
            return None;
        }
        // A clip keeps this name of the place, so it is the folder and no word of a language.
        let name = prefs.folder.trim().to_owned();
        let mut folder = Folder { path: prefs.folder, ..Folder::default() };
        if prefs.signs_in {
            (folder.user, folder.password) = (prefs.user, prefs.password.name());
        }
        let rules = Rules {
            after_days: prefs.after_days,
            auto_clips: prefs.auto_clips,
            own_clips: prefs.own_clips,
            recordings: prefs.recordings,
            frees_space: prefs.frees_space,
        };
        Some(Storage { rules, ..Storage::new(name, folder) })
    }

    fn page(&self) -> View {
        if settings::<Prefs>().folder.is_empty() {
            return empty(Icon::HARD_DRIVES, t!("empty.title"), t!("empty.how"));
        }
        kit_storage::status::<Self>(t!("page.way"), false)
    }
}

backspin::export!(NetworkShare);

#[cfg(test)]
mod tests {
    use backspin::contract::place::{Place, Subject};
    use backspin::contract::storage::Target;
    use backspin::storage::{Check, Doing, StorageState};
    use backspin::test::TestApp;

    use super::*;

    fn picked() -> Prefs {
        Prefs { folder: r"\\nas\clips".into(), ..Prefs::default() }
    }

    #[test]
    fn the_folder_and_the_rules_are_what_the_user_set() {
        let mut app = TestApp::<NetworkShare>::new();
        assert_eq!(app.storage(), None, "nothing goes anywhere before there is a folder");

        let set = || Prefs { user: "ada".into(), after_days: 7, frees_space: true, ..picked() };
        app.settings(&set());
        let own = app.storage().unwrap();
        assert_eq!((own.rules.after_days, own.rules.frees_space), (7, true));
        assert_eq!(own.line, None, "a place at home has no line");
        let nobody = Folder { path: r"\\nas\clips".into(), ..Folder::default() };
        assert_eq!(own.target, Target::Folder(nobody));

        app.settings(&Prefs { signs_in: true, ..set() });
        let Target::Folder(folder) = app.storage().unwrap().target else { panic!() };
        // The password's name, never the password.
        assert_eq!((folder.user.as_str(), folder.password.as_str()), ("ada", "password"));
    }

    #[test]
    fn the_page_says_why_nothing_goes() {
        let mut app = TestApp::<NetworkShare>::new();
        app.settings(&picked());
        app.storage_does(StorageState {
            doing: Doing::NotReady,
            check: Check::Failed("The folder is read-only".into()),
            ..StorageState::default()
        });
        let page = app.place(&Place::Settings, Subject::None);
        assert!(page.sees("Not ready") && page.sees("The folder is read-only"));
    }
}
