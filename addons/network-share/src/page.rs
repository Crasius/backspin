//! The page: what the copies do and where clips go at the left, the rules at the right, once a
//! folder is set up.
//!
//! **Where clips go** ([`NetworkShare::place`]): the folder, how Windows reaches it, a user name and
//! password when the user gives one, and "Save and test" with the outcome under it. The form keeps
//! what the user types until they save or leave the page. The password field starts empty every
//! time and says whether one is stored; a save keeps a password only when the user typed one.

use backspin::prelude::*;
use backspin::storage::{self, Check, StorageState};
use backspin::words::decimal;
use kit_storage::{COLUMN_MIN, rules, uploads};

use crate::{NetworkShare, Prefs, Share};

/// The two ways Windows reaches the folder, by their place in the list.
const WITH_WINDOWS: usize = 0;
const WITH_LOGIN: usize = 1;

/// What the user types.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    typed_share: Share,
    /// Something stands in the password's field.
    has_password: bool,
}

impl Form {
    fn of(saved: &Share) -> Self {
        Self { typed_share: saved.clone(), has_password: false }
    }

    /// The folder as the form has it.
    fn tidy_share(&self) -> Share {
        Share {
            folder: self.typed_share.folder.trim().to_owned(),
            signs_in: self.typed_share.signs_in,
            user: self.typed_share.user.trim().to_owned(),
        }
    }

    /// Whether the form holds what is saved: a test of the saved folder answers it.
    fn is_saved(&self, saved: &Share, is_password_stored: bool) -> bool {
        let typed = self.tidy_share();
        let is_same_folder = typed.folder == saved.folder && typed.signs_in == saved.signs_in;
        let is_same_login = !typed.signs_in || (is_password_stored && typed.user == saved.user);
        !saved.folder.is_empty() && is_same_folder && is_same_login && !self.has_password
    }

    /// Why the form cannot be saved yet, in words; `None` when it can.
    /// `is_password_stored` says that a password is there for the saved user.
    fn what_is_missing(&self, saved: &Share, is_password_stored: bool) -> Option<&'static str> {
        let typed = self.tidy_share();
        let has_password = self.has_password || (is_password_stored && typed.user == saved.user);
        if typed.folder.is_empty() {
            Some(t!("missing.folder"))
        } else if !is_folder(&typed.folder) {
            Some(t!("missing.no_path"))
        } else if typed.signs_in && typed.user.is_empty() {
            Some(t!("missing.user"))
        } else if typed.signs_in && !has_password {
            Some(t!("missing.password"))
        } else {
            None
        }
    }
}

impl NetworkShare {
    pub(crate) fn page(&self) -> View {
        let storage_state = storage::state();
        let left = column((uploads::card(self, &storage_state, None), self.place(&storage_state)));
        let is_set_up = self.share.read(|share| !share.folder.is_empty());
        let right = is_set_up.then(|| column(rules::cards(self, true)));
        columns(COLUMN_MIN, left, right).on_arrive(Self::arrived)
    }

    /// "Where clips go".
    fn place(&self, storage_state: &StorageState) -> View {
        let saved_share = self.share.get();
        let form = self.form.get().unwrap_or_else(|| Form::of(&saved_share));
        let password = settings::<Prefs>().password;
        let mut rows = folder_rows(&form.typed_share);
        if form.typed_share.signs_in {
            rows.extend(login_rows(&form.typed_share.user, &password));
        }
        rows.push(connection_row(&form, &saved_share, &password, storage_state));
        rows.extend(self.connection_message(&saved_share, storage_state));
        section(t!("place.title"), card(rows))
    }

    /// What came of "Save and test", or that it comes first.
    fn connection_message(
        &self,
        saved_share: &Share,
        storage_state: &StorageState,
    ) -> Option<View> {
        if let Some((words, tone)) = test_outcome(&storage_state.check, self.is_saving.get()) {
            return Some(message(words).tone(tone));
        }
        saved_share.folder.is_empty().then(|| message(t!("test.first")))
    }

    fn arrived(&self, is_new: bool) {
        if is_new {
            self.form.set(None);
            self.page.opened();
        }
    }

    fn change_form(&self, change: impl FnOnce(&mut Form)) {
        let saved_share = self.share.get();
        self.form.update(|form| change(form.get_or_insert_with(|| Form::of(&saved_share))));
    }

    fn folder_changed(&self, folder: String) {
        self.change_form(|form| form.typed_share.folder = folder);
    }

    fn pick_sign_in(&self, choice: usize) {
        self.change_form(|form| form.typed_share.signs_in = choice == WITH_LOGIN);
    }

    fn user_changed(&self, user: String) {
        self.change_form(|form| form.typed_share.user = user);
    }

    fn password_changed(&self, is_filled: bool) {
        self.change_form(|form| form.has_password = is_filled);
    }

    /// Keeps the form and has the app test it; a typed password left the page with the click.
    async fn save(&self) {
        let saved_share = self.share.get();
        let form = self.form.get().unwrap_or_else(|| Form::of(&saved_share));
        let typed_share = form.tidy_share();
        if typed_share != saved_share {
            self.share.set(typed_share);
        }
        self.form.set(None);
        self.is_saving.set(true);
        // What it came to stands on the page.
        let _on_the_page = storage::check().await;
        self.is_saving.set(false);
    }
}

