//! Public links to clips. The app makes the files a link plays and brings them to the service
//! (`backspin::storage::publish`); this part knows which clip has which link, and `making` makes one.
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
//! - **A link that ended stays ended**, whatever an answer says that was asked for before.
//! - **Nobody could stop the link of a clip that is gone**, so every link of a clip ends before its
//!   copy is deleted, and the copy stays while one may still work ([`Cloud::end_links_of`]).
//!
//! No log and no error names a link.

use backspin::prelude::*;
use backspin::storage::{self, Plays, Published, Quality};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Cloud;
use crate::account::short_digest;
use crate::making::NewLink;
use crate::page::{QUALITIES, quality_name};
use crate::service;

/// The service's bounds, in characters and moments.
const LONGEST_TITLE: usize = 120;
const LONGEST_WORD: usize = 80;
const MOST_MOMENTS: usize = 500;

/// The links this PC knows, of every account that was signed in here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Links(Vec<Link>);

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    /// Whose it is, as the copies name them.
    account: String,
    id: String,
    url: String,
    /// The file it plays.
    pub video: String,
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
    pub fn playing(&self, account: &str, video: &str) -> Option<&Link> {
        self.0.iter().find(|link| link.account == account && link.video == video)
    }

    /// Whether there is a link of `account`.
    pub fn has_any(&self, account: &str) -> bool {
        self.0.iter().any(|link| link.account == account)
    }

    fn ids(&self) -> Vec<String> {
        self.0.iter().map(|link| link.id.clone()).collect()
    }

    /// The files the links of `account` play and show.
    pub fn files(&self, account: &str) -> Vec<String> {
        let links = self.0.iter().filter(|link| link.account == account);
        let files = links.flat_map(|link| match &link.made {
            Some(made) => made.published.files(),
            None => vec![link.video.clone()],
        });
        files.collect()
    }

    /// The files of the links of `account` whose clip nobody looked for in this run yet.
    fn unplaced(&mut self, account: &str) -> Vec<String> {
        let is_unplaced = |link: &&mut Link| {
            link.account == account && link.clip.is_none() && !link.is_looked_for
        };
        let videos = self.0.iter_mut().filter(is_unplaced).map(|link| {
            link.is_looked_for = true;
            link.video.clone()
        });
        videos.collect()
    }

    /// The clip `clip` plays from the file `video`, as a link made elsewhere does.
    fn place(&mut self, video: &str, clip: ClipId) {
        let unplaced = self.0.iter_mut().find(|link| link.clip.is_none() && link.video == video);
        if let Some(link) = unplaced {
            link.clip = Some(clip);
        }
    }

    /// The service's list; only a link that was there `before` it was asked for can be gone, and one that
    /// ended here since does not come back.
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
                None if before.contains(&row.id) => {}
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
pub async fn list(links: &Saved<Links>, account: &str) -> Result {
    let ids_before = links.read(Links::ids);
    let rows = service::shares().await?;
    links.update(|links| links.take(account, &ids_before, rows));
    Ok(())
}

/// Asks the service for the links and looks for the clips of those made elsewhere.
pub async fn refresh(links: Saved<Links>, account: String) -> Result {
    list(&links, &account).await?;
    let mut videos = Vec::new();
    links.update(|links| videos = links.unplaced(&account));
    if videos.is_empty() {
        return Ok(());
    }
    let clips_by_video = storage::clips_of(videos).await?;
    links.update(|links| {
        for (video, clip) in &clips_by_video {
            links.place(video, *clip);
        }
    });
    Ok(())
}

/// Who is signed in, for what concerns links.
pub struct Sharer {
    pub account: String,
    /// The plan includes links.
    pub can_share: bool,
}

/// How the link of a clip stands to the clip as it is now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkState {
    /// None yet; a new one plays the clip as recorded.
    New,
    /// None yet; a new one has in its picture what add-ons draw over the clip.
    NewWithLayers,
    /// It plays the clip as it is shown.
    Current,
    /// It plays the video before an edit.
    Edited,
    /// It plays this video with something else drawn over it, or nothing.
    OtherLayers,
}

impl LinkState {
    fn of(link: Option<&Link>, clip: &Clip, layers: &str) -> Self {
        match link {
            None if layers.is_empty() => Self::New,
            None => Self::NewWithLayers,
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
            Self::NewWithLayers => t!("share.shows_overlay"),
            Self::New | Self::Current => t!("share.older_devices"),
        }
    }
}

