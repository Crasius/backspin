//! Public links to clips. The app makes the files a link plays and brings them to the service
//! (`backspin::storage::publish`); this part makes the link itself and knows which clip has which.
//!
//! - **By hand alone.** No link is made, and nothing is prepared or sent for one, unless the user
//!   picked it in the clip's menu.
//! - **One link a clip.** A clip that was edited is another video than its link plays: the menu
//!   offers to share it anew, which ends the old link once the new one works.
//! - **The words on the page** (title, game, moments) are those of the moment it was made. When they
//!   changed since, "Copy link" tells the service first; the link is copied also when that fails.
//! - **A link made on another PC** is known from the service's list by the file it plays: a clip
//!   whose copy that file is has it.
//! - **A plan without links** leaves "Stop sharing", so a link can always be ended.
//! - **Nobody could stop the link of a clip that is gone**, so every link of a clip ends before its
//!   copy is deleted, and the copy stays while one may still work ([`Cloud::end_links_of`]).
//! - **"Stop making the link"** ends the work at once while the app makes the files. Once the service
//!   is asked for the link its answer is waited for, and the link it made ends ([`Cloud::unmake`]):
//!   nobody is told that there is no link before that is so.
//!
//! No log and no error names a link.

use std::cell::Cell;
use std::rc::Rc;

use backspin::prelude::*;
use backspin::storage::{self, Making, MakingStep, Plays, Published, Quality};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Cloud;
use crate::account::{Seen, short_digest};
use crate::page::{QUALITIES, name_of as name_of_quality};
use crate::service;

/// The service's own bounds, in characters and moments.
const TITLE: usize = 120;
const WORD: usize = 80;
const MOMENTS: usize = 500;

/// The links this PC knows, of every account that was signed in here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Links(Vec<Link>);

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Link {
    /// Whose it is, as the copies name them.
    account: String,
    id: String,
    url: String,
    /// The file it plays.
    video: String,
    /// The service blocked it.
    is_blocked: bool,
    /// None for one of another PC whose clip is not here.
    clip: Option<ClipId>,
    /// None for one of another PC.
    made: Option<Made>,
    /// The library was looked through for its clip in this run.
    #[serde(skip)]
    is_looked_for: bool,
}

/// What a link made here was made of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Made {
    published: Published,
    /// The size of the clip's video then: another one is another video.
    bytes: u64,
    /// What add-ons drew over the clip ([`Plays::layers`]).
    layers: String,
    /// The words the page has ([`digest_of`]).
    words: String,
}

/// Without the address: whoever has it can watch the clip.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link").field("clip", &self.clip).finish_non_exhaustive()
    }
}

impl Link {
    /// Whether it plays the clip as it is now.
    fn plays(&self, clip: &Clip) -> bool {
        self.made.as_ref().is_none_or(|made| made.bytes == clip.bytes)
    }

    /// Whether it shows what add-ons draw over the clip now; what one made elsewhere shows is not
    /// known.
    fn has_layers(&self, layers: &str) -> bool {
        self.made.as_ref().is_none_or(|made| made.layers == layers)
    }

    /// Whether its page still has the clip's words, which are these in English.
    fn has_words_of(&self, clip: &Clip) -> bool {
        let Some(made) = &self.made else { return true };
        made.words == digest_of(&page_of(&made.published, clip))
    }
}

impl Links {
    fn of(&self, account: &str, clip: ClipId) -> Option<&Link> {
        self.0.iter().find(|link| link.account == account && link.clip == Some(clip))
    }

    /// The link of `account` that plays the file `video`.
    fn playing(&self, account: &str, video: &str) -> Option<&Link> {
        self.0.iter().find(|link| link.account == account && link.video == video)
    }

    /// Whether there is a link of `account`.
    pub fn has_any(&self, account: &str) -> bool {
        self.0.iter().any(|link| link.account == account)
    }

    /// The files the links of `account` play and show.
    pub fn files(&self, account: &str) -> Vec<String> {
        let own = self.0.iter().filter(|link| link.account == account);
        own.flat_map(|link| match &link.made {
            Some(made) => made.published.files(),
            None => vec![link.video.clone()],
        })
        .collect()
    }

