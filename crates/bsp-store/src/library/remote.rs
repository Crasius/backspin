//! A clip that lies whole on an add-on's target and that this PC does not know joins the library
//! as a clip only on that copy ([`add_remote`]): its sidecar, its picture and its input track are
//! written, its video stays where it is. So a library comes back on another PC, or after the clips
//! folder was lost. An input track that still lies there though the sidecar says it was removed stays
//! out.
//!
//! The sidecar is the one that went up with the clip, kept as JSON, so what a newer version wrote
//! into it stays. Its copies are replaced by the one the caller found: the others name places as
//! another PC had them set up. The mark of a clip brought back goes, since the video is not here.

use std::io;
use std::sync::{Mutex, PoisonError};

use bsp_model::clip::{ClipCopy, Sidecar};
use serde_json::{Map, Value};

use super::ops::{self, file_stem_for};
use super::patch::{BROUGHT_BACK, came_back, raise_version};
use super::{ClipEntry, catalogue, input, picture, read_listed};
use crate::{AppPaths, atomic};

/// Held from the choice of a name until its sidecar stands: two clips of one name that join at once
/// would take the same one.
static NAMING: Mutex<()> = Mutex::new(());

/// What lies beside the video of a clip on a target, as far as it is there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Beside<'a> {
    pub picture: Option<&'a [u8]>,
    pub input: Option<&'a [u8]>,
}

/// Adds the clip whose sidecar's bytes are `json` as one only on `copy` (module doc). `name` is
/// the stem of its files where they lie; here it takes ` (2)` and so on when another clip has it.
/// The caller looked that no clip of the library has this id. The sidecar goes last, so whoever
/// finds it finds the others.
pub fn add_remote(
    paths: &AppPaths,
    json: &[u8],
    (name, beside): (&str, Beside<'_>),
    copy: &ClipCopy,
) -> io::Result<ClipEntry> {
    let sidecar: Sidecar = serde_json::from_slice(json).map_err(unreadable)?;
    let mut file: Map<String, Value> = serde_json::from_slice(json).map_err(unreadable)?;
    for field in ["copies", "cloud", BROUGHT_BACK] {
        file.remove(field);
    }
    came_back(&mut file, copy.addon.as_str());
    let copies = vec![serde_json::to_value(copy).map_err(unreadable)?];
    file.insert("copies".to_owned(), Value::Array(copies));
    raise_version(&mut file);
    let stem = file_stem_for(name).unwrap_or_else(|| sidecar.id.to_string());
    let _naming = NAMING.lock().unwrap_or_else(PoisonError::into_inner);
    let video_path = ops::free_name(&paths.game_dir(&sidecar.game)?, &stem)?;
    if let Some(picture) = beside.picture {
        atomic::write(&picture::picture_path(&video_path), picture)?;
    }
    if let Some(input) = beside.input.filter(|_| !sidecar.input_removed) {
        atomic::write(&input::input_path(&video_path), input)?;
    }
    atomic::write_json(&video_path.with_extension("json"), &Value::Object(file))?;
    catalogue::step(&[&video_path]);
    read_listed(&video_path)
}

fn unreadable(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use bsp_model::clip::ClipKind;
    use bsp_model::ids::ClipId;
    use bsp_model::units::ByteSize;

    use super::*;
    use crate::library::scan;
    use crate::scratch::{Scratch, copy_of, entry, sidecar, write_clip};

    /// The clip is listed as one only on the copy that was found, under the name it had, with its
    /// picture and its input track; what the sidecar says that this build does not know stays, and what was true on the
    /// other PC alone goes.
    #[test]
    fn a_clip_found_on_a_target_joins_the_library_without_its_video() {
        let scratch = Scratch::new("add-remote");
        let paths = scratch.paths();
        write_clip(&paths, "Ace", &sidecar(1, "cs2", ClipKind::Manual, 1_000), b"another clip");
        let own = sidecar(2, "cs2", ClipKind::Auto, 2_000);
        let mut json = serde_json::to_value(&own).unwrap();
        json["title"] = "Clutch".into();
        json["brought_back"] = true.into();
        json["from_a_newer_version"] = 7.into();
        json["copies"] = serde_json::json!([{ "addon": "share", "label": "NAS", "target": "nas",
            "size": 1, "file_modified": 1, "recorded": 1, "stands_for_video": true }]);
        let json = serde_json::to_vec(&json).unwrap();
        let copy = copy_of(&entry(own.clone(), ByteSize::from_bytes(5)), true);

        let game = paths.game_dir(&own.game).unwrap();
        fs::write(game.join("Clutch 1.json"), b"{}").unwrap();
        let beside = Beside { picture: Some(b"jpeg"), input: Some(b"track") };
        let added = add_remote(&paths, &json, ("Clutch 1", beside), &copy).unwrap();
        assert_eq!(added.video_path, game.join("Clutch 1 (2).mp4"), "a taken name stays");
        assert_eq!(fs::read(picture::picture_path(&added.video_path)).unwrap(), b"jpeg");
        assert_eq!(fs::read(input::input_path(&added.video_path)).unwrap(), b"track");
        assert_eq!(added.sidecar.title.as_deref(), Some("Clutch"));
        assert_eq!(added.sidecar.copies, std::slice::from_ref(&copy), "the NAS was the other PC's");
        assert!(!added.sidecar.brought_back);
        let file: Value = serde_json::from_slice(&fs::read(&added.sidecar_path).unwrap()).unwrap();
        assert_eq!(file["from_a_newer_version"], 7);
        assert_eq!(scan(&paths).remote_only, [added]);

        let removed = Sidecar { id: ClipId::from_u128(3), input_removed: true, ..own };
        let json_of_it = serde_json::to_vec(&removed).unwrap();
        let without = add_remote(&paths, &json_of_it, ("Quiet", beside), &copy).unwrap();
        assert!(!input::input_path(&without.video_path).exists(), "it lies there, but was removed");

        let out = add_remote(&paths, &json, ("../../up", Beside::default()), &copy).unwrap();
        assert_eq!(out.video_path.parent(), Some(&*game), "a name leads out of no folder");
        assert!(add_remote(&paths, b"[]", ("x", Beside::default()), &copy).is_err());
    }
}
