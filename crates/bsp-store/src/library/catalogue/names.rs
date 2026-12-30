//! Names as Windows compares them: without case. Two programs spell the clips folder in two ways, the
//! user gives a game's folder other capitals or ends it in a `\`, and all of it is one place. So rows
//! are found by a name's key ([`key`]), and next to it stands how the disk spells it, which is what is
//! shown.

use std::path::{Path, PathBuf};

use crate::platform::upper;

/// What is the same for each spelling of `name` and for no other name.
pub(in crate::library) fn key(name: &str) -> String {
    if name.is_ascii() { name.to_ascii_uppercase() } else { upper(name) }
}

/// [`key`] of a whole path, however its parts are joined; `None` for one that is no Unicode, which no
/// row can hold.
pub(in crate::library) fn key_of(path: &Path) -> Option<String> {
    // What a path begins with keeps its own strokes among its parts.
    let path = PathBuf::from(path.to_str()?.replace('/', r"\"));
    path.components().collect::<PathBuf>().to_str().map(key)
}

/// A folder the user's clips may be in: the clips folder or the fallback folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Root {
    pub path: PathBuf,
    pub key: String,
}

impl Root {
    pub fn of(path: &Path) -> Self {
        let key = key_of(path).unwrap_or_else(|| path.to_string_lossy().to_uppercase());
        Self { path: path.to_owned(), key }
    }
}

/// Where a clip's video is, or was, by its keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Name {
    pub folder: String,
    /// The folder above it, the root of a game's folder.
    pub above: String,
    pub stem: String,
}

impl Name {
    pub fn of(video: &Path) -> Option<Self> {
        let folder = video.parent()?;
        let above = folder.parent().and_then(key_of).unwrap_or_default();
        Some(Self { folder: key_of(folder)?, above, stem: key(video.file_stem()?.to_str()?) })
    }

    /// Whether the clip is one of the library in `root`: beside the folders of the games or in one.
    pub fn is_in(&self, root: &Root) -> bool {
        self.folder == root.key || self.above == root.key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the file system has it, and not as a language would.
    #[test]
    fn a_name_has_one_key_in_every_case_and_no_other_name_has_it() {
        for (one, other) in [("Clip ä é", "CLIP Ä É"), ("ñandú", "ÑANDÚ"), ("клип", "КЛИП")]
        {
            assert_eq!(key(one), key(other), "{one}");
        }
        for (one, other) in [("straße", "strasse"), ("ı", "i"), ("ä", "a")] {
            assert_ne!(key(one), key(other), "{one}");
        }
    }

    /// Regression (Astra, 30 December): a clips folder that was typed with a `\` at its end was not
    /// the folder its clips are in, and the library was empty.
    #[test]
    fn a_folder_has_one_key_however_it_is_written() {
        let folders = [
            (r"D:\Clips", vec![r"D:\Clips\", "D:/Clips", r"D:\\Clips\\", r"d:\clips\."]),
            (r"\\nas\clips\Ace", vec![r"\\NAS\clips\Ace\", "//nas/clips/Ace"]),
        ];
        for (folder, others) in folders {
            let own = Root::of(Path::new(folder));
            for other in others {
                assert_eq!(Root::of(Path::new(other)).key, own.key, "{other}");
            }
        }
        // The root of a drive or a share is what its folders lie in.
        for (root, video) in [
            (r"D:\", r"D:\cs2\a.mp4"),
            (r"\\nas\clips", r"\\nas\clips\cs2\a.mp4"),
            (r"\\nas\clips\", r"\\nas\clips\cs2\a.mp4"),
        ] {
            let name = Name::of(Path::new(video)).unwrap();
            assert!(name.is_in(&Root::of(Path::new(root))), "{root}: {name:?}");
        }
    }
}
