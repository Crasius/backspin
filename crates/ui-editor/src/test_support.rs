//! The sample pictures for the shots of the stage and the library, test only.
//!
//! The shots use sixteen pictures, `cs1.jpg` to `cs16.jpg`: the stills of the fixture clips in the
//! main checkout's `tmp/fixture-clips/cs2` (never in the repository), newest first, so the shots
//! show what the app draws from real stills (a worktree finds the main checkout through its `.git`
//! file). Picture `n` (`cs<n + 1>.jpg`) is the folder's `n`-th `.jpg` newest first by name, round
//! again past the last. With no folder or no `.jpg` there is no picture and the shots draw grey;
//! their rects hold all the same.

use std::fs;
use std::path::{Path, PathBuf};

/// The fixture stills, under the main checkout.
const FIXTURES: &str = "tmp/fixture-clips/cs2";

/// The folder the sample pictures come from (module doc), if there is one.
pub fn picture_folder() -> Option<PathBuf> {
    // At run time: a target folder seeded from another checkout keeps that one's path in `env!`.
    let crate_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?);
    let folder = main_checkout(&crate_dir.join("../.."))?.join(FIXTURES);
    folder.is_dir().then_some(folder)
}

/// The sample picture `n` (`cs<n + 1>.jpg`) in `folder` (module doc), if the folder has any.
pub fn board_picture(folder: &Path, n: usize) -> Option<PathBuf> {
    let mut stills: Vec<PathBuf> = fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "jpg"))
        .collect();
    stills.sort_by(|a, b| b.cmp(a));
    let count = stills.len();
    (count > 0).then(|| stills.swap_remove(n % count))
}

/// The main checkout of the checkout at `root`: `root` itself, or for a worktree the folder that
/// holds the `.git` folder its `.git` file points into (`gitdir: <main>/.git/worktrees/<name>`).
fn main_checkout(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    if git.is_dir() {
        return Some(root.to_path_buf());
    }
    let pointer = fs::read_to_string(git).ok()?;
    let gitdir = PathBuf::from(pointer.trim().strip_prefix("gitdir:")?.trim());
    let dot_git =
        gitdir.ancestors().find(|folder| folder.file_name().is_some_and(|n| n == ".git"))?;
    dot_git.parent().map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;

    use super::{board_picture, main_checkout};

    #[test]
    fn a_board_picture_is_the_stills_newest_first_round_again() {
        let dir = TempDir::new("board-pictures");
        for name in ["a 23-20-00.jpg", "a 23-39-33.jpg", "a 23-21-31.mp4", "notes.json"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        let named = |n| board_picture(dir.path(), n).and_then(|p| Some(p.file_name()?.to_owned()));
        assert_eq!(named(0).unwrap(), "a 23-39-33.jpg", "newest first by name");
        assert_eq!(named(1).unwrap(), "a 23-20-00.jpg", "stills only");
        assert_eq!(named(2).unwrap(), "a 23-39-33.jpg", "round again past the last");
        let empty = TempDir::new("board-pictures-none");
        assert!(board_picture(empty.path(), 0).is_none(), "no still, no picture");
    }

    #[test]
    fn a_worktree_finds_its_main_checkout_through_its_git_file() {
        let dir = TempDir::new("main-checkout");
        let main = dir.path().join("main");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(main.join(".git/worktrees/tree")).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        let pointer = format!("gitdir: {}\n", main.join(".git/worktrees/tree").display());
        std::fs::write(tree.join(".git"), pointer).unwrap();
        assert_eq!(main_checkout(&tree), Some(main.clone()));
        assert_eq!(main_checkout(&main), Some(main), "the main checkout is its own");
        assert_eq!(main_checkout(dir.path()), None, "no checkout");
    }
}
