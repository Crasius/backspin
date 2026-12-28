//! Tags a match's clips with its words: champion or map, mode, result and the best run of kills.
//!
//! A tag is given once: what was given to a clip is kept in a file of the add-on, so one the user
//! took away never comes back, also not on a copy of the clip, and none of the user's own is
//! touched. A play of the game is tagged as one (`bsp_model::clip::tags::PLAY`).

use bsp_i18n::in_english;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::{fs, io};

use bsp_model::clip::Sidecar;
use bsp_model::clip::tags::{PLAY, normalize_tag, with_tag};
use bsp_store::atomic::write_json;
use bsp_store::library::{read_entry, update_sidecar};

use crate::clips::Clip;
use crate::feeds;
use crate::prefs::Picked;
use crate::told::{self, Known};

const FILE: &str = "tagged.ledger";

/// One at a time writes the ledger: a job notes a play while the desk tags.
static LEDGER: Mutex<()> = Mutex::new(());

type Ledger = BTreeMap<String, Vec<String>>;

/// A ledger that does not read stops the tagging: without it tags would come back.
fn read(folder: &Path) -> io::Result<Ledger> {
    match fs::read(folder.join(FILE)) {
        Ok(text) => Ok(serde_json::from_slice(&text)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Ledger::new()),
        Err(error) => Err(error),
    }
}

/// Notes that the new play `clip` was made with its tag.
pub fn note_play(folder: &Path, clip: &str) -> io::Result<()> {
    let _one = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
    let mut given = read(folder)?;
    given.entry(clip.to_owned()).or_default().push(PLAY.to_owned());
    fs::create_dir_all(folder)?;
    write_json(&folder.join(FILE), &given)
}

/// Gives the clips of `clips` whose match is known the tags of the kinds in `picked`; the ids of those that changed.
pub fn tag(
    folder: &Path,
    clips: &[Clip],
    known: &Known,
    picked: Picked,
) -> io::Result<Vec<String>> {
    let _one = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
    let mut given = read(folder)?;
    let mut due = Vec::new();
    let kills = feeds::of_clips(clips, known);
    for clip in clips {
        // Tags stay in the clip's file, so they are in English whatever the app speaks.
        let Some(told) = in_english(|| clip.told(known)) else { continue };
        let run = match kills.get(clip.id.as_str()) {
            Some(feed) => in_english(|| feeds::best_run(feed)),
            // A tag is never taken back: it waits for what the game counted.
            None if feeds::is_due(clip, known) => None,
            None => in_english(|| told::best_run(&clip.sidecar)),
        };
        let run = run.filter(|_| picked.run).map(str::to_owned);
        let play = clip.is_play().then(|| PLAY.to_owned());
        let tags = play
            .into_iter()
            .chain(told.words.picked(picked))
            .chain(run)
            .filter_map(|tag| normalize_tag(&tag));
        // New here, or a play noted when it was made.
        if given.get(&clip.id).is_none_or(|had| *had == [PLAY]) {
            let off = taken_off(clip, clips, &given);
            given.entry(clip.id.clone()).or_default().extend(off);
        }
        let had = given.entry(clip.id.clone()).or_default();
        let new: Vec<String> = tags.filter(|tag| !had.contains(tag)).collect();
        if new.is_empty() {
            continue;
        }
        had.extend(new.iter().cloned());
        due.push((clip, new));
    }
    if due.is_empty() {
        return Ok(Vec::new());
    }
    // Before the clips: a tag given but not kept here would come back after the user took it off.
    let keep = |given: &mut Ledger| {
        given.retain(|_, tags| !tags.is_empty());
        write_json(&folder.join(FILE), given)
    };
    fs::create_dir_all(folder)?;
    keep(&mut given)?;
    let (mut changed, mut is_short) = (Vec::new(), false);
    for (clip, new) in due {
        let give = |sidecar: &mut Sidecar| {
            let tags = std::mem::take(&mut sidecar.tags);
            sidecar.tags = new.iter().fold(tags, |tags, tag| with_tag(tags, tag));
        };
        let written = read_entry(&clip.video).and_then(|entry| update_sidecar(&entry, give));
        match written {
            Ok(_) => changed.push(clip.id.clone()),
            Err(error) => {
                tracing::warn!("A clip was not tagged: {error}");
                given.entry(clip.id.clone()).or_default().retain(|tag| !new.contains(tag));
                is_short = true;
            }
        }
    }
    if is_short && let Err(error) = keep(&mut given) {
        tracing::warn!("Clips that were not tagged stay without: {error}");
    }
    Ok(changed)
}