/// What the menu and the card of a clip show of its link.
impl Cloud {
    pub(crate) fn link_entries(&self, clips: &[Clip]) -> Vec<Entry> {
        let ([clip], Some(sharer)) = (clips, self.sharer()) else { return Vec::new() };
        let link = self.link_of(&sharer.account, clip.id);
        let plays = storage::plays(clip.id, &sharer.account);
        let link_state = LinkState::of(link.as_ref(), clip, &plays.layers);
        let in_making = self.link_in_making(clip.id);
        let can_make = sharer.can_share && in_making.is_none();

        let mut entries = Vec::new();
        if in_making.is_some_and(|in_making| !in_making.is_stopped) {
            entries.push(entry(t!("menu.stop_link"), Self::stop_making.with(clip.id)));
        }
        match &link {
            Some(link) if link_state != LinkState::Edited => {
                entries.extend(sharer.can_share.then(|| copy_entry(clip.id, link)));
            }
            _ => entries.extend(can_make.then(|| self.share_entry(clip.id, link_state, &plays))),
        }
        if link.is_some() {
            entries.push(entry(t!("menu.stop_sharing"), Self::stop_sharing.with(clip.id)));
        }
        // Last, so that the entries before it keep their places.
        if can_make && link_state == LinkState::OtherLayers {
            entries.push(self.share_entry(clip.id, link_state, &plays));
        }
        entries
    }

    /// "Share link", which shares in the quality of the settings, with every quality beside it.
    fn share_entry(&self, clip: ClipId, link_state: LinkState, plays: &Plays) -> Entry {
        let suggested = self.sharing.read(|sharing| sharing.quality);
        let quality_entry = |quality: Quality| {
            entry(quality_name(quality), Self::share.with(NewLink { clip, quality }))
                .detail(plays.comes_to.of(quality))
                .checked(quality == suggested)
        };
        let label = if link_state == LinkState::OtherLayers {
            t!("menu.share_again")
        } else {
            t!("menu.share_link")
        };
        let share_entry = entry(label, Self::share.with(NewLink { clip, quality: suggested }))
            .variants(QUALITIES.map(quality_entry))
            .note(link_state.note());
        if plays.is_reached { share_entry } else { share_entry.disabled(t!("link.out_of_reach")) }
    }

    /// The steps of a link that is being made, else the mark of one the clip has.
    pub(crate) fn link_badge(&self, clip: &Clip) -> Option<CardFace> {
        if let Some(in_making) = self.link_in_making(clip.id) {
            return in_making.badge().map(|badge| CardFace::new().badge(badge));
        }
        let account = self.sharer()?.account;
        let is_blocked = self.links.read(|links| Some(links.of(&account, clip.id)?.is_blocked))?;
        let link_badge = badge(Icon::LINK_SIMPLE);
        Some(CardFace::new().badge(if is_blocked {
            link_badge
                .long_text(t!("card.blocked"))
                .hint(t!("card.blocked_long"))
                .tone(Tone::Warning)
        } else {
            link_badge.long_text(t!("card.shared")).hint(t!("card.shared_long")).tone(Tone::Accent)
        }))
    }

    pub(crate) fn sharer(&self) -> Option<Sharer> {
        let known = self.known.get();
        let can_share = known.of_user()?.account.can_share();
        Some(Sharer { account: known.account, can_share })
    }

    pub(crate) fn link_of(&self, account: &str, clip: ClipId) -> Option<Link> {
        self.links.read(|links| links.of(account, clip).cloned())
    }
}

/// What the user does with a link there is, and how it ends.
impl Cloud {
    /// Tells the service of the link and the clip's words and writes it down; its address.
    pub(crate) async fn publish(
        &self,
        account: &str,
        id: ClipId,
        published: Published,
    ) -> Result<String> {
        let clip = clips::get(id).ok_or_else(|| Error::new(t!("why.no_clip")))?;
        // As the clip is now: making the files may have taken a while.
        let plays = storage::plays(id, account);
        let page = page_of(&published, &plays.in_english);
        let words = digest_of(&page);
        let ids_before = self.links.read(Links::ids);
        let shared = service::share(page).await?;
        if ids_before.contains(&shared.id) && !self.links.read(Links::ids).contains(&shared.id) {
            // It ended meanwhile (module doc).
            return Err(Error::new(t!("link.none")));
        }
        let link = Link {
            account: account.to_owned(),
            id: shared.id,
            url: shared.url.clone(),
            video: published.video.clone(),
            is_blocked: false,
            clip: Some(id),
            made: Some(Made { published, bytes: clip.bytes, layers: plays.layers, words }),
            is_looked_for: false,
        };
        self.links.update(|links| {
            links.0.retain(|old_link| old_link.id != link.id);
            links.0.push(link);
        });
        Ok(shared.url)
    }

    /// Copies the known address at once; one whose page has other words tells the service first
    /// (module doc).
    async fn copy_link(&self, id: ClipId) -> Result {
        let Some(Sharer { account, .. }) = self.sharer() else {
            return Err(Error::new(t!("link.signed_out")));
        };
        let link = self.link_of(&account, id).ok_or_else(|| Error::new(t!("link.none")))?;
        let plays = storage::plays(id, &account);
        let outdated = link.made.as_ref().filter(|_| !link.has_words_of(&plays.in_english));
        let Some(made) = outdated else {
            copy_url(t!("link.copied"), link.url);
            return Ok(());
        };
        let published = self.publish_words(&account, id, made).await;
        if self.link_of(&account, id).is_none() {
            return Err(Error::new(t!("link.none")));
        }
        match published {
            Ok(url) => copy_url(t!("link.copied"), url),
            Err(error) if error.is(FaultKind::NotAllowed) => {
                self.read_account();
                return Err(Error::new(t!("link.not_allowed")));
            }
            Err(error) => {
                copy_url(&t!("link.copied_stale", error = error.to_string()), link.url);
            }
        }
        Ok(())
    }

