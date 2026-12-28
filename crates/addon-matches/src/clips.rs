//! The library's clips as the add-on needs them, and what it says of each: a clip belongs to a
//! match read from its game ([`crate::told`]), else, when it states its map, to one told by the
//! clips themselves ([`crate::sessions`]).

use bsp_i18n::t;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use bsp_addon::message::action::{Action, Choice, Does};
use bsp_addon::message::slot::{Group, MAX_SLOTS, Portrait, SlotLine, Tone};
use bsp_addon::message::{ClipOffer, ClipSlot};
use bsp_model::clip::{AudioTrackKind, ClipKind, FacetKind, PartMark, Sidecar, VideoInfo, streaks};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime, utc_offset_minutes};
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, settings_file};
use serde::Serialize;

use crate::build::Build;
use crate::card::Card;
use crate::jobs::Work;
use crate::montage::{Cut, Source};
use crate::prefs::{Library, Menu};
use crate::sessions::Session;
use crate::told::{Known, Told};
use crate::{cs2, feeds, montage, play, sessions, sheet};

/// The menu entry that makes a match's video.
pub const MONTAGE: &str = "montage";
/// The end of a play's title.
const PLAY_TITLE: &str = ", play of the game";
/// The menu entry that makes the match's play of the game.
pub const PLAY: &str = "play";
/// The menu entry that makes a video of the day's matches.
pub const DAY: &str = "day";
/// The menu entry that makes a copy without the microphone's noise.
pub const CLEAN_VOICE: &str = "clean_voice";
/// The menu entry that sends the clip to the user's Discord channel.
pub const DISCORD: &str = "discord";
/// The menu entry that opens the sheet with a QR code.
pub const PHONE: &str = "phone";
/// The most bytes of slots handed over at once (our own bound, under the pipe's 1 MiB a message).
pub const LARGEST: usize = 960 * 1024;
/// When a day of play ends, in milliseconds after midnight (our own): a night counts to the
/// evening before.
const DAY_ENDS: i64 = 5 * 3_600_000;
/// The bytes of a feed's name in its slot.
const FEED_KEY: usize = r#""feed":"#.len();
/// The bytes of a group's pictures' name.
pub const PICTURES_KEY: usize = r#""pictures":"#.len();

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A clip of the library.
pub struct Clip {
    pub id: String,
    pub video: PathBuf,
    /// A time inside its match ([`moment`]); `None` when it is not known.
    pub played: Option<i64>,
    /// The match its game's clips tell, for a clip that states its map.
    pub session: Option<Arc<Session>>,
    pub sidecar: Sidecar,
}

/// The clips of the library under `paths`.
pub fn scan(paths: &AppPaths) -> Vec<Clip> {
    let storage = settings_file::load(paths).settings.storage;
    let scan = library::scan(&paths.clone().with_storage(&storage));
    let made = |entry: &ClipEntry| {
        let sidecar = &entry.sidecar;
        let made = Made {
            kind: sidecar.kind,
            created: sidecar.created.as_unix_millis(),
            length: sidecar.duration.as_millis(),
            source: sidecar.source_clip,
        };
        (entry.id, made)
    };
    let made: HashMap<ClipId, Made> = scan.entries.iter().map(made).collect();
    // An edit was not played when it was made: it follows the clip it comes from.
    let is_played = |entry: &&ClipEntry| {
        entry.sidecar.source_clip.is_none() && entry.sidecar.kind != ClipKind::Export
    };
    let played: Vec<&ClipEntry> = scan.entries.iter().filter(is_played).collect();
    let sidecars: Vec<&Sidecar> = played.iter().map(|entry| &entry.sidecar).collect();
    let ids = played.iter().map(|entry| entry.id);
    let sessions: HashMap<ClipId, Option<Arc<Session>>> =
        ids.zip(sessions::of(&sidecars)).collect();
    let session = |id| sessions.get(&root(id, &made)?).cloned().flatten();
    let clip = |entry: ClipEntry| Clip {
        id: entry.id.to_string(),
        played: moment(entry.id, &made),
        session: session(entry.id),
        video: entry.video_path,
        sidecar: entry.sidecar,
    };
    scan.entries.into_iter().map(clip).collect()
}

/// What a clip's file says of when it was made. Times are in milliseconds.
struct Made {
    kind: ClipKind,
    created: i64,
    length: i64,
    source: Option<ClipId>,
}

/// The clip the recorder saved that the clip `id` was made from, over every edit between them;
/// itself for a clip that is no edit, `None` when that one is gone.
fn root(mut id: ClipId, made: &HashMap<ClipId, Made>) -> Option<ClipId> {
    // At most every clip once: a circle in the files ends.
    for _ in 0..made.len() {
        let clip = made.get(&id)?;
        match clip.source {
            Some(source) => id = source,
            None => return (clip.kind != ClipKind::Export).then_some(id),
        }
    }
    None
}

/// A time inside the match the clip `id` shows, since the Unix epoch: when a clip was saved, the
/// middle of a recording (it keeps its start, which may lie on the loading screen), and for an
/// edit that of the clip it was made from ([`root`]).
fn moment(id: ClipId, made: &HashMap<ClipId, Made>) -> Option<i64> {
    let clip = made.get(&root(id, made)?)?;
    let is_recording = clip.kind == ClipKind::Recording;
    Some(if is_recording { clip.created + clip.length / 2 } else { clip.created })
}

impl Clip {
    /// Whether the clip is a play of the game: by the title it was given.
    pub fn is_play(&self) -> bool {
        self.sidecar.kind == ClipKind::Export
            && self.sidecar.title.as_deref().is_some_and(|title| title.ends_with(PLAY_TITLE))
    }

