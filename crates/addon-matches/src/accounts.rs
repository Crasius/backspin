//! The player's Riot accounts, one `name#tag` a line in a text file the player may edit: every
//! account that signs in on this PC is added, so the clips of each find their match whichever is
//! signed in.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// The accounts kept in `folder`.
pub fn read(folder: &Path) -> Vec<String> {
    let text = fs::read_to_string(file(folder)).unwrap_or_default();
    let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    lines.filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

/// Adds `riot_id` to those of `folder`, unless it is there.
pub fn add(folder: &Path, riot_id: &str) -> io::Result<()> {
    let mut all = read(folder);
    if all.iter().any(|kept| kept.to_lowercase() == riot_id.to_lowercase()) {
        return Ok(());
    }
    all.push(riot_id.to_owned());
    fs::create_dir_all(folder)?;
    fs::write(file(folder), all.join("\n") + "\n")
}

fn file(folder: &Path) -> PathBuf {
    folder.join("accounts.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_kept_once_beside_those_the_player_wrote() {
        let folder = std::env::temp_dir().join(format!("bsp-accounts-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        assert_eq!(read(&folder), Vec::<String>::new());
        add(&folder, "Me#LAN").unwrap();
        fs::write(file(&folder), "\u{feff}Me#LAN\r\n\r\n mi ñu#TWO ").unwrap();
        add(&folder, "me#lan").unwrap();
        add(&folder, "Third#X").unwrap();
        assert_eq!(read(&folder), ["Me#LAN", "mi ñu#TWO", "Third#X"]);
        fs::remove_dir_all(folder).unwrap();
    }
}
