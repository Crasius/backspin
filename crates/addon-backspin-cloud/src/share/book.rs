//! The links this PC knows ([`Book`]), `shares.json` in the add-on's data folder.
//!
//! - **A link made here** holds what was made for it ([`Made`]): the clip, the video it was made
//!   of, the file it plays, the objects that exist only for it, and which words its page has.
//! - **A link made elsewhere** (another PC, or before the file was lost) is known from the
//!   service's list by its address and its object: a clip whose copy is that object has it. Which
//!   one that is stands in no message, so the library is looked through once ([`Book::unplaced`]).
//! - **Leftovers** are objects that no link uses any more, or that were made for a link that never
//!   came to be. They are written down before anything else happens to them, so neither a crash
//!   nor a service that is away leaves a file in the user's space for good. The ones of a job
//!   that runs ([`Book::begin`]) are left alone.
//!
//! The file holds the addresses of the user's links; no log names one.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_cloud::TargetId;
use bsp_model::clip::InputOverlay;
use bsp_model::ids::ClipId;
use bsp_store::json_file::{load_json, save_json};
use bsp_store::library::ClipEntry;
use serde::{Deserialize, Serialize};

use super::details::Played;
use crate::service::answers::ShareRow;

/// The video a link was made of: another size or time is another video.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Video {
    size: u64,
    modified: i64,
}

impl Video {
    pub(super) fn of(entry: &ClipEntry) -> Self {
        Self { size: entry.size.as_bytes(), modified: entry.modified.as_unix_millis() }
    }
}

/// What a link made here was made of (module doc).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Made {
    pub(super) clip: ClipId,
    pub(super) video: Video,
    /// The input overlay in its picture.
    #[serde(default)]
    pub(super) overlay: Option<InputOverlay>,
    pub(super) played: Played,
    /// The objects that exist only for this link.
    pub(super) extras: Vec<String>,
    /// The words the page has (`super::details::digest_of`).
    pub(super) sent: String,
}

/// A link of the account `account`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Link {
    pub(super) account: TargetId,
    pub(super) id: String,
    pub(super) url: String,
    /// The object it plays.
    pub(super) object: String,
    /// The service blocked it.
    #[serde(default)]
    pub(super) is_blocked: bool,
    /// `None` for one made elsewhere.
    #[serde(default)]
    pub(super) made: Option<Made>,
    /// The clip here of one made elsewhere, once found.
    #[serde(default)]
    pub(super) clip: Option<ClipId>,
}

/// An object that has to go (module doc, Leftovers).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Leftover {
    account: TargetId,
    object: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Pages {
    links: Vec<Link>,
    leftovers: Vec<Leftover>,
    /// The leftovers of the jobs that run.
    #[serde(skip)]
    working: HashSet<String>,
    /// The links whose clip was looked for in this run.
    #[serde(skip)]
    looked: HashSet<String>,
}

/// The links (module doc).
pub(super) struct Book {
    file: PathBuf,
    pages: Mutex<Pages>,
}

impl Book {
    pub(super) fn open(file: PathBuf) -> Self {
        let loaded = load_json::<Pages>(&file);
        if let Some(note) = &loaded.note {
            tracing::warn!("The list of links: {note:?}");
        }
        Self { file, pages: Mutex::new(loaded.value) }
    }

