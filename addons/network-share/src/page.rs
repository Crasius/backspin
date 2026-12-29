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

/// What the user types.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    own: Share,
    /// Something stands in the password's field.
    has_password: bool,
}

impl Form {
    fn of(saved: &Share) -> Self {
        Self { own: saved.clone(), has_password: false }
    }

    /// The folder as the form has it.
    fn share(&self) -> Share {
        let trimmed = |text: &str| text.trim().to_owned();
        let signs_in = self.own.signs_in;
        Share { folder: trimmed(&self.own.folder), signs_in, user: trimmed(&self.own.user) }
    }

    /// Whether the form holds what is saved: a test of the saved folder answers it.
    fn is_saved(&self, saved: &Share, is_stored: bool) -> bool {
        let own = self.share();
        let same_user = !own.signs_in || (is_stored && own.user == saved.user);
        let same_place = own.folder == saved.folder && own.signs_in == saved.signs_in;
        !saved.folder.is_empty() && same_place && same_user && !self.has_password
    }

    /// Why the form cannot be saved yet, in words; `None` when it can. `is_stored` says that a
    /// password is there for the saved user.
    fn missing(&self, saved: &Share, is_stored: bool) -> Option<&'static str> {
        let own = self.share();
        let is_kept = is_stored && own.user == saved.user;
        if own.folder.is_empty() {
            Some(t!("missing.folder"))
        } else if !is_folder(&own.folder) {
            Some(t!("missing.no_path"))
        } else if own.signs_in && own.user.is_empty() {
            Some(t!("missing.user"))
        } else if own.signs_in && !self.has_password && !is_kept {
            Some(t!("missing.password"))
        } else {
            None
        }
    }
}

/// Whether `typed` names a folder of a server's share or of a drive.
fn is_folder(typed: &str) -> bool {
    let text = typed.replace('/', "\\");
    if let Some(rest) = text.strip_prefix("\\\\") {
        let parts: Vec<&str> = rest.split('\\').filter(|part| !part.is_empty()).collect();
        return parts.len() >= 2 && !parts.iter().any(|part| *part == "." || *part == "..");
    }
    let mut chars = text.chars();
    chars.next().is_some_and(|letter| letter.is_ascii_alphabetic()) && chars.next() == Some(':')
}

impl NetworkShare {
    pub(crate) fn page(&self) -> View {
        let own = storage::state();
        let is_set_up = self.share.read(|share| !share.folder.is_empty());
        let left = [uploads::card(self, &own, None), self.place(&own)];
        let right = is_set_up.then(|| column(rules::cards(self, true)));
        columns(COLUMN_MIN, column(left), right).on_arrive(Self::arrived)
    }

    fn arrived(&self, is_new: bool) {
        if is_new {
            self.form.set(None);
            self.page.opened();
        }
    }

    fn change(&self, change: impl FnOnce(&mut Form)) {
        let saved = self.share.get();
        self.form.update(|form| change(form.get_or_insert_with(|| Form::of(&saved))));
    }

    fn place(&self, own: &StorageState) -> View {
        let saved = self.share.get();
        let form = self.form.get().unwrap_or_else(|| Form::of(&saved));
        let password = settings::<Prefs>().password;
        let is_stored = password.is_set();
        let folder = text_field(&form.own.folder)
            .placeholder(r"\\nas\clips")
            .named(t!("place.folder"))
            .on_change(|own: &Self, text: String| own.change(|form| form.own.folder = text));
        let ways = [t!("place.windows"), t!("place.login")];
        let way = select(ways, usize::from(form.own.signs_in))
            .named(t!("place.sign_in"))
            .on_change(|own: &Self, at: usize| own.change(|form| form.own.signs_in = at == 1));
        let mut rows = vec![
            setting(t!("place.folder"), folder).hint(t!("place.folder_note")).one_line(),
            setting(t!("place.sign_in"), way).one_line(),
        ];
        if form.own.signs_in {
            let user = text_field(&form.own.user)
                .placeholder(r"nas\clips")
                .named(t!("place.user"))
                .on_change(|own: &Self, text: String| own.change(|form| form.own.user = text));
            let word = secret_field(&password).named(t!("place.password")).on_change(
                |own: &Self, stands: bool| own.change(|form| form.has_password = stands),
            );
            let stored =
                if is_stored { t!("place.password_stored") } else { t!("place.password_kept") };
            rows.push(setting(t!("place.user"), user).one_line());
            rows.push(setting(t!("place.password"), word).hint(stored).one_line());
        }
        let missing = form.missing(&saved, is_stored);
        let (label, icon) = if form.is_saved(&saved, is_stored) {
            (t!("test.again"), Icon::ARROW_CLOCKWISE)
        } else {
            (t!("test.save"), Icon::LINK_SIMPLE)
        };
        let is_testing = own.check == Check::Running;
        let button = button(label)
            .primary()
            .icon(icon)
            .busy(is_testing)
            .keeps([&password])
            .on_click(Self::save);
        let button = if missing.is_some() || is_testing { button.disabled("") } else { button };
        rows.push(setting(t!("place.connection"), button).hint(missing.unwrap_or("")).one_line());
        rows.extend(match outcome(&own.check, self.is_saving.get()) {
            Some((line, tone)) => Some(message(line).tone(tone)),
            None => saved.folder.is_empty().then(|| message(t!("test.first"))),
        });
        section(t!("place.title"), card(rows))
    }

    /// Keeps the form and has the app test it; a typed password left the page with the click.
    async fn save(&self) {
        let saved = self.share.get();
        let share = self.form.get().unwrap_or_else(|| Form::of(&saved)).share();
        if share != saved {
            self.share.set(share);
        }
        self.form.set(None);
        self.is_saving.set(true);
        // What it came to stands on the page.
        let _on_the_page = storage::check().await;
        self.is_saving.set(false);
    }
}

/// The line under "Save and test" and its tone; `None` before anything was saved or tested.
fn outcome(check: &Check, is_saving: bool) -> Option<(String, Tone)> {
    match check {
        Check::Running => Some((t!("test.testing").to_owned(), Tone::Accent)),
        Check::Due => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        _ if is_saving => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        Check::Passed { can_delete, free } => Some((passed(*can_delete, *free), Tone::Good)),
        Check::Failed(why) => Some((t!("test.failed", why), Tone::Bad)),
        Check::None | Check::Newer => None,
    }
}

/// A passed test in words: reachable and writable, the free space, the delete right.
fn passed(can_delete: bool, free: Option<u64>) -> String {
    match (free.map(size), can_delete) {
        (None, true) => t!("test.passed").to_owned(),
        (None, false) => t!("test.passed_no_delete").to_owned(),
        (Some(free), true) => t!("test.passed_free", free),
        (Some(free), false) => t!("test.passed_free_no_delete", free),
    }
}

/// A size in the largest unit that keeps a number of at least one ("1.8 TB", "640 GB").
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return t!("size.bytes", count = bytes);
    }
    #[expect(clippy::cast_precision_loss, reason = "a size for the user's eyes")]
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let name = UNITS.get(unit).copied().unwrap_or("TB");
    format!("{} {name}", decimal(value, usize::from(value < 10.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passed_test_says_what_cannot_be_deleted_and_sizes_read_plainly() {
        assert!(passed(false, None).ends_with("deleted on this PC only."));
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