    /// The files of the links of `account` whose clip nobody looked for in this run yet.
    fn unplaced(&mut self, account: &str) -> Vec<String> {
        let lost = self.0.iter_mut().filter(|link| link.account == account && link.clip.is_none());
        let new = lost.filter(|link| !link.is_looked_for);
        let videos = new.map(|link| {
            link.is_looked_for = true;
            link.video.clone()
        });
        videos.collect()
    }

    /// The clip `clip` plays from the file `video`, as a link made elsewhere does.
    fn place(&mut self, video: &str, clip: ClipId) {
        let lost = self.0.iter_mut().find(|link| link.clip.is_none() && link.video == video);
        if let Some(link) = lost {
            link.clip = Some(clip);
        }
    }

    /// The service's list; only a link that was there `before` it was asked for can be gone.
    fn take(&mut self, account: &str, before: &[String], rows: Vec<service::Share>) {
        let is_gone = |link: &Link| {
            link.account == account
                && before.contains(&link.id)
                && !rows.iter().any(|row| row.id == link.id)
        };
        self.0.retain(|link| !is_gone(link));
        for row in rows {
            match self.0.iter_mut().find(|link| link.id == row.id) {
                Some(link) => (link.url, link.is_blocked) = (row.url, row.is_blocked),
                None => self.0.push(Link {
                    account: account.to_owned(),
                    id: row.id,
                    url: row.url,
                    video: row.video,
                    is_blocked: row.is_blocked,
                    ..Link::default()
                }),
            }
        }
    }
}

/// Asks the service for the links.
async fn list(links: &Saved<Links>, account: &str) -> Result {
    let ids = |own: &Links| own.0.iter().map(|link| link.id.clone()).collect::<Vec<_>>();
    let before = links.read(ids);
    let rows = service::shares().await?;
    links.update(|own| own.take(account, &before, rows));
    Ok(())
}

/// Asks the service for the links and looks for the clips of those made elsewhere.
pub async fn refresh(links: Saved<Links>, account: String) -> Result {
    list(&links, &account).await?;
    let mut videos = Vec::new();
    links.update(|own| videos = own.unplaced(&account));
    if videos.is_empty() {
        return Ok(());
    }
    let found = storage::clips_of(videos).await?;
    links.update(|own| {
        for (video, clip) in &found {
            own.place(video, *clip);
        }
    });
    Ok(())
}

/// A link that is being made.
#[derive(Clone)]
pub struct Sharing {
    clip: ClipId,
    task: Task,
    step: Step,
    /// The user wants no link any more, and the service is being asked for it.
    is_stopped: bool,
}

/// What the making of a link is at.
#[derive(Clone, Copy)]
enum Step {
    Begun,
    /// The app makes and uploads its files.
    Files(Making),
    /// The service makes it: the last step of so many.
    Link(u8),
}

/// How the link of a clip stands to the clip as it is now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum About {
    /// None yet; a new one plays the clip as recorded.
    New,
    /// None yet; a new one has in its picture what add-ons draw over the clip.
    ShowsLayers,
    /// It plays the clip as it is shown.
    Current,
    /// It plays the video before an edit.
    Edited,
    /// It plays this video with something else drawn over it, or nothing.
    OtherLayers,
}

impl About {
    fn of(link: Option<&Link>, clip: &Clip, layers: &str) -> Self {
        match link {
            None if layers.is_empty() => Self::New,
            None => Self::ShowsLayers,
            Some(link) if !link.plays(clip) => Self::Edited,
            Some(link) if link.has_layers(layers) => Self::Current,
            Some(_) => Self::OtherLayers,
        }
    }

    /// What a new link does to the one the clip has, or what it plays.
    fn note(self) -> &'static str {
        match self {
            Self::Edited => t!("share.edited"),
            Self::OtherLayers => t!("share.other_overlay"),
            Self::ShowsLayers => t!("share.shows_overlay"),
            Self::New | Self::Current => t!("share.older_devices"),
        }
    }
}

impl Cloud {
    /// The account whose links count, the one signed in, and what is known of it.
    fn sharer(&self) -> Option<(String, Seen)> {
        let known = self.known.get();
        let seen = known.of_user()?.clone();
        Some((known.account, seen))
    }

    fn link_of(&self, account: &str, clip: ClipId) -> Option<Link> {
        self.links.read(|own| own.of(account, clip).cloned())
    }