    /// The match read from its game that it is from.
    pub fn told(&self, known: &Known) -> Option<Told> {
        let at = |at| known.at(self.sidecar.game.as_str(), at);
        let told = at(self.played?)?;
        // A video of a day's matches is of none of them.
        let is_of = |part: &PartMark| {
            at(part.played.as_unix_millis()).is_none_or(|of| of.group.id == told.group.id)
        };
        self.sidecar.parts.iter().all(is_of).then_some(told)
    }

    /// When its first frame was played, in milliseconds since the Unix epoch; `None` for an edit,
    /// which does not say.
    fn began(&self) -> Option<i64> {
        let created = self.sidecar.created.as_unix_millis();
        let is_recording = self.sidecar.kind == ClipKind::Recording;
        let length = if is_recording { 0 } else { self.sidecar.duration.as_millis() };
        (!self.is_edit()).then_some(created - length)
    }

    /// When the picture at `at` was played, in milliseconds since the Unix epoch; `None` for an
    /// edit that does not state its parts.
    pub fn wall(&self, at: TimeSpan) -> Option<i64> {
        let of_part = self.sidecar.played(at).map(WallTime::as_unix_millis);
        of_part.or_else(|| Some(self.began()? + at.as_millis()))
    }

    pub fn is_edit(&self) -> bool {
        self.sidecar.source_clip.is_some() || self.sidecar.kind == ClipKind::Export
    }

    fn source(&self) -> Source {
        Source { video: self.video.clone(), sidecar: self.sidecar.clone() }
    }

    /// What to call it: its match, else its game.
    fn name(&self, known: &Known) -> String {
        self.told(known).map_or_else(|| self.sidecar.game_name.clone(), |told| told.label)
    }

    fn has_microphone(&self) -> bool {
        self.sidecar.audio.iter().any(|track| track.kind == AudioTrackKind::Microphone)
    }
}

/// The match of `clip` as the library's wall groups by it.
fn group(clip: &Clip, known: &Known) -> Option<Group> {
    if let Some(told) = clip.told(known) {
        return Some(told.group);
    }
    let session = clip.session.as_ref()?;
    Some(Group {
        id: format!("{} {} {}", clip.sidecar.game.as_str(), session.title, session.started),
        at: session.started,
        title: session.title.clone(),
        result: None,
        // The game told no score here, so this counts what the clips show.
        details: t!("clips.recorded", kills = session.kills),
        pictures: Vec::new(),
    })
}

/// The recorder's own clips whose match `is_wanted` and whose video is here, with their match.
fn of_matches<'a>(
    clips: &'a [Clip],
    known: &Known,
    is_wanted: impl Fn(&Clip, &Group) -> bool,
) -> Vec<(&'a Clip, Group)> {
    let clips = clips.iter().filter(|clip| !clip.is_edit());
    let with_match = clips.filter_map(|clip| Some((clip, group(clip, known)?)));
    with_match.filter(|(clip, group)| is_wanted(clip, group) && clip.video.exists()).collect()
}

/// A highlights video of the match `id`; `None` when its clips hold fewer than two parts to join.
pub fn highlights(id: &str, clips: &[Clip], known: &Known, cut: &Cut) -> Option<Work> {
    let here = of_matches(clips, known, |_, group| group.id == id);
    let title = format!("{} highlights", here.first()?.1.title);
    let sources: Vec<Source> = here.iter().map(|(clip, _)| clip.source()).collect();
    let is_video = montage::plan(&sources, cut).len() > 1;
    is_video.then_some(Work::Highlights { title, sources, cut: *cut })
}

/// The play of the game of the match `id`; `None` when its clips hold no kill.
pub fn play(id: &str, clips: &[Clip], known: &Known) -> Option<Work> {
    let here = of_matches(clips, known, |_, group| group.id == id);
    let feeds = feeds::of_clips(clips, known);
    let runs_of = |(clip, _): &(&Clip, Group)| match feeds.get(clip.id.as_str()) {
        // What the game counted, where it told.
        Some(feed) => feeds::runs_of(feed),
        None => streaks::of_clip(&clip.sidecar).iter().map(|run| (run.at, run.kills)).collect(),
    };
    let runs: Vec<Vec<play::Run>> = here.iter().map(runs_of).collect();
    let sources: Vec<Source> = here.iter().map(|(clip, _)| clip.source()).collect();
    let play = play::pick(&sources, &runs)?;
    let (clip, group) = here.get(play.source)?;
    let ends = |run: &&streaks::Run| run.at >= play.start && run.at < play.end;
    let run = match clip.sidecar.game.as_str() {
        _ if play.run < 2 => "",
        // The game's own word is still to come: better none than a wrong one.
        _ if feeds::is_due(clip, known) => "",
        game if game != cs2::GAME.id => streaks::league_name(play.run),
        _ => {
            let runs = streaks::of_clip(&clip.sidecar);
            runs.iter().filter(ends).max_by_key(|run| run.kills).map_or("", |run| run.name)
        }
    };
    // A team has five players: more kills in a row happen only where they come back.
    let run = if play.run > 5 { t!("play.streak", kills = play.run) } else { run.to_owned() };
    let of_match = known.card(clip.sidecar.game.as_str(), clip.played?);
    // A match told by its clips alone has only what they state.
    let of_match = of_match.unwrap_or_else(|| {
        let facet = |kind| clip.sidecar.facets.iter().find(|facet| facet.kind == kind);
        match facet(FacetKind::Map).filter(|_| clip.sidecar.game.as_str() == cs2::GAME.id) {
            Some(map) => {
                let mode = facet(FacetKind::Mode).map(|mode| mode.value.as_str());
                Card { title: group.details.clone(), ..known.on_map(&map.value, mode) }
            }
            None => Card { name: group.title.clone(), ..Card::default() },
        }
    });
    let mut card = Card { run: run.trim_end_matches('!').to_owned(), ..of_match };
    if play.run < 2 {
        card.run = parts(play.shown(&clip.sidecar));
        let damage = feeds::build_of(clip, known).and_then(|(build, _)| build.damage());
        card.damage = damage.unwrap_or_default();
    }
    Some(Work::Play {
        title: format!("{}{PLAY_TITLE}", group.title),
        source: Box::new(clip.source()),
        play,
        card: Box::new(card),
    })
}

