//! A game's picture where Steam has none: the user's own picture, and the icon of the
//! game's program file. The settings' Games tiles and game pages look in this order ([`pick`]
//! orders 1, 2 and 4; the settings' `ui::art::lookup` puts the built-in art at 3):
//!
//! 1. **The user's own picture** ([`own`], [`set_own`], [`remove_own`]): a JPEG or PNG the user
//!    chose for the game. It is decoded once, scaled down to at most [`OWN_MAX_WIDTH`] wide and
//!    stored as a JPEG of ours in the config folder (`AppPaths::game_picture_file`), so moving or
//!    deleting the original loses nothing and a file that is no picture is refused when it is
//!    chosen, not when it is drawn. It is used for the tile and the banner, each cover-cropped.
//! 2. **Steam's own picture** (`crate::steam`), for a game Steam has one of.
//! 3. **The built-in art** of an integrated game that installs without Steam too
//!    (`bsp_games::builtin_art`).
//! 4. **The program's icon** ([`program_icon`]): the icon in the game's program file on the disk,
//!    when the app knows that file (Programs, below). It is read from the file, never from a
//!    running process (rule `anticheat`), through the shell's `SHDefExtractIconW`, and drawn
//!    whole, centred on the plain fill.
//! 5. Nothing: the tile shows the name, the banner its plain fill.
//!
//! **Programs** ([`programs`], [`remember_program`]): the recorder keeps only the file names of
//! a game's executables (`games.json`), so the full path of a program file is known only when the
//! user added the game by it (Add a game). The app keeps that path in `game-programs.json` in the
//! config folder, by the game the recorder answered with, as the file's only writer; a damaged
//! file reads as no programs. Nothing here goes past the disk (rule `desktop`, Network).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use bsp_model::game::GameId;
use serde::{Deserialize, Serialize};

use crate::library::picture::{self, Picture};
use crate::{AppPaths, atomic, platform};

/// The widest an own picture is stored (our own number: a banner across a 2560 px window).
pub const OWN_MAX_WIDTH: u32 = 2560;
/// The JPEG quality of a stored own picture, 0 to 1 (our own number: a banner, not a thumbnail).
const OWN_QUALITY: f32 = 0.85;
/// The size a program's icon is asked for, in pixels: the shell's largest icon size.
pub const ICON_SIZE: u32 = 256;
/// The format version of `game-programs.json` this build writes.
const PROGRAMS_VERSION: u32 = 1;

/// Where a game's picture comes from ([`pick`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The user's own picture file, to cover-crop.
    Own(PathBuf),
    /// Steam's picture file, to cover-crop.
    Steam(PathBuf),
    /// The program file whose icon is drawn whole.
    Icon(PathBuf),
}

/// The picture of a game from what is there, in the module doc's order: the user's `own`, then
/// `steam`'s, then the icon of `program`; `None` when none is there.
pub fn pick(
    own: Option<PathBuf>,
    steam: Option<PathBuf>,
    program: Option<PathBuf>,
) -> Option<Source> {
    own.map(Source::Own).or_else(|| steam.map(Source::Steam)).or_else(|| program.map(Source::Icon))
}

/// The user's own picture of `game`, when there is one.
pub fn own(paths: &AppPaths, game: &GameId) -> Option<PathBuf> {
    let file = paths.game_picture_file(game);
    file.is_file().then_some(file)
}

/// Makes the picture file `source` (JPEG or PNG) `game`'s own picture: decoded, scaled down to at
/// most [`OWN_MAX_WIDTH`] and stored as our JPEG, atomically. An error names `source` when it is
/// no picture or cannot be read.
pub fn set_own(paths: &AppPaths, game: &GameId, source: &Path) -> io::Result<()> {
    let bytes = std::fs::read(source).map_err(|error| crate::at_path(error, source))?;
    let Picture { width, height, pixels } = picture::decode(&bytes, OWN_MAX_WIDTH)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the file is no JPEG or PNG"))?;
    let jpeg = platform::encode_jpeg(width, height, &pixels, OWN_QUALITY)?;
    atomic::write(&paths.game_picture_file(game), &jpeg)
}

