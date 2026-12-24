//! The library's League clips as the add-on needs them, and what it says of each.

use std::collections::HashMap;
use std::path::PathBuf;

use bsp_addon::message::action::{Action, Does};
use bsp_addon::message::slot::{Group, MAX_SLOTS, Portrait, SlotLine, Tone};
use bsp_addon::message::{ClipOffer, ClipSlot};
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, settings_file};

use crate::matches::Matches;
use crate::{portraits, words};

/// The most bytes of slots handed over at once (our own bound, under the pipe's 1 MiB a message).
const LARGEST: usize = 960 * 1024;

/// A clip of the library.
pub struct Clip {
    pub id: String,
    pub video: PathBuf,
    /// A time inside its match ([`moment`]); `None` for another game's or when it is not known.
    pub league: Option<i64>,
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
    let clip = |entry: ClipEntry| Clip {
        id: entry.id.to_string(),
        league: (entry.sidecar.game.as_str() == game_league::GAME.id)
            .then(|| moment(entry.id, &made))
            .flatten(),
        video: entry.video_path,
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

/// A time inside the match the clip `id` shows, since the Unix epoch: when a clip was saved, the
/// middle of a recording (it keeps its start, which may lie on the loading screen), and for an
/// edit that of the clip it was made from, `None` when that one is gone.
fn moment(id: ClipId, made: &HashMap<ClipId, Made>) -> Option<i64> {
    let mut clip = made.get(&id)?;
    // At most every clip once: a circle in the files ends.
    for _ in 0..made.len() {
        match (clip.source, clip.kind) {
            (Some(source), _) => clip = made.get(&source)?,
            (None, ClipKind::Export) => return None,
            (None, ClipKind::Recording) => return Some(clip.created + clip.length / 2),
            (None, ClipKind::Manual | ClipKind::Auto) => return Some(clip.created),
        }
    }
    None
}

/// The entry in the menu of the clip `id`: its match, or nothing.
pub fn offer(id: &str, clips: &[Clip], matches: &Matches) -> ClipOffer {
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
    ClipOffer { clip: id.to_owned(), actions: action.into_iter().collect() }
}

/// The line in the details of every clip whose match is known, the newest clips first.
pub fn slots(clips: &[Clip], matches: &Matches) -> Vec<ClipSlot> {
    let slot = |clip: &Clip| {
        let found = matches.of_clip(clip.league?)?;
        let text = words::label(found);
        let portrait = found.champion_id.and_then(|id| portraits::of(matches.folder(), id));
        let portrait = portrait.map(|file| Portrait { file, words: words::beside_portrait(found) });
        Some(ClipSlot {
            clip: clip.id.clone(),
            badge: None,
            line: Some(SlotLine { text, tone: Tone::Neutral }),
            progress: None,
            phase: None,
            rate: None,
            portrait,
            group: Some(Group {
                id: found.started.to_string(),
                at: found.started,
                title: words::title(found),
                result: words::result(found).map(|text| {
                    let tone = match found.won {
                        Some(true) => Tone::Good,
                        Some(false) => Tone::Bad,
                        None => Tone::Neutral,
                    };
                    SlotLine { text, tone }
                }),
                details: words::about(found),
            }),
        })
    };
    let mut clips: Vec<&Clip> = clips.iter().collect();
    clips.sort_by_key(|clip| std::cmp::Reverse(clip.league));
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
        let clip = |id: &str, league| {
            let video = folder.join(id);
            std::fs::write(&video, "").unwrap();
            Clip { id: id.to_owned(), video, league }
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
        let offer = |id: &str| super::offer(id, &clips, &matches).actions;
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
        clips.extend((0..MAX_SLOTS).map(|at| Clip {
            id: format!("{at:0>2000}"),
            video: video.clone(),
            league,
        }));
        let slots = super::slots(&clips, &matches);
        assert!(serde_json::to_vec(&slots).unwrap().len() < LARGEST, "the pipe takes 1 MiB");
        assert!(slots.len() > 100);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