    fn pages(&self) -> MutexGuard<'_, Pages> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<T>(&self, change: impl FnOnce(&mut Pages) -> T) -> T {
        let mut pages = self.pages();
        let changed = change(&mut pages);
        if let Err(error) = save_json(&self.file, &*pages) {
            tracing::warn!("The list of links was not saved: {error}");
        }
        changed
    }

    /// The link of the clip `clip` in `account`, whose copy there is the object `object`.
    pub(super) fn find(
        &self,
        account: &TargetId,
        clip: ClipId,
        object: Option<&str>,
    ) -> Option<Link> {
        let pages = self.pages();
        let of_account = || pages.links.iter().filter(|link| link.account == *account);
        // The last one written holds.
        let made = of_account().rfind(|link| link.made.as_ref().is_some_and(|m| m.clip == clip));
        made.or_else(|| of_account().find(|link| Some(link.object.as_str()) == object)).cloned()
    }

    /// The clips of this PC with a link in `account`, each with whether that is blocked.
    pub(super) fn clips(&self, account: &TargetId) -> Vec<(ClipId, bool)> {
        let pages = self.pages();
        let of_account = pages.links.iter().filter(|link| link.account == *account);
        let clip_of = |link: &Link| link.made.as_ref().map(|made| made.clip).or(link.clip);
        let mut clips: Vec<(ClipId, bool)> = Vec::new();
        for link in of_account {
            if let Some(clip) = clip_of(link) {
                // The last one written holds, as in `find`.
                clips.retain(|(held, _)| *held != clip);
                clips.push((clip, link.is_blocked));
            }
        }
        clips
    }

    /// The objects of the links of `account` whose clip nobody looked for in this run yet.
    pub(super) fn unplaced(&self, account: &TargetId) -> Vec<String> {
        let mut pages = self.pages();
        let Pages { links, looked, .. } = &mut *pages;
        links
            .iter()
            .filter(|link| link.account == *account && link.made.is_none() && link.clip.is_none())
            .filter(|link| looked.insert(link.id.clone()))
            .map(|link| link.object.clone())
            .collect()
    }

    /// The copy of `clip` in `account` is the object `object`, which a link plays.
    pub(super) fn place(&self, account: &TargetId, object: &str, clip: ClipId) {
        self.change(|pages| {
            let mut links = pages.links.iter_mut();
            let link = links.find(|link| link.account == *account && link.object == object);
            if let Some(link) = link {
                link.clip = Some(clip);
            }
        });
    }

    /// Whether anything of `account` is written down.
    pub(super) fn knows(&self, account: &TargetId) -> bool {
        let pages = self.pages();
        pages.links.iter().any(|link| link.account == *account)
            || pages.leftovers.iter().any(|left| left.account == *account)
    }

    /// A running job made `object` in `account` (module doc, Leftovers).
    pub(super) fn begin(&self, account: &TargetId, object: &str) {
        let left = Leftover { account: account.clone(), object: object.to_owned() };
        self.change(|pages| {
            pages.leftovers.push(left);
            pages.working.insert(object.to_owned());
        });
    }

    /// The job of `objects` failed: they are leftovers like any other.
    pub(super) fn give_up(&self, objects: &[String]) {
        let mut pages = self.pages();
        pages.working.retain(|object| !objects.contains(object));
    }

    /// `link` holds from now on, in place of the one with its id or its object, and its extras are
    /// its own.
    pub(super) fn keep(&self, link: Link) {
        self.change(|pages| {
            end(pages, |held| {
                held.account == link.account && (held.id == link.id || held.object == link.object)
            });
            let extras = link.made.as_ref().map_or(&[][..], |made| &made.extras);
            pages.leftovers.retain(|left| !extras.contains(&left.object));
            pages.working.retain(|object| !extras.contains(object));
            pages.links.push(link);
        });
    }

    /// The clip's copy has another picture in the place of `object`: one a link shows exists only for
    /// that link from here on. Whether it does.
    pub(super) fn adopt(&self, object: &str) -> bool {
        let shows = |link: &Link| {
            link.made.as_ref().is_some_and(|made| made.played.poster_id.as_deref() == Some(object))
        };
        if !self.pages().links.iter().any(shows) {
            return false;
        }
        self.change(|pages| {
            // One link is enough: it goes with the last of them that is ended, or stays until then.
            let made = pages.links.iter_mut().rfind(|link| shows(link));
            if let Some(made) = made.and_then(|link| link.made.as_mut())
                && !made.extras.iter().any(|held| held == object)
            {
                made.extras.push(object.to_owned());
            }
        });
        true
    }

    /// The link `id` is gone; what existed only for it is left over.
    pub(super) fn end(&self, id: &str) {
        self.change(|pages| end(pages, |link| link.id == id));
    }

    /// The links of `account` before its list is asked for, for [`Self::take_list`].
    pub(super) fn ids(&self, account: &TargetId) -> Vec<String> {
        let pages = self.pages();
        let of_account = pages.links.iter().filter(|link| link.account == *account);
        of_account.map(|link| link.id.clone()).collect()
    }

    /// The service listed `rows` as all links of `account`. One of `before` that it did not list is
    /// gone; one made since is not judged.
    pub(super) fn take_list(&self, account: &TargetId, before: &[String], rows: Vec<ShareRow>) {
        self.change(|pages| {
            let is_listed = |id: &str| rows.iter().any(|row| row.id == id);
            end(pages, |link| before.contains(&link.id) && !is_listed(&link.id));
            for row in rows {
                if let Some(link) = pages.links.iter_mut().find(|link| link.id == row.id) {
                    (link.url, link.is_blocked) = (row.url, row.blocked);
                    continue;
                }
                pages.links.push(Link {
                    account: account.clone(),
                    id: row.id,
                    url: row.url,
                    object: row.object_id,
                    is_blocked: row.blocked,
                    made: None,
                    clip: None,
                });
            }
        });
    }

    /// The objects of `account` that have to go now.
    pub(super) fn leftovers(&self, account: &TargetId) -> Vec<String> {
        let pages = self.pages();
        let due = pages.leftovers.iter().filter(|left| left.account == *account);
        due.map(|left| left.object.clone())
            .filter(|object| !pages.working.contains(object))
            .collect()
    }

    /// `object` is gone.
    pub(super) fn cleared(&self, object: &str) {
        self.change(|pages| pages.leftovers.retain(|left| left.object != object));
    }
}