    pub(crate) fn link_entries(&self, clips: &[Clip]) -> Vec<Entry> {
        let ([clip], Some((account, seen))) = (clips, self.sharer()) else { return Vec::new() };
        let can_share = seen.account.can_share();
        let is_stopped = self.making_of(clip.id).map(|own| own.is_stopped);
        let is_making = is_stopped.is_some();
        let link = self.link_of(&account, clip.id);
        let plays = storage::plays(clip.id, &account);
        let about = About::of(link.as_ref(), clip, &plays.layers);
        let current = link.as_ref().filter(|_| about != About::Edited);
        let share = || self.share_entry(clip.id, about, &plays);
        let copy = |link: &Link| {
            let own = entry(t!("menu.copy_link"), Self::copy_link.with(clip.id));
            if link.is_blocked { own.disabled(t!("link.blocked")) } else { own }
        };
        let can_make = can_share && !is_making;
        let first = match current {
            Some(link) => can_share.then(|| copy(link)),
            None => can_make.then(share),
        };
        let stop = |_: &Link| entry(t!("menu.stop_sharing"), Self::stop_sharing.with(clip.id));
        let can_halt = is_stopped == Some(false);
        let halt = can_halt.then(|| entry(t!("menu.stop_link"), Self::stop_making.with(clip.id)));
        // Last, so that the entries before it keep their places.
        let again = (can_make && about == About::OtherLayers).then(share);
        halt.into_iter().chain(first).chain(link.as_ref().map(stop)).chain(again).collect()
    }

    /// "Share link", which shares in the quality of the settings, with every quality beside it.
    fn share_entry(&self, clip: ClipId, about: About, plays: &Plays) -> Entry {
        let suggested = self.sharing.read(|sharing| sharing.quality);
        let quality = |quality: Quality| {
            entry(name_of_quality(quality), Self::share.with((clip, quality)))
                .detail(plays.comes_to.of(quality))
                .checked(quality == suggested)
        };
        let label = match about {
            About::OtherLayers => t!("menu.share_again"),
            _ => t!("menu.share_link"),
        };
        let own = entry(label, Self::share.with((clip, suggested)))
            .variants(QUALITIES.map(quality))
            .note(about.note());
        if plays.is_reached { own } else { own.disabled(t!("link.out_of_reach")) }
    }

    /// The steps of a link that is being made, else the mark of one the clip has. While the clip's
    /// own upload waits for its turn the app says why, and this says nothing.
    pub(crate) fn link_badge(&self, clip: &Clip) -> Option<CardFace> {
        if let Some(Sharing { step, .. }) = self.making_of(clip.id) {
            if matches!(step, Step::Files(Making { does: MakingStep::Held, .. })) {
                return None;
            }
            return Some(CardFace::new().badge(mark_of_step(step)));
        }
        let (account, _) = self.sharer()?;
        let is_blocked = self.links.read(|own| Some(own.of(&account, clip.id)?.is_blocked))?;
        let own = badge(Icon::LINK_SIMPLE);
        Some(CardFace::new().badge(if is_blocked {
            own.long_text(t!("card.blocked")).hint(t!("card.blocked_long")).tone(Tone::Warning)
        } else {
            own.long_text(t!("card.shared")).hint(t!("card.shared_long")).tone(Tone::Accent)
        }))
    }

    /// The link to `clip` that is being made.
    fn making_of(&self, clip: ClipId) -> Option<Sharing> {
        self.making.read(|all| all.iter().find(|own| own.clip == clip).cloned())
    }

    fn share(&self, (clip, quality): (ClipId, Quality)) {
        if self.making_of(clip).is_some() {
            app::note(t!("link.being_made"));
            return;
        }
        let task = spawn(self.clone().make(clip, quality));
        let own = Sharing { clip, task, step: Step::Begun, is_stopped: false };
        self.making.update(|all| all.push(own));
    }

    fn stop_making(&self, clip: ClipId) {
        match self.making_of(clip) {
            // `make` hears of it and says what came of it (module doc).
            Some(Sharing { step: Step::Link(_), .. }) => {
                self.change_making(clip, |own| own.is_stopped = true);
            }
            Some(own) => {
                own.task.stop();
                app::note(t!("making.stopped"));
            }
            None => {}
        }
    }

