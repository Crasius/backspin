//! What the user chose in the add-on's page, one JSON file in the add-on's folder. Every switch
//! starts off: each one writes into the user's clips, the disk or a game's folder, or asks
//! a service.

use std::path::Path;
use std::{fs, io};

use bsp_store::atomic::write_json;
use serde::{Deserialize, Serialize};

use crate::play::Options;

const FILE: &str = "switches.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "one switch of the page each")]
pub struct Prefs {
    /// Read the score of Counter-Strike 2 ([`crate::cs2`]).
    pub cs2: bool,
    /// Follow Deadlock's matches, which asks a public service about each ([`crate::deadlock`]).
    pub deadlock: bool,
    /// Tag the clips of a match ([`crate::tagging`]).
    pub tags: bool,
    /// Make the highlights video when a match ends.
    pub highlights: bool,
    /// Make the play of the game when a match ends ([`crate::play`]).
    pub play: bool,
    /// Record whole matches ([`crate::whole`]).
    pub whole: bool,
    /// How a play of the game is made.
    pub options: Options,
}

/// The switches kept in `folder`; those of a file that does not read are off.
pub fn read(folder: &Path) -> Prefs {
    let Ok(text) = fs::read(folder.join(FILE)) else { return Prefs::default() };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        tracing::warn!("The add-on's settings do not read: {error}");
        Prefs::default()
    })
}

pub fn write(folder: &Path, prefs: Prefs) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    write_json(&folder.join(FILE), &prefs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switches_are_kept_and_start_off() {
        let folder = std::env::temp_dir().join(format!("bsp-prefs-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        assert_eq!(read(&folder), Prefs::default());
        let options = Options { name: false, before: 8_000, ..Options::default() };
        let prefs = Prefs { tags: true, options, ..Prefs::default() };
        write(&folder, prefs).unwrap();
        assert_eq!(read(&folder), prefs);
        // A file from before the play had options, and one with a part of them.
        fs::write(folder.join(FILE), r#"{"play":true}"#).unwrap();
        assert_eq!(read(&folder), Prefs { play: true, ..Prefs::default() });
        fs::write(folder.join(FILE), r#"{"options":{"system":false}}"#).unwrap();
        let options = Options { system: false, ..Options::default() };
        assert_eq!(read(&folder), Prefs { options, ..Prefs::default() });
        fs::write(folder.join(FILE), "{").unwrap();
        assert_eq!(read(&folder), Prefs::default());
        fs::remove_dir_all(folder).unwrap();
    }
}
