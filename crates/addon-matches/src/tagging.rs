//! Tags a match's clips with its words: champion or map, mode, result and the best run of kills.
//!
//! A tag is given once: what was given to a clip is kept in a file of the add-on, so one the user
//! took away never comes back, and none of the user's own is touched.

use std::collections::BTreeMap;
use std::path::Path;
use std::{fs, io};

use bsp_model::clip::Sidecar;
use bsp_model::clip::tags::{normalize_tag, with_tag};
use bsp_store::atomic::write_json;
use bsp_store::library::{read_entry, update_sidecar};

use crate::clips::Clip;
use crate::told::{self, Known};

const FILE: &str = "tagged.ledger";

/// Tags the clips of `clips` whose match is known; the ids of those that changed.
pub fn tag(folder: &Path, clips: &[Clip], known: &Known) -> io::Result<Vec<String>> {
    // A ledger that does not read stops the tagging: without it tags would come back.
    let mut given: BTreeMap<String, Vec<String>> = match fs::read(folder.join(FILE)) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(error),
    };
    let mut changed = Vec::new();
    for clip in clips {
        let Some(told) = clip.told(known) else { continue };
        let run = told::best_run(&clip.sidecar).map(str::to_owned);
        let tags = told.tags.into_iter().chain(run).filter_map(|tag| normalize_tag(&tag));
        let had = given.entry(clip.id.clone()).or_default();
        let new: Vec<String> = tags.filter(|tag| !had.contains(tag)).collect();
        if new.is_empty() {
            continue;
        }
        let give = |sidecar: &mut Sidecar| {
            let tags = std::mem::take(&mut sidecar.tags);
            sidecar.tags = new.iter().fold(tags, |tags, tag| with_tag(tags, tag));
        };
        let written = read_entry(&clip.video).and_then(|entry| update_sidecar(&entry, give));
        match written {
            Ok(_) => {
                had.extend(new);
                changed.push(clip.id.clone());
            }
            Err(error) => tracing::warn!("A clip was not tagged: {error}"),
        }
    }
    given.retain(|_, tags| !tags.is_empty());
    if !changed.is_empty() {
        fs::create_dir_all(folder)?;
        write_json(&folder.join(FILE), &given)?;
    }
    Ok(changed)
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
        let run = |known: &Known| tag(&own, &clips::scan(&paths), known).unwrap().len();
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
        fs::write(own.join(FILE), "{").unwrap();
        assert!(tag(&own, &clips::scan(&paths), &known).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