    /// Has the page of a link say what the clip is called now. What it shows stays as it was made.
    async fn publish_words(&self, account: &str, id: ClipId, made: &Made) -> Result<String> {
        let url = self.publish(account, id, made.published.clone()).await?;
        self.links.update(|links| {
            let link = links.0.iter_mut().rfind(|link| link.clip == Some(id) && link.url == url);
            if let Some(made_now) = link.and_then(|link| link.made.as_mut()) {
                made_now.layers.clone_from(&made.layers);
            }
        });
        Ok(url)
    }

    async fn stop_sharing(&self, id: ClipId) -> Result {
        let Some(Sharer { account, .. }) = self.sharer() else {
            return Err(Error::new(t!("link.signed_out")));
        };
        let link = self.link_of(&account, id).ok_or_else(|| Error::new(t!("link.none")))?;
        self.end(&link).await?;
        app::tell(t!("link.ended"));
        // The files made for it go, which frees space.
        self.read_account();
        Ok(())
    }

    /// Ends `link` at the service; the app deletes the files only it had.
    pub(crate) async fn end(&self, link: &Link) -> Result {
        match service::unshare(&link.id).await {
            Err(error) if !error.is(FaultKind::Missing) => {
                return Err(Error::new(t!("link.still_works", error = error.to_string())));
            }
            Ok(()) | Err(_) => {}
        }
        self.links.update(|links| links.0.retain(|kept| kept.id != link.id));
        Ok(())
    }

    /// The user deletes the file `object`: a link that plays it ends first.
    pub(crate) async fn end_link_of(&self, object: &str) -> Result {
        let link =
            self.links.read(|links| links.0.iter().find(|link| link.video == object).cloned());
        match link {
            Some(link) => self.end(&link).await,
            None => Ok(()),
        }
    }

    /// The user deletes the copy `object` of `clip`: its links end first, whatever they play, and
    /// one that is being made comes to nothing. An error keeps the copy (module doc).
    pub(crate) async fn end_links_of(&self, clip: ClipId, object: &str) -> Result {
        self.stop_making(clip);
        if self.link_in_making(clip).is_some() {
            return Err(Error::of(FaultKind::Busy, t!("link.being_made")));
        }
        let account = self.known.read(|known| known.account.clone());
        let is_of_clip = |link: &&Link| {
            link.account == account && (link.clip == Some(clip) || link.video == object)
        };
        let links: Vec<Link> =
            self.links.read(|links| links.0.iter().filter(is_of_clip).cloned().collect());
        for link in &links {
            self.end(link).await?;
        }
        Ok(())
    }
}

fn copy_entry(clip: ClipId, link: &Link) -> Entry {
    let copy_entry = entry(t!("menu.copy_link"), Cloud::copy_link.with(clip));
    if link.is_blocked { copy_entry.disabled(t!("link.blocked")) } else { copy_entry }
}

/// Puts the address on the clipboard and says so, with a button that opens it.
pub fn copy_url(said: &str, url: String) {
    app::copy(&url);
    app::tell_and_open(said, Target::Url(url));
}

fn cut(text: &str, longest: usize) -> String {
    text.trim().chars().take(longest).collect()
}

/// The figure the page draws for a moment: the clip's own, by the service's names.
fn mark_of(moment: &Moment) -> &str {
    let mark = moment.icon.as_ref().and_then(|icon| icon.0.strip_prefix("mark_"));
    mark.unwrap_or("plain")
}

/// What the service is told of a link: the files it plays and the clip's words, which are English
/// as the page is. Nothing else of the user or this PC goes along: no path, no account, no tag.
fn page_of(published: &Published, clip: &Clip) -> Value {
    let word = |name: &str| clip.session.get(name).map(|value| cut(value, LONGEST_WORD));
    // The ones a user reads on the timeline: no count of a streak.
    let is_on_timeline = |moment: &&Moment| {
        moment.count == 0 && moment.at >= Span::default() && moment.at <= published.length
    };
    let mut moments: Vec<&Moment> = clip.moments.iter().filter(is_on_timeline).collect();
    moments.sort_by_key(|moment| moment.at);
    let described = |moment: &Moment| {
        json!({
            "atMs": moment.at.millis(),
            "name": cut(&moment.label, LONGEST_WORD),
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
        "title": cut(&clip.title, LONGEST_TITLE),
        "game": cut(&clip.game_name, LONGEST_WORD),
        "map": word("map"),
        "mode": word("mode").or_else(|| word("scenario")),
        "moments": moments.into_iter().take(MOST_MOMENTS).map(described).collect::<Vec<_>>(),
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