    fn is_stopped(&self, clip: ClipId) -> bool {
        self.making_of(clip).is_some_and(|own| own.is_stopped)
    }

    fn change_making(&self, clip: ClipId, change: impl FnOnce(&mut Sharing)) {
        self.making.update(|all| {
            if let Some(own) = all.iter_mut().find(|own| own.clip == clip) {
                change(own);
            }
        });
    }

    fn is_at(&self, clip: ClipId, step: Step) {
        self.change_making(clip, |own| own.step = step);
    }

    async fn make(self, clip: ClipId, quality: Quality) -> Result {
        let _shown = Shown(self.making.clone(), clip);
        let Some((account, seen)) = self.sharer() else {
            return Err(Error::new(t!("link.signed_out")));
        };
        if !seen.account.can_share() {
            return Err(Error::new(t!("link.not_allowed")));
        }
        let (own, steps) = (self.clone(), Rc::new(Cell::new(1)));
        let count = Rc::clone(&steps);
        let made = storage::publish(clip, quality).progress(move |making| {
            count.set(making.of);
            own.is_at(clip, Step::Files(making));
        });
        // The service has two words: the clip as recorded, and a copy that plays everywhere.
        let is_encoded = quality != Quality::Original;
        let made = made.await?;
        let published = Published { is_encoded: made.is_encoded || is_encoded, ..made };
        self.is_at(clip, Step::Link(steps.get()));
        let linked = self.link_to(&account, clip, published.clone()).await;
        let came_of_it = if self.is_stopped(clip) {
            self.unmake(&account, &published.video).await
        } else {
            linked.map(|url| copied(t!("link.shared"), url))
        };
        if self.links.read(|own| own.playing(&account, &published.video).is_none()) {
            storage::discard(&published);
        }
        // What was made for the link takes space.
        self.look();
        came_of_it
    }

    /// The user stopped a link the service may have made: once this is `Ok` there is none.
    async fn unmake(&self, account: &str, video: &str) -> Result {
        let made = || self.links.read(|own| own.playing(account, video).cloned());
        if made().is_none() {
            // Whether it was made before its answer was lost only the service knows.
            let listed = list(&self.links, account).await;
            listed.map_err(|error| Error::new(t!("link.unsure", error = error.to_string())))?;
        }
        if let Some(link) = made() {
            self.end(&link).await?;
        }
        app::note(t!("making.stopped"));
        Ok(())
    }

    /// The link that plays `published` for the clip, which takes the place of the one it has.
    async fn link_to(&self, account: &str, clip: ClipId, published: Published) -> Result<String> {
        // One the edit left behind (module doc).
        if let Some(old) = self.link_of(account, clip).filter(|old| old.video != published.video) {
            self.end(&old).await?;
        }
        if self.is_stopped(clip) {
            return Err(Error::new(t!("making.stopped")));
        }
        self.publish(account, clip, published).await.map_err(|error| {
            if error.is(FaultKind::NotAllowed) {
                // The plan is another one than this PC knows.
                self.look();
                return Error::new(t!("link.not_allowed_none"));
            }
            Error::new(t!("link.not_made", error = error.to_string()))
        })
    }

    /// Tells the service of the link and the clip's words and writes it down; its address.
    async fn publish(&self, account: &str, id: ClipId, published: Published) -> Result<String> {
        let clip = clips::get(id).ok_or_else(|| Error::new(t!("why.no_clip")))?;
        // As the clip is now: making the files may have taken a while.
        let plays = storage::plays(id, account);
        let page = page_of(&published, &plays.in_english);
        let words = digest_of(&page);
        let made = service::share(page).await?;
        let (video, layers) = (published.video.clone(), plays.layers);
        let link = Link {
            account: account.to_owned(),
            id: made.id,
            url: made.url.clone(),
            video,
            is_blocked: false,
            clip: Some(id),
            made: Some(Made { published, bytes: clip.bytes, layers, words }),
            is_looked_for: false,
        };
        self.links.update(|own| {
            own.0.retain(|old| old.id != link.id);
            own.0.push(link);
        });
        Ok(made.url)
    }

