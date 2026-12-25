//! Public links to clips ([`Shares`]): what a clip's menu offers, and each entry as a job of the
//! kit's (`bsp_addon_kit::copies::own`).
//!
//! | Module | What it is |
//! |---|---|
//! | `make` | the file a link plays, made and uploaded |
//! | `details` | what the service is told of the clip |
//! | `book` | the links this PC knows, and the files that have to go |
//!
//! - **The menu.** "Share link" for a clip without a link, while the plan allows it and the app
//!   copies the text a job ends with: a click shares in the quality of the settings, the others
//!   stand beside it; "Copy link" and "Stop sharing" for one with a link. A plan
//!   that allows it no more leaves "Stop sharing", so a link can always be ended. The answer comes
//!   from what this PC knows, so no menu waits for the network; a menu that opens has the
//!   control thread look at the account again when its word is old (`crate::desk`). The app knows
//!   the clips with a link before it asks ([`Shares::links`]): their cards carry its mark.
//! - **Copy link** puts the known address on the clipboard at once. When the clip's words changed
//!   since the page got them, it runs as a job that tells the service first; the address is copied
//!   also when that fails.
//! - **A clip that was edited** is another video than the one its link plays: the menu offers to
//!   share it anew, which ends the old link.
//! - **By hand alone.** No link is made, and nothing is prepared or uploaded for one, unless the
//!   user picked it. What the add-on does by itself is part of its read of the account
//!   ([`Shares::refresh`]): the list of the links and the delete of files no link uses.
//!
//! No log names a link's address or its id.

mod book;
mod details;
mod make;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_addon::message::action::{
    Action, COPY_LINK, Choice, Does, SHARE_LINK, STOP_SHARING, is_about_a_link,
};
use bsp_addon::message::{ClipLink, Links, Outcome};
use bsp_addon_kit::copies::own::{FilmStrip, Finished, Hands, Own};
use bsp_addon_kit::export::Exporter;
use bsp_cloud::wait::Wait as _;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, Text, kept, t, text};
use bsp_model::clip::VideoCodec;
use bsp_model::ids::ClipId;
use bsp_model::settings::{ClipFacts, Recode, RecordingSettings, Template, clip_facts};
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, settings_file};
use serde::{Deserialize, Serialize};

use self::book::{Book, Link, Made, Video};
use self::details::{body, digest_of};
use self::make::{Maker, Ready};
use crate::addon::BACKSPIN_CLOUD;
use crate::place::Standing;
use crate::service::answers::Shared;
use crate::service::{Api, News, Refused, Why};
use crate::target::Ways;

const COPIED: Text = text!("link.copied");
const NOT_ALLOWED: Text = text!("link.not_allowed");
const NOT_SIGNED_IN: Text = text!("link.signed_out");
/// Why the copy of a clip stays in the cloud (`Own::keeps`).
const WATCHED: Text = text!("link.watched");

/// What a link plays: the clip as recorded, or a smaller copy by one of the Re-encode menu's own
/// templates ([`Template`]). A copy is H.264 whatever the user records in, the one codec every
/// browser plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// The picture as it was recorded (`raw` in a settings file of 0.7.3); one in 4:4:4, which
    /// browsers do not play, in 4:2:0 at the same size, rate and bitrate.
    #[default]
    #[serde(alias = "raw")]
    Original,
    High,
    Balanced,
    /// The copy a settings file of 0.7.3 calls `everywhere`.
    #[serde(alias = "everywhere")]
    Small,
}

impl Quality {
    pub(crate) const ALL: [Self; 4] = [Self::Original, Self::High, Self::Balanced, Self::Small];

    pub(crate) fn label(self) -> &'static str {
        match self.template() {
            None => t!("quality.original"),
            Some(template) => template.name(),
        }
    }

    const fn id(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::High => "high",
            Self::Balanced => "balanced",
            Self::Small => "small",
        }
    }

    /// The template of a copy; `None` for the clip as recorded.
    const fn template(self) -> Option<Template> {
        match self {
            Self::Original => None,
            Self::High => Some(Template::High),
            Self::Balanced => Some(Template::Balanced),
            Self::Small => Some(Template::Small),
        }
    }

    /// What a copy makes of a clip; `None` for the clip as recorded.
    fn recode(self) -> Option<Recode> {
        let browsers =
            RecordingSettings { codec: VideoCodec::H264, ..RecordingSettings::default() };
        self.template().map(|template| template.recode(&browsers))
    }

    /// What a link of this quality to the clip of `entry` plays: "1080p60 · 12 MB".
    fn detail(self, entry: &ClipEntry) -> String {
        let facts = facts_of(entry);
        let (size, frame_rate, bytes) = match self.recode() {
            None => (facts.size, facts.frame_rate, entry.size),
            Some(recode) => {
                let made = recode.plan(&facts);
                (made.size, made.frame_rate, made.bytes)
            }
        };
        format!("{}p{} · {bytes}", size.height, frame_rate.rounded())
    }
}