/// Takes the links `gone` holds for out of `pages`; their extras are left over.
fn end(pages: &mut Pages, gone: impl Fn(&Link) -> bool) {
    for link in pages.links.extract_if(.., |link| gone(link)) {
        let extras = link.made.map(|made| made.extras).unwrap_or_default();
        let left = |object| Leftover { account: link.account.clone(), object };
        pages.leftovers.extend(extras.into_iter().map(left));
    }
}

#[cfg(test)]
mod tests {
    use super::super::details::Plays;
    use super::super::details::Shape;
    use super::*;

    fn row(id: &str, object: &str) -> ShareRow {
        let (id, object_id) = (id.to_owned(), object.to_owned());
        ShareRow { url: format!("https://example.com/s/{id}"), id, object_id, blocked: false }
    }

    fn link(account: &TargetId, id: &str, clip: u128, extra: &str) -> Link {
        let shape = Shape { length_ms: 1, width: 1, height: 1, fps: 1.0, codecs: String::new() };
        let played = Played {
            object_id: extra.to_owned(),
            poster_id: None,
            preview_id: None,
            preview_count: 0,
            quality: Plays::Raw,
            shape,
        };
        let video = Video { size: 1, modified: 1 };
        let clip = ClipId::from_u128(clip);
        let extras = vec![extra.to_owned()];
        let made = Some(Made { clip, video, overlay: None, played, extras, sent: String::new() });
        let (id, object, url) = (id.to_owned(), extra.to_owned(), String::new());
        Link { account: account.clone(), id, url, object, is_blocked: false, made, clip: None }
    }

    /// A link the service no longer lists goes with its files, one made while the list was on its
    /// way stays, one made on another PC is found by the clip's copy; all of it after a restart.
    #[test]
    fn the_services_list_decides_what_was_there_before_it_was_asked() {
        let dir = std::env::temp_dir().join(format!("bsp-cloud-book-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, account) = (dir.join("shares.json"), TargetId::new("account-1").unwrap());
        let book = Book::open(file.clone());
        book.keep(link(&account, "old", 1, "file-1"));
        book.keep(link(&account, "kept", 2, "file-2"));
        let before = book.ids(&account);
        book.keep(link(&account, "new", 3, "file-3"));
        let blocked = ShareRow { blocked: true, ..row("kept", "file-2") };
        book.take_list(&account, &before, vec![blocked, row("elsewhere", "copy-4")]);

        let book = Book::open(file);
        let found = |clip, object| {
            let link = book.find(&account, ClipId::from_u128(clip), object);
            link.map(|link| (link.id, link.is_blocked))
        };
        assert_eq!(found(1, None), None);
        assert_eq!(found(2, None), Some(("kept".to_owned(), true)));
        assert_eq!(found(3, None), Some(("new".to_owned(), false)));
        assert_eq!(found(4, Some("copy-4")), Some(("elsewhere".to_owned(), false)));
        let clip = ClipId::from_u128;
        assert_eq!(book.clips(&account), [(clip(2), true), (clip(3), false)]);
        assert_eq!(book.unplaced(&account), ["copy-4"], "its clip is looked for once");
        assert_eq!(book.unplaced(&account), Vec::<String>::new());
        book.place(&account, "copy-4", clip(4));
        assert_eq!(book.clips(&account).last(), Some(&(clip(4), false)));
        assert_eq!(book.leftovers(&account), ["file-1"]);
        let other = TargetId::new("account-2").unwrap();
        assert!(!book.knows(&other) && book.leftovers(&other).is_empty());
        let _removed = std::fs::remove_dir_all(&dir);
    }

    /// The files of a job that runs are nobody's to delete until the job gave them up.
    #[test]
    fn a_running_jobs_files_are_left_alone_and_known_after_a_crash() {
        let dir = std::env::temp_dir().join(format!("bsp-cloud-crash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, account) = (dir.join("shares.json"), TargetId::new("account-1").unwrap());
        let book = Book::open(file.clone());
        book.begin(&account, "a");
        book.begin(&account, "b");
        assert_eq!(book.leftovers(&account), Vec::<String>::new());
        assert_eq!(Book::open(file).leftovers(&account), ["a", "b"], "a crash leaves none behind");
        book.keep(link(&account, "id", 1, "a"));
        book.give_up(&["b".to_owned()]);
        assert_eq!(book.leftovers(&account), ["b"]);
        book.cleared("b");
        assert_eq!(book.leftovers(&account), Vec::<String>::new());
        book.end("id");
        assert_eq!(book.leftovers(&account), ["a"]);
        let _removed = std::fs::remove_dir_all(&dir);
    }
}