    /// Copies the known address at once; one whose page has other words tells the service first
    /// (module doc).
    async fn copy_link(&self, id: ClipId) -> Result {
        let Some((account, _)) = self.sharer() else {
            return Err(Error::new(t!("link.signed_out")));
        };
        let link = self.link_of(&account, id).ok_or_else(|| Error::new(t!("link.none")))?;
        let plays = storage::plays(id, &account);
        let made = link.made.as_ref().filter(|_| !link.has_words_of(&plays.in_english));
        let Some(made) = made else {
            copied(t!("link.copied"), link.url);
            return Ok(());
        };
        match self.publish_words(&account, id, made).await {
            Ok(url) => copied(t!("link.copied"), url),
            Err(error) if error.is(FaultKind::NotAllowed) => {
                self.look();
                return Err(Error::new(t!("link.not_allowed")));
            }
            Err(error) => {
                copied(&t!("link.copied_stale", error = error.to_string()), link.url);
            }
        }
        Ok(())
    }

    /// Has the page of a link say what the clip is called now. What it shows stays as it was made.
    async fn publish_words(&self, account: &str, id: ClipId, made: &Made) -> Result<String> {
        let url = self.publish(account, id, made.published.clone()).await?;
        self.links.update(|own| {
            let link = own.0.iter_mut().rfind(|link| link.clip == Some(id) && link.url == url);
            if let Some(now) = link.and_then(|link| link.made.as_mut()) {
                now.layers.clone_from(&made.layers);
            }
        });
        Ok(url)
    }

    async fn stop_sharing(&self, id: ClipId) -> Result {
        let Some((account, _)) = self.sharer() else {
            return Err(Error::new(t!("link.signed_out")));
        };
        let link = self.link_of(&account, id).ok_or_else(|| Error::new(t!("link.none")))?;
        self.end(&link).await?;
        app::tell(t!("link.ended"));
        // The files made for it go, which frees space.
        self.look();
        Ok(())
    }

    /// Ends `link` at the service; the app deletes the files only it had.
    async fn end(&self, link: &Link) -> Result {
        match service::unshare(&link.id).await {
            Err(error) if !error.is(FaultKind::Missing) => {
                return Err(Error::new(t!("link.still_works", error = error.to_string())));
            }
            Ok(()) | Err(_) => {}
        }
        self.links.update(|own| own.0.retain(|own| own.id != link.id));
        Ok(())
    }

    /// The user deletes the file `object`: a link that plays it ends first.
    pub(crate) async fn end_link_of(&self, object: &str) -> Result {
        let link = self.links.read(|own| own.0.iter().find(|link| link.video == object).cloned());
        match link {
            Some(link) => self.end(&link).await,
            None => Ok(()),
        }
    }

    /// The user deletes the copy `object` of `clip`: its links end first, whatever they play, and
    /// one that is being made comes to nothing. An error keeps the copy (module doc).
    pub(crate) async fn end_links_of(&self, clip: ClipId, object: &str) -> Result {
        self.stop_making(clip);
        if self.making_of(clip).is_some() {
            return Err(Error::of(FaultKind::Busy, t!("link.being_made")));
        }
        let account = self.known.read(|known| known.account.clone());
        let is_of_clip = |link: &&Link| {
            link.account == account && (link.clip == Some(clip) || link.video == object)
        };
        let links: Vec<Link> =
            self.links.read(|own| own.0.iter().filter(is_of_clip).cloned().collect());
        for link in &links {
            self.end(link).await?;
        }
        Ok(())
    }
}

/// A link that is being made and shown as such, until this goes.
struct Shown(State<Vec<Sharing>>, ClipId);

impl Drop for Shown {
    fn drop(&mut self) {
        self.0.update(|all| all.retain(|own| own.clip != self.1));
    }
}

/// Puts the address on the clipboard and says so, with a button that opens it.
fn copied(said: &str, url: String) {
    app::copy(&url);
    app::tell_and_open(said, Target::Url(url));
}