/// The clip of `entry` as a copy is planned from it, with the one sound track a link has.
fn facts_of(entry: &ClipEntry) -> ClipFacts {
    clip_facts(&entry.sidecar, entry.sidecar.duration, 1)
}

/// The links to the user's clips (module doc).
pub(crate) struct Shares {
    ways: Ways,
    standing: Arc<Mutex<Standing>>,
    exporter: Arc<dyn Exporter>,
    film_strip: FilmStrip,
    book: Book,
    /// Where the jobs' folders lie (`make::WorkFolder`).
    folder: PathBuf,
    /// The clips a link is being made for.
    making: Mutex<HashSet<ClipId>>,
}

/// A clip whose link is being made, until this goes.
struct Making<'a>(&'a Shares, ClipId);

impl Drop for Making<'_> {
    fn drop(&mut self) {
        self.0.making.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.1);
    }
}

impl Shares {
    /// The links of the add-on whose data folder is `dir`.
    pub(crate) fn new(
        ways: Ways,
        standing: Arc<Mutex<Standing>>,
        (exporter, film_strip): (Arc<dyn Exporter>, FilmStrip),
        dir: &Path,
    ) -> Self {
        let folder = dir.join("share");
        make::clear_left_folders(&folder);
        let book = Book::open(dir.join("shares.json"));
        Self { ways, standing, exporter, film_strip, book, folder, making: Mutex::default() }
    }

    fn standing(&self) -> Standing {
        self.standing.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn api(&self) -> Api {
        Api::new(Arc::clone(&self.ways.tokens))
    }

    /// The account whose links count: the one signed in.
    fn account(&self) -> Option<TargetId> {
        self.standing().account.filter(|_| self.ways.tokens.is_signed_in())
    }

    fn link_of(&self, account: &TargetId, entry: &ClipEntry) -> Option<Link> {
        let copy = CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, account);
        self.book.find(account, entry.id, copy.as_ref().map(|copy| copy.object.as_str()))
    }

