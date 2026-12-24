//! The library's clips as the add-on needs them, and what it says of each: a League clip belongs
//! to a match read from the game ([`crate::matches`]), a clip that states its map to one told by
//! the clips themselves ([`crate::sessions`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use bsp_addon::message::action::{Action, Does};
use bsp_addon::message::slot::{Group, MAX_SLOTS, Portrait, SlotLine, Tone};
use bsp_addon::message::{ClipOffer, ClipSlot};
use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::ids::ClipId;
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, settings_file};

use crate::matches::Matches;
use crate::montage::Source;
use crate::sessions::Session;
use crate::{montage, portraits, sessions, words};

/// The menu entry that makes a match's video.
pub const MONTAGE: &str = "montage";
/// The most bytes of slots handed over at once (our own bound, under the pipe's 1 MiB a message).
const LARGEST: usize = 960 * 1024;

/// A clip of the library.
pub struct Clip {
    pub id: String,
    pub video: PathBuf,
    /// A time inside its match ([`moment`]); `None` for another game's or when it is not known.
    pub league: Option<i64>,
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
        league: (entry.sidecar.game.as_str() == game_league::GAME.id)
            .then(|| moment(entry.id, &made))
            .flatten(),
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

/// The match of `clip` as the library's wall groups by it.
fn group(clip: &Clip, matches: &Matches) -> Option<Group> {
    if let Some(found) = clip.league.and_then(|at| matches.of_clip(at)) {
        let result = words::result(found).map(|text| {
            let tone = match found.won {
                Some(true) => Tone::Good,
                Some(false) => Tone::Bad,
                None => Tone::Neutral,
            };
            SlotLine { text, tone }
        });
        return Some(Group {
            id: found.started.to_string(),
            at: found.started,
            title: words::title(found),
            result,
            details: words::about(found),
        });
    }
    let session = clip.session.as_ref()?;
    let s = if session.kills == 1 { "" } else { "s" };
    Some(Group {
        id: format!("{} {} {}", clip.sidecar.game.as_str(), session.title, session.started),
        at: session.started,
        title: session.title.clone(),
        result: None,
        // The game tells no score here, so this counts what the clips show.
        details: format!("{} kill{s} recorded", session.kills),
    })
}

/// The title and the clips of a highlights video of the match the clip `id` shows; `None` when
/// its clips hold fewer than two parts to join.
pub fn montage(id: &str, clips: &[Clip], matches: &Matches) -> Option<(String, Vec<Source>)> {
    let clip = clips.iter().find(|clip| clip.id == id)?;
    let group = group(clip, matches)?;
    let is_source = |clip: &&Clip| {
        let is_edit = clip.sidecar.source_clip.is_some() || clip.sidecar.kind == ClipKind::Export;
        !is_edit && self::group(clip, matches).is_some_and(|of| of.id == group.id)
    };
    let source = |clip: &Clip| Source { video: clip.video.clone(), sidecar: clip.sidecar.clone() };
    let sources = clips.iter().filter(is_source).filter(|clip| clip.video.exists()).map(source);
    let sources: Vec<Source> = sources.collect();
    let is_enough = montage::plan(&sources).len() > 1;
    is_enough.then(|| (format!("{} highlights", group.title), sources))
}

/// The entries in the menu of the clip `id`: its match and a video of it, or nothing. `is_making`
/// is whether such a video is being made.
pub fn offer(id: &str, clips: &[Clip], matches: &Matches, is_making: bool) -> ClipOffer {
    let clip = clips.iter().find(|clip| clip.id == id);
    let found = clip.and_then(|clip| matches.of_clip(clip.league?));
    let action = found.map(|found| {
        let is_from = |created| matches.of_clip(created).is_some_and(|of| of == found);
        let from = clips.iter().filter(|clip| clip.league.is_some_and(is_from));
        let count = from.filter(|clip| clip.video.exists()).count();
        let label = words::label(found);
        let text = format!("{label}. {}", words::details(found, count));
        Action {
            id: "copy_match".to_owned(),
            label,
            icon: None,
            disabled: None,
            does: Does::CopiesText { sentence: Some(format!("Copied: {text}")), text },
        }
    });
    let video = montage(id, clips, matches).map(|_| Action {
        id: MONTAGE.to_owned(),
        label: "Make a highlights video".to_owned(),
        icon: None,
        disabled: is_making.then(|| "A highlights video is being made.".to_owned()),
        does: Does::Runs,
    });
    ClipOffer { clip: id.to_owned(), actions: action.into_iter().chain(video).collect() }
}

/// The match of every clip that has one, and what is known of it, the newest clips first.
pub fn slots(clips: &[Clip], matches: &Matches) -> Vec<ClipSlot> {
    let slot = |clip: &Clip| {
        let group = group(clip, matches)?;
        let found = clip.league.and_then(|at| matches.of_clip(at));
        let portrait = found.and_then(|found| {
            let file = portraits::of(matches.folder(), found.champion_id?)?;
            Some(Portrait { file, words: words::beside_portrait(found) })
        });
        Some(ClipSlot {
            clip: clip.id.clone(),
            badge: None,
            line: found.map(|found| SlotLine { text: words::label(found), tone: Tone::Neutral }),
            progress: None,
            phase: None,
            rate: None,
            portrait,
            group: Some(group),
        })
    };
    let mut clips: Vec<&Clip> = clips.iter().collect();
    clips.sort_by_key(|clip| std::cmp::Reverse(clip.sidecar.created));
    let mut left = LARGEST;
    let fits = |slot: &ClipSlot| {
        let size = serde_json::to_vec(slot).map_or(usize::MAX, |json| json.len() + 1);
        left.checked_sub(size).map(|rest| left = rest).is_some()
    };
    clips.into_iter().filter_map(slot).take(MAX_SLOTS).take_while(fits).collect()
}

#[cfg(test)]
mod tests {
    use bsp_addon::message::action::Does;