/// The step on the clip's card: "Re-encoding 42 %", and in whole words where there is room.
fn mark_of_step(step: Step) -> Badge {
    let (icon, short, long, part, steps) = match step {
        Step::Begun => (
            Icon::LINK_SIMPLE,
            t!("making.begun"),
            t!("making.begun_long").to_owned(),
            None,
            (1, 1),
        ),
        Step::Link(of) | Step::Files(Making { does: MakingStep::Linking, of, .. }) => {
            let long = t!("making.link_long", at = of, of);
            (Icon::LINK_SIMPLE, t!("making.link"), long, None, (of, of))
        }
        Step::Files(Making { does, at, of, part }) => {
            let (icon, short, long) = match does {
                MakingStep::Downloading => {
                    (Icon::ARROW_DOWN, t!("making.download"), t!("making.download_long", at, of))
                }
                MakingStep::Encoding => {
                    (Icon::FILM_STRIP, t!("making.encode"), t!("making.encode_long", at, of))
                }
                MakingStep::Uploading => {
                    (Icon::ARROW_UP, t!("making.upload"), t!("making.upload_long", at, of))
                }
                // Those that are no step of their own are drawn before this.
                MakingStep::Preparing
                | MakingStep::Held
                | MakingStep::Linking
                | MakingStep::Newer => {
                    (Icon::FILM_STRIP, t!("making.prepare"), t!("making.prepare_long", at, of))
                }
            };
            (icon, short, long, Some(part), (at, of))
        }
    };
    let said = |words: &str, joint: &str| match part {
        // Never 100 before the end.
        Some(part) => format!("{words}{joint}{} %", (part.clamp(0.0, 1.0) * 100.0).floor()),
        None => words.to_owned(),
    };
    let long = said(&long, ": ");
    let own = badge(icon).text(said(short, " ")).long_text(&long).hint(long);
    own.progress(part.unwrap_or(0.0)).step(steps.0, steps.1)
}