    /// Whether a file of the clip of `entry` is within reach for a link.
    fn is_reached(entry: &ClipEntry, account: &TargetId) -> bool {
        entry.video_path.exists()
            || CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, account)
                .is_some_and(|copy| copy.verified)
    }

    /// Whether a link to `clip` is being made.
    fn is_making(&self, clip: ClipId) -> bool {
        self.making.lock().unwrap_or_else(PoisonError::into_inner).contains(&clip)
    }

    /// The clips of this PC with a link, and whether a new one can be made now.
    pub(crate) fn links(&self) -> Links {
        let Some(account) = self.account() else { return Links::default() };
        let clip_link =
            |(clip, blocked): (ClipId, bool)| ClipLink { clip: clip.to_string(), blocked };
        let clips = self.book.clips(&account).into_iter().map(clip_link).collect();
        Links { can_share: self.standing().can_share, clips }
    }

    /// Finds the clips of the links made elsewhere (`book`, A link made elsewhere).
    fn place_links(&self, paths: &AppPaths, account: &TargetId) {
        let unplaced = self.book.unplaced(account);
        if unplaced.is_empty() {
            return;
        }
        let storage = settings_file::load(paths).settings.storage;
        let scan = library::scan(&paths.clone().with_storage(&storage));
        for entry in scan.entries.iter().chain(&scan.remote_only) {
            let copy = CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, account);
            if let Some(copy) = copy.filter(|copy| unplaced.contains(&copy.object)) {
                self.book.place(account, &copy.object, entry.id);
            }
        }
    }

    /// Asks for the links of `account` and deletes the files none uses, as part of the add-on's own
    /// read of the account; nothing for an account that has no links and may make none.
    pub(crate) fn refresh(
        &self,
        api: &Api,
        paths: &AppPaths,
        (account, can_share): (&TargetId, bool),
    ) {
        if !can_share && !self.book.knows(account) {
            return;
        }
        let before = self.book.ids(account);
        match api.shares() {
            Ok(rows) => self.book.take_list(account, &before, rows),
            Err(refused) => tracing::info!("The links were not listed: {}", refused.error),
        }
        self.place_links(paths, account);
        self.clear_leftovers(api, account);
    }

    /// Deletes the files of `account` no link uses; one that does not go waits for the next time.
    fn clear_leftovers(&self, api: &Api, account: &TargetId) {
        for object in self.book.leftovers(account) {
            match api.delete_object(&object) {
                Ok(()) => self.book.cleared(&object),
                Err(refused) if refused.why == Why::Missing => self.book.cleared(&object),
                Err(refused) => {
                    tracing::info!("A link's file stays for now: {}", refused.error);
                    break;
                }
            }
        }
    }

    /// Ends `link` at the service and deletes the files made for it.
    fn end(&self, api: &Api, link: &Link) -> Result<(), Kept> {
        match api.unshare(&link.id) {
            Ok(()) => {}
            Err(refused) if refused.why == Why::Missing => {}
            Err(refused) => return Err(kept!("link.still_works", error = refused.error.what)),
        }
        self.book.end(&link.id);
        self.clear_leftovers(api, &link.account);
        // The space changed.
        (self.ways.tell)(News::Changed);
        Ok(())
    }

    /// Tells the service the link of `made` and its words, and writes it down.
    fn publish(
        &self,
        api: &Api,
        account: &TargetId,
        (made, entry): (Made, &ClipEntry),
    ) -> Result<String, Refused> {
        let body = body(&made.played, entry);
        let made = Made { sent: digest_of(&body), ..made };
        let Shared { id, url } = api.share(body)?;
        self.book.keep(Link {
            account: account.clone(),
            id,
            url: url.clone(),
            object: made.played.object_id.clone(),
            is_blocked: false,
            made: Some(made),
            clip: None,
        });
        Ok(url)
    }

    /// Why the service did not do it, in the user's words; a plan that changed is read again.
    fn refusal(&self, refused: Refused) -> Kept {
        if refused.why == Why::NotAllowed {
            (self.ways.tell)(News::Changed);
            return kept!("link.not_allowed_none");
        }
        kept!("link.not_made", error = refused.error.what)
    }

    /// Makes the link of `entry` in `quality`.
    fn share(
        &self,
        hands: &Hands<'_>,
        entry: &ClipEntry,
        (account, quality): (&TargetId, Quality),
    ) -> Result<Finished, Kept> {
        if !self.making.lock().unwrap_or_else(PoisonError::into_inner).insert(entry.id) {
            return Err(kept!("link.being_made"));
        }
        let _making = Making(self, entry.id);
        if !self.standing().can_share {
            return Err(NOT_ALLOWED.into());
        }
        let maker = Maker {
            ways: &self.ways,
            exporter: self.exporter.as_ref(),
            film_strip: self.film_strip,
            book: &self.book,
            account,
            hands,
            folder: &self.folder,
        };
        let api = self.api();
        let mut extras = Vec::new();
        let mut copied = text!("link.shared");
        let made = maker.make(entry, quality, &mut extras).and_then(|ready| {
            let Ready { played, entry, is_converted } = ready;
            if is_converted {
                copied = text!("link.converted");
            }
            if hands.stop.stopped() {
                return Err(make::STOPPED.into());
            }
            // One the edit left behind (module doc).
            if let Some(old) = self.link_of(account, &entry)
                && old.object != played.object_id
            {
                self.end(&api, &old)?;
            }
            let (clip, video) = (entry.id, Video::of(&entry));
            let made = Made { clip, video, played, extras: extras.clone(), sent: String::new() };
            self.publish(&api, account, (made, &entry)).map_err(|refused| self.refusal(refused))
        });
        let url = match made {
            Ok(url) => url,
            Err(why) => {
                self.book.give_up(&extras);
                self.clear_leftovers(&api, account);
                return Err(why);
            }
        };
        // The extra files take space.
        (self.ways.tell)(News::Changed);
        let sentence = Some(copied.into());
        Ok(Finished { outcome: Outcome::Nothing, sentence, copies: Some(url) })
    }

    /// Tells the service the words of `entry` as they are now and copies the link (module doc).
    fn copy(&self, link: Link, entry: &ClipEntry) -> Result<Finished, Kept> {
        let Link { account, url, made, .. } = link;
        let mut sentence = Kept::from(COPIED);
        let mut copied = url;
        if let Some(made) = made {
            match self.publish(&self.api(), &account, (made, entry)) {
                Ok(url) => copied = url,
                Err(refused) if refused.why == Why::NotAllowed => {
                    (self.ways.tell)(News::Changed);
                    return Err(NOT_ALLOWED.into());
                }
                Err(refused) => {
                    sentence = kept!("link.copied_stale", error = refused.error.what);
                }
            }
        }
        let sentence = Some(sentence);
        Ok(Finished { outcome: Outcome::Nothing, sentence, copies: Some(copied) })
    }
}