/// "1 kill and 3 assists".
fn parts((kills, assists): (usize, usize)) -> String {
    t!("play.parts", kills, assists, both = kills > 0 && assists > 0)
}

/// The day of play the match `group` began on.
fn day(group: &Group) -> i64 {
    let local = WallTime::from_unix_millis(group.at).with_offset_minutes(utc_offset_minutes());
    (local.as_unix_millis() - DAY_ENDS).div_euclid(86_400_000)
}

/// A video of the best of every match of the game of `clip` on its day; `None` with only one
/// match to show.
fn best_of_day(clip: &Clip, clips: &[Clip], known: &Known, cut: &Cut) -> Option<Work> {
    // Twice as long as a match's (our own).
    let cut = Cut { longest: cut.longest.saturating_mul(2), ..*cut };
    let of_day = day(&group(clip, known)?);
    let game = &clip.sidecar.game;
    let mut here =
        of_matches(clips, known, |clip, group| clip.sidecar.game == *game && day(group) == of_day);
    // Only equal pictures join: the ones most kills have.
    let kills = |of: &VideoInfo| {
        let alike = here.iter().filter(|(clip, _)| clip.sidecar.video == *of);
        alike.map(|(clip, _)| sessions::kills(&clip.sidecar)).sum::<usize>()
    };
    let video = here.iter().map(|(clip, _)| clip.sidecar.video).max_by_key(kills)?;
    here.retain(|(clip, _)| clip.sidecar.video == video);
    let sources: Vec<Source> = here.iter().map(|(clip, _)| clip.source()).collect();
    let moments = montage::plan(&sources, &cut);
    let shown = moments.iter().filter_map(|moment| Some(here.get(moment.source)?.1.id.as_str()));
    if shown.collect::<HashSet<_>>().len() < 2 {
        return None;
    }
    let date = WallTime::from_unix_millis(of_day * 86_400_000).to_civil();
    let month = MONTHS.get(usize::from(date.month) - 1)?;
    let title = format!("{}, best of {} {month}", clip.sidecar.game_name, date.day);
    Some(Work::Highlights { title, sources, cut })
}

/// What the menu entry `action` on the clip `id` does; why it cannot, in the user's words.
pub fn work(
    action: &str,
    id: &str,
    clips: &[Clip],
    known: &Known,
    cut: &Cut,
) -> Result<Work, String> {
    let clip = clips.iter().find(|clip| clip.id == id).ok_or(t!("clips.gone"))?;
    match action {
        MONTAGE => {
            let video = group(clip, known).and_then(|of| highlights(&of.id, clips, known, cut));
            Ok(video.ok_or(t!("clips.few_kills"))?)
        }
        PLAY => {
            let video = group(clip, known).and_then(|of| play(&of.id, clips, known));
            Ok(video.ok_or(t!("clips.no_kill"))?)
        }
        DAY => Ok(best_of_day(clip, clips, known, cut).ok_or(t!("clips.one_match"))?),
        CLEAN_VOICE => {
            let name = clip.sidecar.title.clone().unwrap_or_else(|| clip.name(known));
            Ok(Work::CleanVoice {
                source: Box::new(clip.source()),
                title: format!("{name}, clean voice"),
            })
        }
        DISCORD => Ok(Work::Discord { video: clip.video.clone(), words: clip.name(known) }),
        _ => Err(t!("clips.not_offered").to_owned()),
    }
}

/// The video of the clip `id` and what a phone calls it.
pub fn for_phone(id: &str, clips: &[Clip], known: &Known) -> Option<(PathBuf, String)> {
    let clip = clips.iter().find(|clip| clip.id == id).filter(|clip| clip.video.exists())?;
    Some((clip.video.clone(), clip.name(known)))
}

/// What the menus depend on beside the clips.
#[derive(Clone, Copy, Debug, Default)]
pub struct Desktop {
    /// Another job runs ([`crate::jobs`]).
    pub is_working: bool,
    /// The user set a Discord channel.
    pub has_channel: bool,
    /// The entries the user wants.
    pub menu: Menu,
    /// How a video would be cut.
    pub cut: Cut,
}

