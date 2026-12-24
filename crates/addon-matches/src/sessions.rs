//! The matches of a game whose clips state their map and mode but name no match (Counter-Strike
//! 2): told apart by their clips alone.
//!
//! Two clips are of one match when the game, the mode and the map are the same and no more than
//! [`PAUSE`] lies between them. Two matches on one map right after each other so read as one: the
//! clips hold nothing that tells them apart.

use std::collections::HashMap;
use std::sync::Arc;

use bsp_model::clip::{ClipKind, FacetKind, Sidecar, kinds};

/// The longest time without a clip inside one match (our own bound: a few rounds without a kill;
/// the way to the next match, with its queue and warm-up, mostly takes longer).
const PAUSE: i64 = 10 * 60 * 1000;

/// A match told by its clips. Times are in milliseconds since the Unix epoch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub started: i64,
    /// "Deathmatch on `cs_office`"
    pub title: String,
    /// The kills in its clips.
    pub kills: usize,
}

/// Whether a marker of the kind `id` in `sidecar` is one of the user's kills.
pub fn is_kill(sidecar: &Sidecar, id: &str) -> bool {
    let kinds = &sidecar.kinds;
    let kind = kinds::find(kinds, id).filter(|kind| !kind.is_streak());
    kind.is_some_and(|kind| kinds::counts_as(kinds, kind, "kill"))
}

/// When the clip of `sidecar` starts and ends: a recording keeps its start, any other clip the
/// time it was saved.
pub fn span(sidecar: &Sidecar) -> (i64, i64) {
    let (at, length) = (sidecar.created.as_unix_millis(), sidecar.duration.as_millis());
    if sidecar.kind == ClipKind::Recording { (at, at + length) } else { (at - length, at) }
}

/// The match of each of `clips`, in their order; `None` for a clip that states no map.
pub fn of(clips: &[&Sidecar]) -> Vec<Option<Arc<Session>>> {
    let facet = |clip: &Sidecar, kind| {
        clip.facets.iter().find(|facet| facet.kind == kind).map(|facet| facet.value.clone())
    };
    // The clips of each map and mode, with their places in `clips`.
    let mut played: HashMap<_, Vec<(usize, (i64, i64))>> = HashMap::new();
    for (place, clip) in clips.iter().enumerate() {
        if let Some(map) = facet(clip, FacetKind::Map) {
            let key = (clip.game.clone(), facet(clip, FacetKind::Mode), map);
            played.entry(key).or_default().push((place, span(clip)));
        }
    }
    let mut found = vec![None; clips.len()];
    for ((_, mode, map), mut played) in played {
        played.sort_by_key(|(_, span)| *span);
        let mut until = i64::MIN;
        let is_near = |(_, (start, end)): &(usize, (i64, i64))| {
            let is_near = start.saturating_sub(until) <= PAUSE;
            until = until.max(*end);
            is_near
        };
        let near: Vec<bool> = played.iter().map(is_near).collect();
        let mut rest = played.as_slice();
        let mut near = near.as_slice();
        while let Some((_, (started, _))) = rest.first() {
            let more = near.iter().skip(1).take_while(|is_near| **is_near).count();
            let (one, after) = rest.split_at(1 + more);
            let of_session = || one.iter().filter_map(|(place, _)| clips.get(*place));
            let title =
                mode.as_ref().map_or_else(|| map.clone(), |mode| format!("{mode} on {map}"));
            let kills = |clip: &&Sidecar| {
                clip.markers.iter().filter(|marker| is_kill(clip, &marker.kind)).count()
            };
            let kills = of_session().map(kills).sum();
            let session = Arc::new(Session { started: *started, title, kills });
            for (place, _) in one {
                if let Some(found) = found.get_mut(*place) {
                    *found = Some(Arc::clone(&session));
                }
            }
            (rest, near) = (after, near.split_at(1 + more).1);
        }
    }
    found
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A clip of 30 s of `game` saved `saved` seconds after the epoch, with `markers` as
    /// `(kind, second)`.
    pub fn clip(game: &str, map: Option<&str>, saved: i64, markers: &[(&str, i64)]) -> Sidecar {
        let markers: Vec<_> = markers
            .iter()
            .map(|(kind, at)| {
                serde_json::json!({
                    "kind": kind, "at": at * 10_000_000, "source": "game_api", "confidence": 100
                })
            })
            .collect();
        let map = map.map(|map| serde_json::json!({ "kind": "map", "value": map }));
        let mode = serde_json::json!({ "kind": "mode", "value": "Deathmatch" });
        let facets: Vec<_> = std::iter::once(mode).chain(map).collect();
        serde_json::from_value(serde_json::json!({
            "version": 7,
            "id": format!("{:032x}", saved + 1),
            "game": game,
            "game_name": game,
            "kind": "auto",
            "created": saved * 1000,
            "duration": 30 * 10_000_000,
            "video": {
                "codec": "av1", "width": 320, "height": 180, "bitrate": 1_000_000, "hdr": false,
                "frame_rate": { "num": 30, "den": 1 }
            },
            "markers": markers,
            "facets": facets
        }))
        .unwrap()
    }

    #[test]
    fn clips_of_one_map_close_together_are_one_match() {
        let office =
            |saved, markers: &[(&str, i64)]| clip("cs2", Some("cs_office"), saved, markers);
        let clips = [
            office(2_000, &[("headshot", 3), ("death", 5), ("one_tap", 9), ("multi_kill", 9)]),
            office(1_000, &[("kill", 3)]),
            // Its start lies 10 minutes after the end of the one before.
            office(2_630, &[]),
            office(3_261, &[]),
            clip("cs2", Some("de_dust2"), 1_100, &[]),
            clip("cs2", None, 1_000, &[]),
        ];
        let found = of(&clips.iter().collect::<Vec<_>>());
        let session = |started, title: &str, kills| {
            Some(Arc::new(Session { started, title: title.to_owned(), kills }))
        };
        // 1000 s and 2000 s lie too far apart.
        assert_eq!(found[1], session(970_000, "Deathmatch on cs_office", 1));
        assert_eq!(found[0], session(1_970_000, "Deathmatch on cs_office", 2));
        assert_eq!(found[2], found[0]);
        assert_eq!(found[3], session(3_231_000, "Deathmatch on cs_office", 0));
        assert_eq!(found[4], session(1_070_000, "Deathmatch on de_dust2", 0));
        assert_eq!(found[5], None);
    }

    #[test]
    fn a_kill_is_told_from_its_streak_and_from_other_moments() {
        let sidecar =
            clip("cs2", None, 0, &[("one_tap", 1), ("headshot", 1), ("kill", 1), ("death", 2)]);
        for kill in ["one_tap", "headshot", "kill"] {
            assert!(is_kill(&sidecar, kill), "{kill}");
        }
        for other in ["death", "multi_kill", "unknown"] {
            assert!(!is_kill(&sidecar, other), "{other}");
        }
    }

    #[test]
    fn a_recording_keeps_its_start() {
        let mut sidecar = clip("cs2", None, 100, &[]);
        assert_eq!(span(&sidecar), (70_000, 100_000));
        sidecar.kind = ClipKind::Recording;
        assert_eq!(span(&sidecar), (100_000, 130_000));
    }
}