/// Takes `game`'s own picture away; one that is not there is no error.
pub fn remove_own(paths: &AppPaths, game: &GameId) -> io::Result<()> {
    match std::fs::remove_file(paths.game_picture_file(game)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The icon of the program file `exe` at [`ICON_SIZE`] (module doc, 3.); an error when the file
/// is gone or holds no icon.
pub fn program_icon(exe: &Path) -> io::Result<Picture> {
    let platform::Rgba { width, height, pixels } = platform::program_icon(exe, ICON_SIZE)?;
    Ok(Picture { width, height, pixels })
}

/// `game-programs.json` as it is read and written (module doc, Programs).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Programs {
    version: u32,
    programs: BTreeMap<GameId, PathBuf>,
}

/// The program file of each game the user added by it (module doc, Programs).
pub fn programs(paths: &AppPaths) -> BTreeMap<GameId, PathBuf> {
    let bytes = std::fs::read(paths.game_programs_file()).unwrap_or_default();
    serde_json::from_slice::<Programs>(&bytes).map(|file| file.programs).unwrap_or_default()
}

/// Remembers `exe` as the program file of `game` (module doc, Programs), atomically.
pub fn remember_program(paths: &AppPaths, game: &GameId, exe: &Path) -> io::Result<()> {
    let mut programs = programs(paths);
    programs.insert(game.clone(), exe.to_path_buf());
    let file = Programs { version: PROGRAMS_VERSION, programs };
    atomic::write_json(&paths.game_programs_file(), &file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_own_picture_wins_then_steam_then_the_program_icon_and_none_is_made_up() {
        let own = PathBuf::from("own.jpg");
        let (steam, exe) = (PathBuf::from("hero.jpg"), PathBuf::from("g.exe"));
        let all = pick(Some(own.clone()), Some(steam.clone()), Some(exe.clone()));
        assert_eq!(all, Some(Source::Own(own.clone())));
        assert_eq!(pick(Some(own.clone()), None, None), Some(Source::Own(own)));
        assert_eq!(pick(None, Some(steam.clone()), Some(exe.clone())), Some(Source::Steam(steam)));
        assert_eq!(pick(None, None, Some(exe.clone())), Some(Source::Icon(exe)));
        assert_eq!(pick(None, None, None), None);
    }

    #[test]
    fn an_own_picture_is_stored_as_our_jpeg_and_removing_it_twice_is_no_error() {
        let scratch = Scratch::new("own-picture");
        let paths = scratch.paths();
        let game = GameId::new("league-of-legends");
        assert_eq!(own(&paths, &game), None);
        let (width, height) = (3000_u32, 1000_u32);
        let pixels: Vec<u8> = (0..width * height).flat_map(|_| [20, 120, 220, 255]).collect();
        let original = scratch.path().join("chosen.jpg");
        std::fs::write(&original, platform::encode_jpeg(width, height, &pixels, 0.9).unwrap())
            .unwrap();
        set_own(&paths, &game, &original).unwrap();
        std::fs::remove_file(&original).unwrap();
        let stored = own(&paths, &game).expect("kept although the original went");
        assert_eq!(stored, paths.config_dir().join("game-pictures").join("league-of-legends.jpg"));
        let read = picture::decode(&std::fs::read(&stored).unwrap(), u32::MAX).unwrap();
        assert_eq!((read.width, read.height), (OWN_MAX_WIDTH, 853), "scaled down, aspect kept");
        remove_own(&paths, &game).unwrap();
        assert_eq!(own(&paths, &game), None);
        remove_own(&paths, &game).unwrap();
    }

    #[test]
    fn a_file_that_is_no_picture_is_refused_and_leaves_no_picture() {
        let scratch = Scratch::new("own-picture-refused");
        let paths = scratch.paths();
        let game = GameId::new("Hades");
        let text = scratch.path().join("notes.png");
        std::fs::write(&text, b"not a picture").unwrap();
        let error = set_own(&paths, &game, &text).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(set_own(&paths, &game, &scratch.path().join("gone.png")).is_err());
        assert_eq!(own(&paths, &game), None);
    }

    #[test]
    fn remembered_programs_read_back_and_a_damaged_file_reads_as_none() {
        let scratch = Scratch::new("game-programs");
        let paths = scratch.paths();
        assert!(programs(&paths).is_empty());
        let hades = GameId::new("Hades");
        remember_program(&paths, &hades, Path::new(r"D:\Games\Hades\Hades.exe")).unwrap();
        remember_program(&paths, &GameId::new("Celeste"), Path::new(r"D:\Celeste.exe")).unwrap();
        let read = programs(&paths);
        assert_eq!(read.len(), 2);
        assert_eq!(read.get(&hades), Some(&PathBuf::from(r"D:\Games\Hades\Hades.exe")));
        atomic::write(&paths.game_programs_file(), b"{damaged").unwrap();
        assert!(programs(&paths).is_empty());
    }

    /// The shell reads the icon out of a program file on the disk: Windows' own Notepad here.
    #[test]
    fn a_program_files_icon_is_read_from_the_disk_and_a_missing_file_has_none() {
        let windows = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let icon = program_icon(&windows.join("System32").join("notepad.exe")).unwrap();
        assert!(icon.width > 0 && icon.width <= ICON_SIZE && icon.width == icon.height);
        assert_eq!(icon.pixels.len(), (icon.width * icon.height * 4) as usize);
        assert!(icon.pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0), "not empty");
        assert!(program_icon(Path::new(r"C:\no such folder\game.exe")).is_err());
    }
}