    use super::*;
    use crate::matches::Match;

    fn library(name: &str) -> (PathBuf, Vec<Clip>, Matches) {
        let folder = std::env::temp_dir().join(format!("bsp-clips-{}-{name}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        std::fs::create_dir_all(&folder).unwrap();
        let clip = |id: &str, league: Option<i64>| {
            let video = folder.join(id);
            std::fs::write(&video, "").unwrap();
            let sidecar = sessions::tests::clip("game", None, league.unwrap_or_default(), &[]);
            Clip { id: id.to_owned(), video, league, session: None, sidecar }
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
        let mut matches = Matches::open(folder.join("matches"));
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
        };
        matches.join(vec![found]).unwrap();
        (folder, clips, matches)
    }

    #[test]
    fn a_clips_menu_names_its_match_and_copies_it() {
        let (folder, clips, matches) = library("menu");
        let offer = |id: &str| super::offer(id, &clips, &matches, false).actions;
        let [action] = offer("a").try_into().expect("one entry");
        assert_eq!(action.label, "Ahri 5/1/7, 2nd place");
        let Does::CopiesText { text, .. } = action.does else { panic!("{:?}", action.does) };
        assert_eq!(text, "Ahri 5/1/7, 2nd place. Arena, 10 min. 2 clips from this match.");
        assert_eq!(offer("other game"), []);
        assert_eq!(offer("older"), [], "no match is known for it");
        assert_eq!(offer("unknown"), []);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_clip_with_a_match_has_its_line() {
        let (folder, clips, matches) = library("slots");
        let slots = slots(&clips, &matches);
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
        let portrait = super::slots(&clips, &matches)[0].portrait.clone().unwrap();
        assert_eq!(
            (portrait.file, portrait.words.as_str()),
            (portraits.join("103.png"), "5/1/7 2nd place")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_match_of_several_kills_offers_its_video_once_at_a_time() {
        let (folder, mut clips, matches) = library("video");
        let kills = |saved| sessions::tests::clip("game", None, saved, &[("kill", 9)]);
        for (clip, saved) in clips.iter_mut().filter(|clip| clip.league.is_some()).zip(1..) {
            clip.sidecar = kills(saved * 100);
        }
        let entry = |is_making| offer("a", &clips, &matches, is_making).actions.pop().unwrap();
        assert_eq!((entry(false).id.as_str(), entry(false).disabled), (MONTAGE, None));
        assert!(entry(true).disabled.is_some());
        let (title, sources) = montage("a", &clips, &matches).unwrap();
        assert_eq!(title, "Ahri 5/1/7 highlights");
        assert_eq!(sources.len(), 2, "neither the deleted video nor another match's");
        // An edit is offered the video of its match and is no part of it.
        let edit = clips.iter_mut().find(|clip| clip.id == "b").unwrap();
        edit.sidecar.kind = ClipKind::Export;
        assert!(montage("b", &clips, &matches).is_none(), "one part is no video");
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
        let (clips, matches) = (scan(&paths), Matches::open(root.join("matches")));
        let slots = slots(&clips, &matches);
        assert_eq!(slots.len(), 3);
        for slot in &slots {
            let group = slot.group.as_ref().unwrap();
            assert_eq!((group.title.as_str(), group.at), ("Deathmatch on de_nuke", 970_000));
            assert_eq!(group.details, "2 kills recorded", "an edit's kills are its clip's");
            assert_eq!((&group.result, &slot.line, &slot.portrait), (&None, &None, &None));
        }
        assert_eq!(slots[0].group, slots[2].group);
        let (title, sources) = montage(&edit.id.to_string(), &clips, &matches).unwrap();
        assert_eq!((title.as_str(), sources.len()), ("Deathmatch on de_nuke highlights", 2));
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
        let (folder, mut clips, matches) = library("many");
        let first = clips.iter().position(|clip| clip.league.is_some()).unwrap();
        let (video, league) = (clips[first].video.clone(), clips[first].league);
        let sidecar = clips[first].sidecar.clone();
        clips.extend((0..MAX_SLOTS).map(|at| Clip {
            id: format!("{at:0>2000}"),
            video: video.clone(),
            league,
            session: None,
            sidecar: sidecar.clone(),
        }));
        let slots = super::slots(&clips, &matches);
        assert!(serde_json::to_vec(&slots).unwrap().len() < LARGEST, "the pipe takes 1 MiB");
        assert!(slots.len() > 100);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