impl Own for Shares {
    fn offers(&self, entry: &ClipEntry, copies_text: bool) -> Vec<Action> {
        (self.ways.tell)(News::Menu);
        let Some(account) = self.account() else { return Vec::new() };
        let Standing { can_share, link_quality, .. } = self.standing();
        let link = self.link_of(&account, entry);
        let current = link.as_ref().filter(|link| is_current(link, entry));
        let mut actions = Vec::new();
        if let Some(link) = current {
            if can_share {
                actions.push(copy_entry(link, entry, copies_text));
            }
        } else if can_share && copies_text && !self.is_making(entry.id) {
            // Shown and resting, not left out: the app keeps its place in the menu.
            let disabled =
                (!Self::is_reached(entry, &account)).then(|| t!("link.out_of_reach").to_owned());
            let share = share_entry(entry, link_quality, link.is_some());
            actions.push(Action { disabled, ..share });
        }
        if link.is_some() {
            actions.push(entry_of(STOP_SHARING, t!("menu.stop_sharing"), Does::Runs));
        }
        actions
    }

    fn serves(&self, action: &str) -> bool {
        is_about_a_link(action)
    }

    fn run(
        &self,
        hands: &Hands<'_>,
        entry: &ClipEntry,
        (action, choice): (&str, Option<&str>),
    ) -> Result<Finished, Kept> {
        let account = self.account().ok_or(NOT_SIGNED_IN)?;
        if action == SHARE_LINK {
            let picked = Quality::ALL.into_iter().find(|quality| Some(quality.id()) == choice);
            let quality = picked.unwrap_or_else(|| self.standing().link_quality);
            return self.share(hands, entry, (&account, quality));
        }
        let link = self.link_of(&account, entry).ok_or(text!("link.none"))?;
        if action == COPY_LINK {
            return self.copy(link, entry);
        }
        self.end(&self.api(), &link)?;
        let sentence = Some(kept!("link.ended"));
        Ok(Finished { outcome: Outcome::Nothing, sentence, copies: None })
    }

    fn keeps(&self, entry: &ClipEntry) -> Option<Text> {
        let account = self.account()?;
        let copy = CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, &account)?;
        let link = self.link_of(&account, entry)?;
        let poster = link.made.and_then(|made| made.played.poster_id);
        let is_shown = link.object == copy.object
            || poster
                .is_some_and(|poster| copy.sibling("jpg").is_some_and(|picture| picture == poster));
        is_shown.then_some(WATCHED)
    }

    fn ends(&self, entry: &ClipEntry) -> Result<(), Kept> {
        let Some(account) = self.account() else { return Ok(()) };
        self.link_of(&account, entry).map_or(Ok(()), |link| self.end(&self.api(), &link))
    }
}

/// Whether `link` plays the video of `entry` as it is now; one made elsewhere plays the clip's
/// copy.
fn is_current(link: &Link, entry: &ClipEntry) -> bool {
    link.made.as_ref().is_none_or(|made| made.video == Video::of(entry))
}

fn entry_of(id: &str, label: &str, does: Does) -> Action {
    Action { id: id.to_owned(), label: label.to_owned(), icon: None, disabled: None, does }
}

/// "Copy link" (module doc); an app that copies no text of a job copies the known address.
fn copy_entry(link: &Link, entry: &ClipEntry, copies_text: bool) -> Action {
    let is_told =
        link.made.as_ref().is_none_or(|made| made.sent == digest_of(&body(&made.played, entry)));
    let does = if is_told || !copies_text {
        Does::CopiesText { text: link.url.clone(), sentence: Some(COPIED.get().to_owned()) }
    } else {
        Does::Runs
    };
    let disabled = link.is_blocked.then(|| t!("link.blocked").to_owned());
    Action { disabled, ..entry_of(COPY_LINK, t!("menu.copy_link"), does) }
}

/// "Share link", which shares in the settings' quality, `suggested`, with every quality beside it;
/// `is_edited` says that a link to the clip before its edit ends with it. A clip in HDR has its own
/// quality alone: no copy of it can be made.
fn share_entry(entry: &ClipEntry, suggested: Quality, is_edited: bool) -> Action {
    let is_hdr = entry.sidecar.video.hdr;
    let note = match (is_edited, is_hdr) {
        (true, _) => t!("share.edited"),
        (false, true) => t!("share.hdr"),
        (false, false) => t!("share.older_devices"),
    };
    let suggested = if is_hdr { Quality::Original } else { suggested };
    let offered = Quality::ALL.into_iter().filter(|quality| !is_hdr || *quality == suggested);
    let choices = offered
        .map(|quality| Choice {
            id: quality.id().to_owned(),
            label: quality.label().to_owned(),
            destructive: false,
            suggested: quality == suggested,
            detail: Some(quality.detail(entry)),
        })
        .collect();
    let does = Does::Picks { choices, note: Some(note.to_owned()) };
    entry_of(SHARE_LINK, t!("menu.share_link"), does)
}