/// The tags the user took off the clip that `clip` was made from.
fn taken_off(clip: &Clip, clips: &[Clip], given: &Ledger) -> Vec<String> {
    let source = clip.sidecar.source_clip.map(|id| id.to_string());
    let source = source.and_then(|id| clips.iter().find(|clip| clip.id == id));
    let Some(source) = source else { return Vec::new() };
    let had = given.get(&source.id).into_iter().flatten();
    had.filter(|tag| !source.sidecar.tags.contains(tag)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bsp_store::AppPaths;

    use super::*;
    use crate::matches::Match;
    use crate::{clips, sessions};

    #[test]
    fn a_tag_is_given_once_and_stays_away_when_the_user_takes_it_off() {
        let root = std::env::temp_dir().join(format!("bsp-tagging-{}", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let video: PathBuf = root.join("clips").join("lol").join("one.mp4");
        fs::create_dir_all(video.parent().unwrap()).unwrap();
        fs::write(&video, "").unwrap();
        let kills = [("kill", 9), ("kill", 14)];
        let mut sidecar = sessions::tests::clip("league-of-legends", None, 100, &kills);
        sidecar.tags = vec!["mine".to_owned()];
        bsp_store::library::write_new(&sidecar, &video).unwrap();
        let own = root.join("matches");
        let mut known = Known::open(&own);
        let mut found: Match = serde_json::from_value(serde_json::json!({
            "started": 0, "ended": 600_000, "champion": "Ahri", "kills": 5, "deaths": 1,
            "assists": 7, "mode": "KIWI"
        }))
        .unwrap();
        known.league.join(vec![found.clone()]).unwrap();
        let tags = || read_entry(&video).unwrap().sidecar.tags;
        let run = |known: &Known| {
            tag(&own, &clips::scan(&paths), known, Picked::default()).unwrap().len()
        };
        assert_eq!(run(&known), 1);
        let given = tags();
        assert_eq!(given.len(), 4, "{given:?}");
        assert!(given.contains(&"mine".to_owned()));
        assert_eq!(run(&known), 0, "nothing new");
        let entry = read_entry(&video).unwrap();
        update_sidecar(&entry, |sidecar| sidecar.tags = vec!["mine".to_owned()]).unwrap();
        // The client tells the result later: that one is new.
        found.won = Some(true);
        known.league.join(vec![found]).unwrap();
        assert_eq!(run(&known), 1);
        let left = tags();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left.iter().any(|tag| tag.eq_ignore_ascii_case("victory")));
        let copy = root.join("clips").join("lol").join("copy.mp4");
        fs::write(&copy, "").unwrap();
        let source = read_entry(&video).unwrap().sidecar;
        let mut made = sessions::tests::clip("league-of-legends", None, 101, &kills);
        (made.source_clip, made.tags) = (Some(source.id), source.tags);
        bsp_store::library::write_new(&made, &copy).unwrap();
        run(&known);
        assert_eq!(read_entry(&copy).unwrap().sidecar.tags, left, "nor on a copy");
        // A play of the game from before it had the tag gets it, and keeps it off too.
        let play = root.join("clips").join("lol").join("play.mp4");
        fs::write(&play, "").unwrap();
        made.id = bsp_model::ids::ClipId::from_u128(77);
        made.kind = bsp_model::clip::ClipKind::Export;
        made.title = Some("Ahri 5/1/7, play of the game".to_owned());
        bsp_store::library::write_new(&made, &play).unwrap();
        run(&known);
        let entry = read_entry(&play).unwrap();
        assert_eq!(entry.sidecar.tags.last().unwrap(), "play-of-the-game");
        update_sidecar(&entry, |sidecar| sidecar.tags.clear()).unwrap();
        run(&known);
        assert_eq!(read_entry(&play).unwrap().sidecar.tags, [""; 0]);
        // One made with the tag, which the user took off before the tagging was on.
        let noted = root.join("clips").join("lol").join("noted.mp4");
        fs::write(&noted, "").unwrap();
        made.id = bsp_model::ids::ClipId::from_u128(78);
        made.tags = Vec::new();
        bsp_store::library::write_new(&made, &noted).unwrap();
        note_play(&own, &made.id.to_string()).unwrap();
        run(&known);
        let tags = read_entry(&noted).unwrap().sidecar.tags;
        assert!(!tags.contains(&PLAY.to_owned()), "{tags:?}");
        assert_eq!(tags, ["victory"], "and what was taken off its source stays off too");
        fs::write(own.join(FILE), "{").unwrap();
        assert!(tag(&own, &clips::scan(&paths), &known, Picked::default()).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_the_tags_picked_are_given_and_one_picked_later_follows() {
        let root = std::env::temp_dir().join(format!("bsp-tagging-pick-{}", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let video: PathBuf = root.join("clips").join("lol").join("one.mp4");
        fs::create_dir_all(video.parent().unwrap()).unwrap();
        fs::write(&video, "").unwrap();
        let kills = [("kill", 9), ("kill", 14)];
        let sidecar = sessions::tests::clip("league-of-legends", None, 100, &kills);
        bsp_store::library::write_new(&sidecar, &video).unwrap();
        let own = root.join("matches");
        let mut known = Known::open(&own);
        let found: Match = serde_json::from_value(serde_json::json!({
            "started": 0, "ended": 600_000, "champion": "Ahri", "kills": 5, "deaths": 1,
            "assists": 7, "mode": "ARAM", "won": true
        }))
        .unwrap();
        known.league.join(vec![found]).unwrap();
        let give = |picked| {
            tag(&own, &clips::scan(&paths), &known, picked).unwrap();
            read_entry(&video).unwrap().sidecar.tags
        };
        let picked = Picked { mode: false, run: false, ..Picked::default() };
        assert_eq!(give(picked), ["ahri", "victory"]);
        let picked = Picked { mode: true, ..picked };
        assert_eq!(give(picked), ["ahri", "victory", "aram"]);
        assert_eq!(give(Picked { who: false, ..picked }).len(), 3, "none is taken back");
        fs::remove_dir_all(root).unwrap();
    }
}