fn cut(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

/// The figure the page draws for a moment: the clip's own, by the service's names.
fn mark_of(moment: &Moment) -> &str {
    let own = moment.icon.as_ref().and_then(|icon| icon.0.strip_prefix("mark_"));
    own.unwrap_or("plain")
}

/// What the service is told of a link: the files it plays and the clip's words, which are English
/// as the page is. Nothing else of the user or this PC goes along: no path, no account, no tag.
fn page_of(published: &Published, clip: &Clip) -> Value {
    let word = |name: &str| clip.session.get(name).map(|value| cut(value, WORD));
    // The ones a user reads on the timeline: no count of a streak.
    let own = |moment: &&Moment| {
        moment.count == 0 && moment.at >= Span::default() && moment.at <= published.length
    };
    let mut moments: Vec<&Moment> = clip.moments.iter().filter(own).collect();
    moments.sort_by_key(|moment| moment.at);
    let moment = |moment: &Moment| {
        json!({
            "atMs": moment.at.millis(),
            "name": cut(&moment.label, WORD),
            "mark": mark_of(moment),
        })
    };
    json!({
        "objectId": published.video,
        "posterId": published.picture,
        "previewId": published.preview,
        "previewCount": published.previews,
        "quality": if published.is_encoded { "everywhere" } else { "raw" },
        "lengthMs": published.length.millis(),
        "width": published.width,
        "height": published.height,
        "fps": published.fps,
        "codecs": published.codecs,
        "title": cut(&clip.title, TITLE),
        "game": cut(&clip.game_name, WORD),
        "map": word("map"),
        "mode": word("mode").or_else(|| word("scenario")),
        "moments": moments.into_iter().take(MOMENTS).map(moment).collect::<Vec<_>>(),
    })
}

/// A name for a page, to tell whether the service has it already.
fn digest_of(page: &Value) -> String {
    short_digest(page.to_string().as_bytes())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn row(id: &str, video: &str) -> service::Share {
        let url = format!("https://example.com/s/{id}");
        service::Share { id: id.to_owned(), url, video: video.to_owned(), is_blocked: false }
    }

    fn link(account: &str, id: &str, clip: u128, video: &str) -> Link {
        Link {
            account: account.to_owned(),
            id: id.to_owned(),
            video: video.to_owned(),
            clip: Some(ClipId(clip)),
            made: Some(Made::default()),
            ..Link::default()
        }
    }

    /// A link the service no longer lists goes with its files, one made while the list was on its
    /// way stays, one made on another PC is found by the clip's copy; all of it after a restart.
    #[test]
    fn the_services_list_decides_what_was_there_before_it_was_asked() {
        const ACCOUNT: &str = "account-1";
        let mut book =
            Links(vec![link(ACCOUNT, "old", 1, "file-1"), link(ACCOUNT, "kept", 2, "file-2")]);
        let before = ["old".to_owned(), "kept".to_owned()];
        book.0.push(link(ACCOUNT, "new", 3, "file-3"));
        let blocked = service::Share { is_blocked: true, ..row("kept", "file-2") };
        book.take(ACCOUNT, &before, vec![blocked, row("elsewhere", "copy-4")]);

        let mut book: Links = serde_json::from_value(json!(book)).unwrap();
        let found = |book: &Links, clip| {
            book.of(ACCOUNT, ClipId(clip)).map(|link| (link.id.clone(), link.is_blocked))
        };
        assert_eq!(found(&book, 1), None);
        assert_eq!(found(&book, 2), Some(("kept".to_owned(), true)));
        assert_eq!(found(&book, 3), Some(("new".to_owned(), false)));
        assert_eq!(book.unplaced(ACCOUNT), ["copy-4"], "its clip is looked for once");
        assert_eq!(book.unplaced(ACCOUNT), Vec::<String>::new());
        book.place("copy-4", ClipId(4));
        assert_eq!(found(&book, 4), Some(("elsewhere".to_owned(), false)));
        assert!(!book.files(ACCOUNT).contains(&"file-1".to_owned()), "the app deletes it");
        assert!(!book.has_any("account-2"));
    }

    /// The whole of what leaves this PC for a link, as the service takes it.
    #[test]
    fn a_link_tells_the_clips_words_its_file_and_nothing_else() {
        let moment = |kind: &str, label: &str, count, at| Moment {
            icon: Some(Icon(if kind == "kill" { "mark_diamond" } else { "mark_ribbon" }.into())),
            kind: kind.to_owned(),
            label: label.to_owned(),
            count,
            at: millis(at),
            ..Moment::default()
        };
        let session = [("map", "Nuke"), ("scenario", "Run")];
        let session: BTreeMap<_, _> =
            session.map(|(name, value)| (name.to_owned(), value.to_owned())).into();
        let clip = Clip {
            title: " An ace ".to_owned(),
            game_name: "G".repeat(200),
            tags: vec!["private".to_owned()],
            session,
            moments: vec![
                moment("kill", "Kill", 0, 5000),
                moment("bookmark", "Bookmark", 0, 1200),
                moment("multi", "3 kills", 3, 5000),
                moment("kill", "Kill", 0, 9900),
            ],
            ..Clip::default()
        };
        let published = Published {
            video: "o".to_owned(),
            preview: Some("p".to_owned()),
            previews: 20,
            length: millis(9000),
            width: 2560,
            height: 1440,
            fps: 120.0,
            codecs: "av01.0.13M.08, mp4a.40.2".to_owned(),
            ..Published::default()
        };
        let wanted = json!({ "objectId": "o", "posterId": null, "previewId": "p",
            "previewCount": 20, "quality": "raw", "title": "An ace", "game": "G".repeat(80),
            "map": "Nuke", "mode": "Run", "lengthMs": 9000, "width": 2560, "height": 1440,
            "fps": 120.0, "codecs": "av01.0.13M.08, mp4a.40.2",
            "moments": [{ "atMs": 1200, "name": "Bookmark", "mark": "ribbon" },
                        { "atMs": 5000, "name": "Kill", "mark": "diamond" }] });
        assert_eq!(page_of(&published, &clip), wanted);
    }

    #[test]
    fn words_past_the_services_bounds_are_cut_and_a_rename_is_another_digest() {
        let clip = Clip { title: "An ace".to_owned(), ..Clip::default() };
        let page = |clip: &Clip| page_of(&Published::default(), clip);
        let before = digest_of(&page(&clip));
        assert_eq!(before, digest_of(&page(&clip)));
        let long = Clip { title: "ä".repeat(200), game_name: "G".repeat(200), ..clip };
        let long = page(&long);
        assert_eq!(long["title"].as_str().map(|title| title.chars().count()), Some(120));
        assert_eq!(long["game"].as_str().map(str::len), Some(80));
        assert_ne!(before, digest_of(&long));
    }
}