/// The entries in the menu of the clip `id`: its match, the videos of it and its day, a copy with
/// a clean microphone and the way to Discord, each where it applies.
pub fn offer(id: &str, clips: &[Clip], known: &Known, desktop: Desktop) -> ClipOffer {
    let nothing = || ClipOffer { clip: id.to_owned(), actions: Vec::new() };
    let Some(clip) = clips.iter().find(|clip| clip.id == id) else { return nothing() };
    let Desktop { menu, cut, .. } = desktop;
    let copies = clip.told(known).filter(|_| menu.copy).map(|told| {
        let of = |other: &&Clip| other.told(known).is_some_and(|of| of.group.id == told.group.id);
        let count = clips.iter().filter(of).filter(|clip| clip.video.exists()).count();
        let details = &told.group.details;
        let text = t!("clips.about", match = &told.label, details, count);
        let sentence = Some(t!("clips.copied", text = &text));
        action("copy_match", told.label, None, Does::CopiesText { sentence, text })
    });
    let busy = || desktop.is_working.then(|| t!("clips.busy").to_owned());
    let of = group(clip, known);
    let runs = |id: &str, label: &str| action(id, label.to_owned(), busy(), Does::Runs);
    let video = of.as_ref().filter(|_| menu.highlights);
    let video = video.and_then(|of| highlights(&of.id, clips, known, &cut));
    let video = video.map(|_| runs(MONTAGE, t!("menu.highlights")));
    let is_shown = |of: &Group| {
        let here = of_matches(clips, known, |_, group| group.id == of.id);
        here.iter().any(|(clip, _)| {
            clip.sidecar.markers.iter().any(|mark| sessions::is_part(&clip.sidecar, &mark.kind))
        })
    };
    let play = of.filter(|of| menu.play && is_shown(of)).map(|_| runs(PLAY, t!("menu.play")));
    let day = menu.day.then(|| best_of_day(clip, clips, known, &cut)).flatten();
    let day = day.map(|_| runs(DAY, t!("menu.day")));
    let is_here = clip.video.exists();
    let clean = (menu.clean && is_here && clip.has_microphone())
        .then(|| action(CLEAN_VOICE, t!("menu.clean").to_owned(), busy(), Does::Runs));
    let discord = (is_here && desktop.has_channel).then(|| {
        let send = Choice {
            id: "send".to_owned(),
            label: t!("discord.send").to_owned(),
            destructive: false,
            suggested: false,
            detail: None,
        };
        let asks = Does::Confirms {
            title: t!("discord.ask").to_owned(),
            text: t!("discord.who").to_owned(),
            choices: vec![send],
        };
        action(DISCORD, t!("menu.discord").to_owned(), busy(), asks)
    });
    let phone = (menu.phone && is_here).then(|| {
        let opens = Does::OpensSheet { view: sheet::VIEW.to_owned() };
        action(PHONE, t!("menu.phone").to_owned(), None, opens)
    });
    let actions = [copies, video, play, day, clean, phone, discord].into_iter().flatten().collect();
    ClipOffer { clip: id.to_owned(), actions }
}

fn action(id: &str, label: String, disabled: Option<String>, does: Does) -> Action {
    Action { id: id.to_owned(), label, icon: None, disabled, does }
}

/// The match of every clip that has one, and what is known of it that `shown` wants, the newest
/// clips first.
pub fn slots(clips: &[Clip], known: &Known, shown: Library) -> Vec<ClipSlot> {
    let mut feeds = if shown.kills { feeds::of_clips(clips, known) } else { HashMap::new() };
    // By the match's group; a match without clips here is not read.
    let mut builds: HashMap<String, Option<(Build, &std::path::Path)>> = HashMap::new();
    let slot = |clip: &Clip| {
        let mut group = group(clip, known)?;
        let build = builds.entry(group.id.clone()).or_insert_with(|| feeds::build_of(clip, known));
        if let Some(damage) =
            build.as_ref().filter(|_| shown.damage).and_then(|(build, _)| build.damage())
        {
            group.details = format!("{}, {damage}", group.details);
        }
        let told = clip.told(known).filter(|_| shown.line);
        let line =
            told.as_ref().map(|told| SlotLine { text: told.label.clone(), tone: Tone::Neutral });
        let portrait = told
            .and_then(|told| Some(Portrait { file: told.picture?, words: told.beside_picture }));
        Some(ClipSlot {
            clip: clip.id.clone(),
            badge: None,
            line,
            progress: None,
            phase: None,
            rate: None,
            portrait,
            group: shown.group.then_some(group),
            feed: None,
        })
    };
    let mut clips: Vec<&Clip> = clips.iter().collect();
    clips.sort_by_key(|clip| std::cmp::Reverse(clip.sidecar.created));
    let mut left = LARGEST;
    let mut fits = |part: usize| left.checked_sub(part).map(|rest| left = rest).is_some();
    let mut slots: Vec<ClipSlot> = clips
        .into_iter()
        .filter_map(slot)
        .take(MAX_SLOTS)
        .take_while(|slot| fits(size(slot)))
        .collect();
    // One clip carries its match's pictures for all.
    for group in slots.iter_mut().filter(|_| shown.items).filter_map(|slot| slot.group.as_mut()) {
        let Some((build, folder)) = builds.remove(&group.id).flatten() else { continue };
        let pictures = build.pictures(folder);
        if fits(size(&pictures) + PICTURES_KEY) {
            group.pictures = pictures;
        }
    }
    // The kills are the largest part and only an extra: they get the room the matches leave.
    for slot in &mut slots {
        let Some(feed) = feeds.remove(slot.clip.as_str()) else { continue };
        if !fits(size(&feed) + FEED_KEY) {
            break;
        }
        slot.feed = Some(Arc::new(feed));
    }
    slots
}

/// The bytes of `part` and the comma after it in a message.
pub fn size(part: &impl Serialize) -> usize {
    serde_json::to_vec(part).map_or(usize::MAX / 2, |json| json.len() + 1)
}

#[cfg(test)]
mod tests {
    use bsp_addon::message::action::Does;
    use bsp_model::clip::PartMark;

    use super::*;
    use crate::matches::Match;

    const LEAGUE: &str = "league-of-legends";

