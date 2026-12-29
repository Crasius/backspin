//! The app's move of clips: the clips it has on their way now, for the storage add-ons
//! ([`on_the_way`]), and the copy of a clip into a folder outside the library ([`folder`]).
//!
//! The move is the app's (`bsp_app`, the add-on host's `moving`), and it writes down which clip is
//! on its way and whose videos it fetched before anything happens to them
//! ([`crate::AppPaths::clip_move_file`]). An add-on's own rules must leave those clips alone: a
//! video that is on this PC only for the move is no clip that got old here, and one the move still
//! needs is not to be removed after an upload. So the add-ons read that file ([`on_the_way`]);
//! only the app writes it.

pub mod folder;

use std::path::Path;

use bsp_model::ids::ClipId;
use serde::Deserialize;

/// What an add-on needs of the app's file; the rest is the app's own.
#[derive(Default, Deserialize)]
#[serde(default)]
struct OnTheWay {
    current: Option<ClipId>,
    fetched: Vec<ClipId>,
}

/// The clip on its way and the clips whose video is here only for the move, as `file` says now.
/// Without a move, or with a file that does not read, there are none.
pub fn on_the_way(file: &Path) -> Vec<ClipId> {
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    let read = serde_json::from_slice::<Option<OnTheWay>>(&bytes);
    let moving = read.unwrap_or_else(|error| {
        tracing::warn!("The app's move of clips does not read: {error}");
        None
    });
    let moving = moving.unwrap_or_default();
    moving.fetched.into_iter().chain(moving.current).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_clip_on_its_way_and_the_fetched_ones_are_named() {
        let scratch = Scratch::new("clip-move");
        let file = scratch.paths().clip_move_file();
        assert_eq!(on_the_way(&file), [], "no move");
        let (a, b) = (ClipId::from_u128(1), ClipId::from_u128(2));
        let text = format!(r#"{{"from":"x","waiting":["{a}"],"current":"{a}","fetched":["{b}"]}}"#);
        for (text, clips) in [(text.as_str(), vec![b, a]), ("null", vec![]), ("{", vec![])] {
            crate::atomic::write(&file, text.as_bytes()).unwrap();
            assert_eq!(on_the_way(&file), clips, "{text}");
        }
    }
}
