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
//!
//! No log and no error names a link.

use backspin::prelude::*;
use backspin::storage::{self, Published, Quality};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::service::{self, token};
use crate::{Cloud, Known, look, name_of, short_digest};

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
}

/// What a link made here was made of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Made {
    published: Published,
    /// The size of the clip's video then: another one is another video.
    bytes: u64,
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

    /// Whether its page still has the clip's words.
    fn has_words_of(&self, clip: &Clip) -> bool {
        let Some(made) = &self.made else { return true };
        made.words == digest_of(&page_of(&made.published, clip))
    }
}

impl Links {
    fn of(&self, account: &str, clip: ClipId) -> Option<&Link> {
        self.0.iter().find(|link| link.account == account && link.clip == Some(clip))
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

/// Asks the service for the links and looks for the clips of those made elsewhere.
pub async fn refresh(links: Saved<Links>, account: String) -> Result {
    let ids = |own: &Links| own.0.iter().map(|link| link.id.clone()).collect::<Vec<_>>();
    let before = links.read(ids);
    let rows = service::shares().await?;
    links.update(|own| own.take(&account, &before, rows));
    let lost = |own: &Links| {
        let lost = own.0.iter().filter(|link| link.account == account && link.clip.is_none());
        lost.map(|link| link.video.clone()).collect::<Vec<_>>()
    };
    let videos = links.read(lost);
    if videos.is_empty() {
        return Ok(());
    }
    let found = storage::clips_of(videos).await?;
    links.update(|own| {
        for link in own.0.iter_mut().filter(|link| link.clip.is_none()) {
            link.clip = found.iter().find(|(video, _)| *video == link.video).map(|(_, clip)| *clip);
        }
    });
    Ok(())
}

impl Cloud {
    /// The account whose links count: the one signed in.
    fn sharer(&self) -> Option<Known> {
        Some(self.known.get()).filter(|known| token().is_set() && !known.email.is_empty())
    }

    pub(crate) fn link_entries(&self, clips: &[Clip]) -> Vec<Entry> {
        let ([clip], Some(known)) = (clips, self.sharer()) else { return Vec::new() };
        let link = self.links.read(|own| own.of(&name_of(&known.email), clip.id).cloned());
        let share = |label: &str| {
            let quality = |(name, quality)| entry(name, Self::share.with((clip.id, quality)));
            let all = [
                ("Original quality", Quality::Original),
                ("High", Quality::High),
                ("Balanced", Quality::Balanced),
                ("Small", Quality::Small),
            ];
            submenu(label, all.map(quality)).icon(Icon::LINK_SIMPLE)
        };
        let copy = |link: &Link| {
            let own = entry("Copy link", Self::copy_link.with(clip.id)).icon(Icon::LINK_SIMPLE);
            if link.is_blocked {
                own.disabled("This link was blocked and does not play")
            } else {
                own
            }
        };
        let is_making = self.making.read(|making| making.contains(&clip.id));
        let can_make = known.can_share && !is_making;
        let current = link.as_ref().filter(|link| link.plays(clip));
        let stop = link.is_some().then(|| entry("Stop sharing", Self::stop_sharing.with(clip.id)));
        let mut entries: Vec<Entry> = Vec::new();
        entries.extend(current.filter(|_| known.can_share).map(copy));
        entries.extend((can_make && current.is_none()).then(|| share("Share link")));
        entries.extend(stop);
        entries.extend((can_make && current.is_some()).then(|| share("Share again")));
        entries
    }

    pub(crate) fn link_badge(&self, clip: &Clip) -> Option<CardFace> {
        let account = name_of(&self.sharer()?.email);
        let is_blocked = self.links.read(|own| Some(own.of(&account, clip.id)?.is_blocked))?;
        let hint =
            if is_blocked { "Its link was blocked" } else { "Anyone with its link can watch it" };
        Some(CardFace::new().badge(badge(Icon::LINK_SIMPLE).hint(hint)))
    }

    async fn share(&self, (id, quality): (ClipId, Quality)) -> Result {
        let (Some(known), Some(clip)) = (self.sharer(), clips::get(id)) else { return Ok(()) };
        if self.making.read(|making| making.contains(&id)) {
            return Err(Error::new("A link to this clip is being made"));
        }
        self.making.update(|making| making.push(id));
        let _making = Making(self.making.clone(), id);
        let job = jobs::start(format!("Link to {}", title_of(&clip)));
        let published = storage::publish(id, quality).progress(&job).await?;
        let (url, old) = match self.publish(&known, published.clone(), id).await {
            Ok(made) => made,
            Err(error) => {
                storage::discard(&published);
                return Err(error);
            }
        };
        app::copy(&url);
        if let Some(old) = old {
            self.end(&old).await?;
        }
        app::tell("Link copied. Anyone with it can watch the clip.");
        // What was made for the link takes space.
        spawn(look(self.known.clone()));
        Ok(())
    }

    /// Tells the service of the link and writes it down: its address, and the link it replaces,
    /// which is the caller's to end.
    async fn publish(
        &self,
        known: &Known,
        published: Published,
        id: ClipId,
    ) -> Result<(String, Option<Link>)> {
        // As the clip is now: making the files may have taken a while.
        let clip = clips::get(id).ok_or_else(|| Error::new("The clip is gone"))?;
        let page = page_of(&published, &clip);
        let words = digest_of(&page);
        let made = match service::share(page).await {
            Err(error) if error.kind() == Some(FaultKind::NotAllowed) => {
                // The plan is another one than this PC knows.
                spawn(look(self.known.clone()));
                return Err(error);
            }
            made => made?,
        };
        let account = name_of(&known.email);
        let old = self.links.read(|own| own.of(&account, id).cloned());
        let video = published.video.clone();
        let link = Link {
            account: account.clone(),
            id: made.id.clone(),
            url: made.url.clone(),
            video,
            is_blocked: false,
            clip: Some(id),
            made: Some(Made { published, bytes: clip.bytes, words }),
        };
        self.links.update(|own| {
            own.0.retain(|link| link.id != made.id);
            own.0.push(link);
        });
        Ok((made.url, old.filter(|old| old.id != made.id)))
    }

    async fn copy_link(&self, id: ClipId) -> Result {
        let Some(known) = self.sharer() else { return Ok(()) };
        let link = self.links.read(|own| own.of(&name_of(&known.email), id).cloned());
        let (Some(link), Some(clip)) = (link, clips::get(id)) else { return Ok(()) };
        app::copy(&link.url);
        let made = link.made.as_ref().filter(|_| !link.has_words_of(&clip));
        if let Some(made) = made {
            match self.publish(&known, made.published.clone(), id).await {
                Ok((url, old)) => {
                    if url != link.url {
                        app::copy(&url);
                    }
                    if let Some(old) = old {
                        self.end(&old).await?;
                    }
                }
                Err(error) => {
                    app::tell(format!("Link copied. Its page shows the earlier details: {error}"));
                    return Ok(());
                }
            }
        }
        app::tell("Link copied");
        Ok(())
    }

    async fn stop_sharing(&self, id: ClipId) -> Result {
        let Some(known) = self.sharer() else { return Ok(()) };
        let link = self.links.read(|own| own.of(&name_of(&known.email), id).cloned());
        let Some(link) = link else { return Ok(()) };
        self.end(&link).await?;
        app::tell("The link works no more. Your clip stays.");
        Ok(())
    }

    /// Ends `link` at the service; the app deletes the files only it had.
    async fn end(&self, link: &Link) -> Result {
        match service::unshare(&link.id).await {
            Err(error) if error.kind() != Some(FaultKind::Missing) => {
                return Err(error).context("The link still works");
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
}

/// A clip whose link is being made, until this goes.
struct Making(State<Vec<ClipId>>, ClipId);

impl Drop for Making {
    fn drop(&mut self) {
        self.0.update(|making| making.retain(|own| *own != self.1));
    }
}

fn cut(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

fn title_of(clip: &Clip) -> String {
    let title = cut(&clip.title, TITLE);
    if title.is_empty() { "Clip".to_owned() } else { title }
}

/// The figure the page draws for a moment, by the service's names.
fn mark_of(moment: &Moment) -> &'static str {
    match moment.kind.as_str() {
        "bookmark" => "ribbon",
        _ if moment.is("kill") => "diamond",
        _ => "plain",
    }
}

/// What the service is told of a link: the files it plays and the clip's words. Nothing else of the
/// user or this PC goes along: no path, no account, no tag.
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
        "title": title_of(clip),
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

    /// The whole of what leaves this PC for a link, as the service takes it.
    #[test]
    fn a_page_tells_the_clips_words_its_file_and_nothing_else() {
        let moment = |kind: &str, label: &str, count, at| Moment {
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
        let renamed = Clip { title: "Another".to_owned(), ..clip.clone() };
        let digest = |clip| digest_of(&page_of(&published, clip));
        assert_ne!(digest(&clip), digest(&renamed));
    }
}