    fn library(name: &str) -> (PathBuf, Vec<Clip>, Known) {
        let folder = std::env::temp_dir().join(format!("bsp-clips-{}-{name}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        std::fs::create_dir_all(&folder).unwrap();
        let clip = |id: &str, played: Option<i64>| {
            let video = folder.join(id);
            std::fs::write(&video, "").unwrap();
            let sidecar = sessions::tests::clip(LEAGUE, None, played.unwrap_or_default(), &[]);
            Clip { id: id.to_owned(), video, played, session: None, sidecar }
        };
        let mut clips = vec![
            clip("a", Some(100_000)),
            clip("b", Some(200_000)),
            clip("deleted", Some(210_000)),
            clip("other game", None),
            clip("older", Some(-900_000)),
        ];
        std::fs::remove_file(folder.join("deleted")).unwrap();
        clips.rotate_left(1);
        let mut known = Known::open(&folder.join("matches"));
        let found = Match {
            started: 0,
            ended: 600_000,
            champion: "Ahri".to_owned(),
            kills: 5,
            deaths: 1,
            assists: 7,
            mode: "CHERRY".to_owned(),
            seconds: 600,
            won: Some(true),
            place: Some(2),
            confirmed: true,
            champion_id: Some(103),
            game: Some((7, 1)),
            queue: None,
        };
        known.league.join(vec![found]).unwrap();
        (folder, clips, known)
    }

    #[test]
    fn a_clips_menu_names_its_match_and_copies_it() {
        let (folder, clips, known) = library("menu");
        let offer = |id: &str| super::offer(id, &clips, &known, Desktop::default()).actions;
        let [action, phone] = offer("a").try_into().expect("two entries");
        assert_eq!(action.label, "Ahri 5/1/7, 2nd place");
        let Does::CopiesText { text, .. } = action.does else { panic!("{:?}", action.does) };
        assert_eq!(text, "Ahri 5/1/7, 2nd place. Arena, 10 min. 2 clips from this match.");
        assert_eq!(phone.does, Does::OpensSheet { view: sheet::VIEW.to_owned() });
        let only_phone = [phone];
        assert_eq!(offer("other game"), only_phone);
        assert_eq!(offer("older"), only_phone, "no match is known for it");
        assert_eq!(offer("unknown"), []);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_clip_with_a_match_has_its_line() {
        let (folder, clips, known) = library("slots");
        let slots = slots(&clips, &known, Library::default());
        assert_eq!(slots.len(), 3);
        assert!(slots.iter().all(|slot| slot.phase.is_none() && slot.badge.is_none()));
        assert_eq!(slots[0].line.as_ref().unwrap().text, "Ahri 5/1/7, 2nd place");
        assert_eq!(slots[0].portrait, None, "its picture is not here");
        let group = slots[0].group.clone().unwrap();
        assert_eq!((group.title.as_str(), group.details.as_str()), ("Ahri 5/1/7", "Arena, 10 min"));
        let result = group.result.unwrap();
        assert_eq!((result.text.as_str(), result.tone), ("2nd place", Tone::Good));
        let portraits = folder.join("matches").join("portraits");
        std::fs::create_dir_all(&portraits).unwrap();
        std::fs::write(portraits.join("103.png"), "").unwrap();
        let portrait =
            super::slots(&clips, &known, Library::default())[0].portrait.clone().unwrap();
        assert_eq!(
            (portrait.file, portrait.words.as_str()),
            (portraits.join("103.png"), "5/1/7 2nd place")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Two clips of one match with its kills copied, and an edit of the first.
    #[test]
    #[expect(clippy::too_many_lines, reason = "one case after another on the same clip")]
    fn a_clip_tells_whom_its_kills_hit() {
        let (folder, mut clips, known) = library("feed");
        let at = folder.join("matches").join("feeds");
        std::fs::create_dir_all(&at).unwrap();
        let fight = |at, victim| {
            let mut fight = feeds::tests::fight("kill", at, victim);
            fight.assists = vec![99];
            fight
        };
        let names = [(1, "Twitch"), (2, "Ashe"), (3, "Jinx"), (99, "Lux")];
        let feed = feeds::Feed {
            names: names.map(|(id, name)| (id, name.to_owned())).into(),
            fights: vec![fight(35_000, 2), fight(39_020, 3), fight(135_000, 2)],
            build: None,
        };
        std::fs::write(at.join("7.json"), serde_json::to_vec(&feed).unwrap()).unwrap();
        // They were saved at 100 s and 200 s, the game began at 40 s.
        let kills =
            |saved, markers: &[(&str, i64)]| sessions::tests::clip(LEAGUE, None, saved, markers);
        let joined = Clip {
            id: "joined".to_owned(),
            video: folder.join("a"),
            played: Some(100_000),
            session: None,
            sidecar: clips[0].sidecar.clone(),
        };
        clips.push(joined);
        for clip in &mut clips {
            match clip.id.as_str() {
                "a" => clip.sidecar = kills(100, &[("kill", 5), ("kill", 9)]),
                "b" => clip.sidecar = kills(200, &[("kill", 5)]),
                "deleted" => {
                    clip.sidecar = kills(900, &[("kill", 1), ("kill", 5)]);
                    clip.sidecar.kind = ClipKind::Export;
                }
                "joined" => {
                    // The second kill of the match, then the last one, minutes later.
                    clip.sidecar = kills(950, &[("kill", 3), ("kill", 8)]);
                    clip.sidecar.kind = ClipKind::Export;
                    let part = |at, played| PartMark {
                        at: TimeSpan::from_secs(at),
                        played: WallTime::from_unix_millis(played),
                    };
                    clip.sidecar.parts = vec![part(0, 76_000), part(5, 172_000)];
                }
                _ => {}
            }
        }
        let slots = slots(&clips, &known, Library::default());
        let told = |id: &str| {
            let feed = slots.iter().find(|slot| slot.clip == id)?.feed.clone()?;
            let name = |place: u8| feed.people[usize::from(place)].words.clone();
            let told = feed.kills.iter().map(|kill| {
                let by = kill.killer.map(name).unwrap_or_default();
                format!(
                    "{} {} {by} {} {} {}",
                    kill.marker,
                    kill.at,
                    name(kill.victim),
                    kill.assists.len(),
                    kill.run
                )
            });
            Some(told.collect::<Vec<_>>())
        };
        let both = ["kill 50000000 Twitch Ashe 1 1", "kill 90000000 Twitch Jinx 1 2"];
        assert_eq!(told("a").unwrap(), both);
        assert_eq!(
            told("b").unwrap(),
            ["kill 50000000 Twitch Ashe 1 1"],
            "its place is the match's"
        );
        let edit = ["kill 10000000 Twitch Ashe 1 1", "kill 50000000 Twitch Jinx 1 2"];
        assert_eq!(told("deleted").unwrap(), edit, "an edit finds its own");
        let joined = [
            " 30000000 Twitch Ashe 1 1",
            "kill 30000000 Twitch Jinx 1 2",
            "kill 80000000 Twitch Ashe 1 1",
        ];
        assert_eq!(told("joined").unwrap(), joined, "a run the game counted, and no other");
        let feed = |id: &str| slots.iter().find(|slot| slot.clip == id).unwrap().feed.clone();
        let best = |id: &str| feeds::best_run(&feed(id).unwrap());
        assert_eq!((best("joined"), best("b")), (Some("Double kill"), None));
        let people =
            &slots.iter().find(|slot| slot.clip == "b").unwrap().feed.clone().unwrap().people;
        let picture = folder.join("matches").join("portraits").join("1.png");
        assert!(people.iter().any(|person| person.file == picture), "{people:?}");
        // Where not all fits in one message, clips keep their match and lose the kills.
        let sidecar = clips.iter().find(|clip| clip.id == "a").unwrap().sidecar.clone();
        clips.extend((0..1_500).map(|at| Clip {
            id: format!("copy {at}"),
            video: folder.join("a"),
            played: Some(100_000),
            session: None,
            sidecar: sidecar.clone(),
        }));
        let many = super::slots(&clips, &known, Library::default());
        assert_eq!(many.len(), slots.len() + 1_500);
        let told = many.iter().filter(|slot| slot.feed.is_some()).count();
        assert!((100..many.len()).contains(&told), "{told}");
        assert!(serde_json::to_vec(&many).unwrap().len() < LARGEST);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_matchs_heading_has_its_build_and_only_one_clip_carries_the_pictures() {
        let (folder, clips, known) = library("build");
        let own = folder.join("matches");
        let shelf = crate::build::tests::shelf();
        let build = crate::build::tests::build(&shelf);
        build.fetch(&own, &shelf, &|_| Ok(b"\x89PNG\r\n\x1a\n".to_vec()));
        let feed = feeds::Feed { build: Some(build.clone()), ..feeds::Feed::default() };
        std::fs::create_dir_all(own.join("feeds")).unwrap();
        std::fs::write(own.join("feeds").join("7.json"), serde_json::to_vec(&feed).unwrap())
            .unwrap();
        let slots = slots(&clips, &known, Library::default());
        let groups: Vec<&Group> = slots.iter().filter_map(|slot| slot.group.as_ref()).collect();
        assert_eq!(groups.len(), 3);
        assert!(groups.iter().all(|group| group.details == "Arena, 10 min, 32.4k damage"));
        let carried: Vec<_> = groups.iter().filter(|group| !group.pictures.is_empty()).collect();
        assert_eq!(carried.len(), 1, "a message holds 1 MiB, so they cross once a match");
        assert_eq!(carried[0].pictures, build.pictures(&own));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_match_of_several_kills_offers_its_video_once_at_a_time() {
        let (folder, mut clips, known) = library("video");
        let kills = |saved| sessions::tests::clip(LEAGUE, None, saved, &[("kill", 9)]);
        for (clip, saved) in clips.iter_mut().filter(|clip| clip.played.is_some()).zip(1..) {
            clip.sidecar = kills(saved * 100);
        }
        let entry = |is_working| {
            let desktop = Desktop { is_working, ..Desktop::default() };
            let actions = offer("a", &clips, &known, desktop).actions;
            actions.into_iter().find(|action| action.id == MONTAGE).unwrap()
        };
        assert_eq!((entry(false).id.as_str(), entry(false).disabled), (MONTAGE, None));
        assert!(entry(true).disabled.is_some());
        let made =
            |id: &str, clips: &[Clip]| match work(MONTAGE, id, clips, &known, &Cut::default()) {
                Ok(Work::Highlights { title, sources, .. }) => Some((title, sources)),
                _ => None,
            };
        let (title, sources) = made("a", &clips).unwrap();
        assert_eq!(title, "Ahri 5/1/7 highlights");
        assert_eq!(sources.len(), 2, "neither the deleted video nor another match's");
        // An edit is offered the video of its match and is no part of it.
        let edit = clips.iter_mut().find(|clip| clip.id == "b").unwrap();
        edit.sidecar.kind = ClipKind::Export;
        assert!(made("b", &clips).is_none(), "one part is no video");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_play_of_the_game_is_the_best_run_with_the_champions_art() {
        let (folder, mut clips, known) = library("play");
        let kills = |saved, at: &[i64]| {
            let kills: Vec<_> = at.iter().map(|at| ("kill", *at)).collect();
            sessions::tests::clip(LEAGUE, None, saved, &kills)
        };
        assert!(work(PLAY, "a", &clips, &known, &Cut::default()).is_err(), "no kill");
        clips.iter_mut().find(|clip| clip.id == "a").unwrap().sidecar = kills(100, &[9]);
        clips.iter_mut().find(|clip| clip.id == "b").unwrap().sidecar = kills(200, &[9, 12, 15]);
        let own = folder.join("matches");
        std::fs::create_dir_all(own.join("art")).unwrap();
        std::fs::write(own.join("art").join("103000.jpg"), "").unwrap();
        let made = || match work(PLAY, "a", &clips, &known, &Cut::default()) {
            Ok(Work::Play { title, source, play, card }) => (title, source.video, play.run, card),
            _ => panic!("no play"),
        };
        let (title, video, run, card) = made();
        assert_eq!(
            (title.as_str(), video, run),
            ("Ahri 5/1/7, play of the game", folder.join("b"), 3)
        );
        let sample = crate::preview::samples(&clips, &known).remove(0);
        assert_eq!((sample.source.video, sample.card.name), (folder.join("b"), "Ahri".into()));
        assert_eq!(
            (card.name.as_str(), card.score.as_str(), card.place.as_str(), card.run.as_str()),
            ("Ahri", "5/1/7", "Arena", ""),
            "the client told no kills yet"
        );
        assert_eq!(card.art, Some(own.join("art").join("103000.jpg")));
        // The game counted: the second of them was no run with the third.
        let fight = |at, victim| feeds::tests::fight("kill", at, victim);
        let feed = feeds::Feed {
            names: [(1, "Ahri"), (2, "Ashe"), (3, "Jinx")].map(|(id, n)| (id, n.to_owned())).into(),
            fights: vec![fight(39_000, 2), fight(139_000, 2), fight(142_000, 3), fight(145_000, 2)],
            build: None,
        };
        std::fs::create_dir_all(own.join("feeds")).unwrap();
        std::fs::write(own.join("feeds").join("7.json"), serde_json::to_vec(&feed).unwrap())
            .unwrap();
        assert_eq!(made().3.run, "Triple kill");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_best_of_a_day_takes_every_match_until_five_in_the_morning() {
        let (folder, mut clips, mut known) = library("day");
        // Noon of 2 January 1970 here.
        let noon = 86_400 + 12 * 3600 - i64::from(utc_offset_minutes()) * 60;
        let matches = [noon, noon + 16 * 3600, noon + 18 * 3600].map(|at| Match {
            started: at * 1_000,
            ended: at * 1_000 + 600_000,
            champion: "Ahri".to_owned(),
            kills: 5,
            deaths: 1,
            assists: 7,
            mode: "CHERRY".to_owned(),
            seconds: 600,
            won: Some(true),
            place: None,
            confirmed: true,
            champion_id: Some(103),
            game: None,
            queue: None,
        });
        known.league.join(matches.to_vec()).unwrap();
        clips.clear();
        for (id, at) in [("noon", noon), ("night", noon + 16 * 3600), ("later", noon + 18 * 3600)] {
            let video = folder.join(id);
            std::fs::write(&video, "").unwrap();
            let sidecar = sessions::tests::clip(LEAGUE, None, at + 100, &[("kill", 9)]);
            let played = Some((at + 100) * 1_000);
            clips.push(Clip { id: id.to_owned(), video, played, session: None, sidecar });
        }
        let made = |id: &str, clips: &[Clip]| match work(DAY, id, clips, &known, &Cut::default()) {
            Ok(Work::Highlights { title, sources, .. }) => Some((title, sources.len())),
            _ => None,
        };
        let title = format!("{LEAGUE}, best of 2 Jan");
        assert_eq!(made("night", &clips), Some((title.clone(), 2)));
        assert_eq!(made("noon", &clips), Some((title, 2)));
        assert_eq!(made("later", &clips), None, "a day of one match");
        // The finished video belongs to no single match.
        let mut sidecar = clips[0].sidecar.clone();
        sidecar.kind = ClipKind::Export;
        let part = |clip: &Clip, at| PartMark {
            at: TimeSpan::from_secs(at),
            played: WallTime::from_unix_millis(clip.played.unwrap()),
        };
        sidecar.parts = vec![part(&clips[0], 0), part(&clips[0], 5)];
        let played = clips[0].played;
        let mut video = Clip {
            id: "video".to_owned(),
            video: folder.join("noon"),
            played,
            session: None,
            sidecar,
        };
        assert!(video.told(&known).is_some());
        video.sidecar.parts[1] = part(&clips[1], 5);
        assert_eq!(video.told(&known), None);
        // Another picture cannot be joined with them.
        clips[1].sidecar.video.width = 640;
        assert_eq!(made("noon", &clips), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_microphone_and_discord_are_offered_where_they_apply() {
        let (folder, mut clips, known) = library("extras");
        let track = serde_json::json!({
            "kind": "microphone", "sample_rate": 48_000, "channels": 2, "bitrate": 192_000
        });
        let track = serde_json::from_value(track).unwrap();
        clips.iter_mut().find(|clip| clip.id == "a").unwrap().sidecar.audio = vec![track];
        let ids = |id: &str, has_channel| {
            let desktop = Desktop { has_channel, ..Desktop::default() };
            let actions = offer(id, &clips, &known, desktop).actions;
            actions.into_iter().map(|action| action.id).collect::<Vec<_>>()
        };
        assert_eq!(ids("a", false), ["copy_match", CLEAN_VOICE, PHONE]);
        assert_eq!(ids("other game", true), [PHONE, DISCORD], "a clip without a match goes too");
        assert_eq!(ids("deleted", true), ["copy_match"]);
        let sends = |id: &str| match work(DISCORD, id, &clips, &known, &Cut::default()) {
            Ok(Work::Discord { words, .. }) => words,
            _ => panic!("no way to Discord"),
        };
        assert_eq!(sends("a"), "Ahri 5/1/7, 2nd place");
        assert_eq!(for_phone("a", &clips, &known).unwrap().1, "Ahri 5/1/7, 2nd place");
        assert_eq!(for_phone("deleted", &clips, &known), None);
        assert!(work("other", "a", &clips, &known, &Cut::default()).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn clips_that_state_their_map_stand_together_without_a_known_match() {
        let root = std::env::temp_dir().join(format!("bsp-clips-{}-maps", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        std::fs::create_dir_all(root.join("clips").join("cs2")).unwrap();
        let save = |sidecar: &Sidecar| {
            let video = root.join("clips").join("cs2").join(format!("{}.mp4", sidecar.id));
            std::fs::write(&video, "").unwrap();
            library::write_new(sidecar, &video).unwrap();
        };
        let played = [1_000, 1_100]
            .map(|at| sessions::tests::clip("cs2", Some("de_nuke"), at, &[("kill", 9)]));
        played.iter().for_each(save);
        // Made days later from the second.
        let mut edit = sessions::tests::clip("cs2", Some("de_nuke"), 900_000, &[("kill", 9)]);
        (edit.kind, edit.source_clip) = (ClipKind::Export, Some(played[1].id));
        save(&edit);
        let (clips, known) = (scan(&paths), Known::open(&root.join("matches")));
        let slots = slots(&clips, &known, Library::default());
        assert_eq!(slots.len(), 3);
        for slot in &slots {
            let group = slot.group.as_ref().unwrap();
            assert_eq!((group.title.as_str(), group.at), ("Deathmatch, de_nuke", 970_000));
            assert_eq!(group.details, "2 kills recorded", "an edit's kills are its clip's");
            assert_eq!((&group.result, &slot.line, &slot.portrait), (&None, &None, &None));
        }
        assert_eq!(slots[0].group, slots[2].group);
        let id = &slots[0].group.as_ref().unwrap().id;
        let Some(Work::Highlights { title, sources, .. }) =
            highlights(id, &clips, &known, &Cut::default())
        else {
            panic!("no video");
        };
        assert_eq!((title.as_str(), sources.len()), ("Deathmatch, de_nuke highlights", 2));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_moment_of_a_clip_is_when_it_was_played() {
        let id = ClipId::from_u128;
        let made = |kind, created, length, source: Option<u128>| Made {
            kind,
            created,
            length,
            source: source.map(ClipId::from_u128),
        };
        let clips = HashMap::from([
            (id(1), made(ClipKind::Auto, 5_000, 1_000, None)),
            (id(2), made(ClipKind::Recording, 5_000, 1_000, None)),
            (id(3), made(ClipKind::Export, 90_000, 500, Some(1))),
            (id(4), made(ClipKind::Export, 95_000, 200, Some(3))),
            (id(5), made(ClipKind::Export, 95_000, 200, Some(99))),
            (id(6), made(ClipKind::Export, 95_000, 200, Some(6))),
        ]);
        assert_eq!(moment(id(1), &clips), Some(5_000));
        assert_eq!(moment(id(2), &clips), Some(5_500), "its start is kept, so its middle");
        assert_eq!(moment(id(3), &clips), Some(5_000), "its source's");
        assert_eq!(moment(id(4), &clips), Some(5_000), "an edit of an edit");
        assert_eq!(moment(id(5), &clips), None, "the source is gone: not known, not guessed");
        assert_eq!(moment(id(6), &clips), None, "a circle ends");
    }

    #[test]
    fn many_clips_still_fit_in_one_message() {
        let (folder, mut clips, known) = library("many");
        let first = clips.iter().position(|clip| clip.played.is_some()).unwrap();
        let (video, played) = (clips[first].video.clone(), clips[first].played);
        let sidecar = clips[first].sidecar.clone();
        clips.extend((0..MAX_SLOTS).map(|at| Clip {
            id: format!("{at:0>2000}"),
            video: video.clone(),
            played,
            session: None,
            sidecar: sidecar.clone(),
        }));
        let slots = super::slots(&clips, &known, Library::default());
        assert!(serde_json::to_vec(&slots).unwrap().len() < LARGEST, "the pipe takes 1 MiB");
        assert!(slots.len() > 100);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_menu_and_the_library_show_only_what_is_wanted() {
        let (folder, clips, known) = library("wanted");
        let menu = |menu| {
            let desktop = Desktop { menu, ..Desktop::default() };
            let actions = offer("a", &clips, &known, desktop).actions;
            actions.into_iter().map(|action| action.id).collect::<Vec<_>>()
        };
        assert_eq!(menu(Menu::default()), ["copy_match", PHONE]);
        assert_eq!(menu(Menu { copy: false, ..Menu::default() }), [PHONE]);
        assert_eq!(menu(Menu { phone: false, ..Menu::default() }), ["copy_match"]);
        let first = |shown| slots(&clips, &known, shown).into_iter().next();
        let slot = first(Library { line: false, ..Library::default() }).unwrap();
        assert!(slot.line.is_none() && slot.portrait.is_none() && slot.group.is_some());
        let slot = first(Library { group: false, ..Library::default() }).unwrap();
        assert!(slot.line.is_some() && slot.group.is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