/// The folder and how Windows reaches it.
fn folder_rows(typed_share: &Share) -> Vec<View> {
    let folder = text_field(&typed_share.folder)
        .placeholder(r"\\nas\clips")
        .named(t!("place.folder"))
        .on_change(NetworkShare::folder_changed);
    let choices = [t!("place.windows"), t!("place.login")];
    let chosen = if typed_share.signs_in { WITH_LOGIN } else { WITH_WINDOWS };
    let sign_in =
        select(choices, chosen).named(t!("place.sign_in")).on_change(NetworkShare::pick_sign_in);
    vec![
        setting(t!("place.folder"), folder).hint(t!("place.folder_note")).one_line(),
        setting(t!("place.sign_in"), sign_in).one_line(),
    ]
}

/// The user's name and password at the server.
fn login_rows(typed_user: &str, password: &Secret) -> [View; 2] {
    let user_field = text_field(typed_user)
        .placeholder(r"nas\clips")
        .named(t!("place.user"))
        .on_change(NetworkShare::user_changed);
    let password_field = secret_field(password)
        .named(t!("place.password"))
        .on_change(NetworkShare::password_changed);
    let password_note =
        if password.is_set() { t!("place.password_stored") } else { t!("place.password_kept") };
    [
        setting(t!("place.user"), user_field).one_line(),
        setting(t!("place.password"), password_field).hint(password_note).one_line(),
    ]
}

/// "Save and test" or "Test again", and what is missing for it.
fn connection_row(
    form: &Form,
    saved_share: &Share,
    password: &Secret,
    storage_state: &StorageState,
) -> View {
    let missing = form.what_is_missing(saved_share, password.is_set());
    let is_testing = storage_state.check == Check::Running;
    let (label, icon) = if form.is_saved(saved_share, password.is_set()) {
        (t!("test.again"), Icon::ARROW_CLOCKWISE)
    } else {
        (t!("test.save"), Icon::LINK_SIMPLE)
    };
    let mut test_button = button(label)
        .primary()
        .icon(icon)
        .busy(is_testing)
        .keeps([password])
        .on_click(NetworkShare::save);
    if missing.is_some() || is_testing {
        test_button = test_button.disabled("");
    }
    setting(t!("place.connection"), test_button).hint(missing.unwrap_or("")).one_line()
}

/// The line under "Save and test" and its tone; `None` before anything was saved or tested.
fn test_outcome(check: &Check, is_saving: bool) -> Option<(String, Tone)> {
    match check {
        Check::Running => Some((t!("test.testing").to_owned(), Tone::Accent)),
        Check::Due => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        _ if is_saving => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        Check::Passed { can_delete, free } => Some((passed_words(*can_delete, *free), Tone::Good)),
        Check::Failed(why) => Some((t!("test.failed", why), Tone::Bad)),
        Check::None | Check::Newer => None,
    }
}

/// A passed test in words: reachable and writable, the free space, the delete right.
fn passed_words(can_delete: bool, free_bytes: Option<u64>) -> String {
    match (free_bytes.map(size), can_delete) {
        (None, true) => t!("test.passed").to_owned(),
        (None, false) => t!("test.passed_no_delete").to_owned(),
        (Some(free), true) => t!("test.passed_free", free),
        (Some(free), false) => t!("test.passed_free_no_delete", free),
    }
}

/// Whether `typed` names a folder of a server's share or of a drive.
fn is_folder(typed: &str) -> bool {
    let path = typed.replace('/', "\\");
    if let Some(server_and_share) = path.strip_prefix("\\\\") {
        let names: Vec<&str> =
            server_and_share.split('\\').filter(|name| !name.is_empty()).collect();
        let has_dots = names.iter().any(|name| *name == "." || *name == "..");
        return names.len() >= 2 && !has_dots;
    }
    let mut letters = path.chars();
    let has_drive_letter = letters.next().is_some_and(|letter| letter.is_ascii_alphabetic());
    has_drive_letter && letters.next() == Some(':')
}

/// A size in the largest unit that keeps a number of at least one ("1.8 TB", "640 GB").
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return t!("size.bytes", count = bytes);
    }
    #[expect(clippy::cast_precision_loss, reason = "a size for the user's eyes")]
    let mut amount = bytes as f64 / 1000.0;
    let mut unit_index = 0;
    while amount >= 1000.0 && unit_index + 1 < UNITS.len() {
        amount /= 1000.0;
        unit_index += 1;
    }
    let unit = UNITS.get(unit_index).copied().unwrap_or("TB");
    let decimals = usize::from(amount < 10.0);
    format!("{} {unit}", decimal(amount, decimals))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passed_test_says_what_cannot_be_deleted_and_sizes_read_plainly() {
        assert!(passed_words(false, None).ends_with("deleted on this PC only."));
        assert_eq!(size(640_000_000_000), "640 GB");
        assert_eq!(size(12), "12 bytes");
    }

    #[test]
    fn a_folder_is_one_of_a_share_or_of_a_drive() {
        let good = [r"\\nas\clips", "//nas/clips/old", r"D:\clips", "d:"];
        let bad = ["clips", r"\\nas", r"\\nas\..", r"\clips", "4:\\"];
        assert!(good.into_iter().all(is_folder) && !bad.into_iter().any(is_folder));
    }
}
