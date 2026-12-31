//! What the disk says of a goal before a move starts ([`Ground`]): how much is free, whether the
//! folder is one a move may go to, and which clips are in it already. A network drive that is away
//! answers after tens of seconds, so a thread of its own asks ([`Reading`]) and wakes the window.
//!
//! **The library is no goal.** Its folder, one inside it and one above it are refused, by the paths
//! Windows gives them, so a mapped drive and a link to it count as the folder they lead to: a copy
//! there would be the clip itself, or a second clip of the library.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use bsp_store::library::ClipEntry;
use bsp_store::library::clip_move::folder::{find_in_folder, reach_folder};
use egui::Context;
use ui_settings::FreeSpace;

/// Why a move cannot go to a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is away or cannot be read.
    Away,
    /// It is in the library or holds it.
    Library,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ground {
    /// The bytes free on its drive, when it says so.
    pub free: Option<u64>,
    /// The bytes of the clips in it already; looked for only where the room is short without them.
    pub there: u64,
    pub refused: Option<Refused>,
}

/// A question about the folder `at`.
pub struct Asks {
    pub at: PathBuf,
    /// The clips a move to a folder takes; `None` for this PC, whose folder is the library's.
    pub clips: Option<Vec<Arc<ClipEntry>>>,
    /// The folders of the library.
    pub library: [PathBuf; 2],
    pub free: FreeSpace,
}

/// The answer to one question at a time; the last one stays until the next is there.
#[derive(Default)]
pub struct Reading {
    coming: Option<Receiver<Ground>>,
    last: Option<Ground>,
}

impl Reading {
    /// Asks anew; `keeps` the last answer until then, for the same folder and clips.
    pub fn ask(&mut self, ctx: &Context, asks: Asks, keeps: bool) {
        let (sender, coming) = channel();
        self.coming = Some(coming);
        self.last = self.last.filter(|_| keeps);
        let ctx = ctx.clone();
        let run = move || {
            // Fails only when the window closed, which then wants no answer.
            let _nobody_waits = sender.send(look(&asks));
            ctx.request_repaint();
        };
        // Without a thread the sender is gone, and the answer is that the folder is away.
        let _no_thread = std::thread::Builder::new().name("clip-move-ground".to_owned()).spawn(run);
    }

    #[cfg(test)]
    pub fn is_coming(&self) -> bool {
        self.coming.is_some()
    }

    /// The last answer, `None` while the first one is on its way.
    pub fn said(&mut self) -> Option<Ground> {
        let coming = self.coming.as_ref().map(Receiver::try_recv);
        match coming {
            Some(Ok(ground)) => (self.coming, self.last) = (None, Some(ground)),
            Some(Err(TryRecvError::Disconnected)) => {
                let away = Ground { refused: Some(Refused::Away), ..Ground::default() };
                (self.coming, self.last) = (None, Some(away));
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        self.last
    }
}

fn look(asks: &Asks) -> Ground {
    let free = |at: &Path| (asks.free)(at).ok().map(bsp_model::units::ByteSize::as_bytes);
    let Some(clips) = &asks.clips else {
        return Ground { free: free(&asks.at), ..Ground::default() };
    };
    let refused = refused(&asks.at, &asks.library);
    if refused.is_some() {
        return Ground { refused, ..Ground::default() };
    }
    let free = free(&asks.at);
    let bytes = |entry: &Arc<ClipEntry>| entry.size.as_bytes();
    let all: u64 = clips.iter().map(bytes).sum();
    let mut there = 0;
    if free.is_some_and(|free| free < all) {
        for entry in clips {
            match find_in_folder(&asks.at, entry) {
                Ok(Some(_)) => there += bytes(entry),
                Ok(None) => {}
                Err(_) => return Ground { refused: Some(Refused::Away), ..Ground::default() },
            }
        }
    }
    Ground { free, there, refused }
}

/// Why no move goes to `folder` (module doc).
fn refused(folder: &Path, library: &[PathBuf; 2]) -> Option<Refused> {
    if reach_folder(folder).is_err() {
        return Some(Refused::Away);
    }
    let Ok(folder) = folder.canonicalize() else { return Some(Refused::Away) };
    let folder = compared(&folder);
    let is_library = library.iter().any(|own| {
        let own = compared(&as_windows_names(own));
        folder.starts_with(&own) || own.starts_with(&folder)
    });
    is_library.then_some(Refused::Library)
}

/// The path Windows gives `path`. What is not there yet hangs below the folder nearest to it that
/// is, so a short name or a link above it counts as well.
fn as_windows_names(path: &Path) -> PathBuf {
    let there = path.ancestors().find_map(|above| Some((above, above.canonicalize().ok()?)));
    let below = there.and_then(|(above, real)| Some(real.join(path.strip_prefix(above).ok()?)));
    below.unwrap_or_else(|| path.to_owned())
}

/// `path` without the prefix of a canonical path and in one case, as Windows compares names.
fn compared(path: &Path) -> PathBuf {
    let words = path.to_string_lossy().to_lowercase();
    let plain = words.strip_prefix(r"\\?\unc\").map(|share| format!(r"\\{share}"));
    PathBuf::from(plain.unwrap_or_else(|| words.trim_start_matches(r"\\?\").to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_goes_neither_into_the_library_nor_to_a_folder_that_holds_it() {
        let root = std::env::temp_dir().join(format!("bsp-app-ground-{}", std::process::id()));
        let (clips, own) = (root.join("a").join("Clips"), root.join("own").join("fallback-clips"));
        for folder in ["a/Clips/CS2", "a/Clips 2", "own", "b"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let library = [clips, own];
        let said = |folder: &str| refused(&root.join(folder), &library);
        for folder in ["a/Clips", "A/CLIPS", "a/Clips/CS2", "a", "", "own", "b/../a/Clips"] {
            assert_eq!(said(folder), Some(Refused::Library), "{folder}");
        }
        assert_eq!((said("a/Clips 2"), said("b")), (None, None));
        assert_eq!(said("c"), Some(Refused::Away));
        let _cleaned = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_library_folder_that_is_not_there_yet_counts_by_its_real_place() {
        let root = std::env::temp_dir().join(format!("bsp-app-ground-link-{}", std::process::id()));
        std::fs::create_dir_all(root.join("real/own")).unwrap();
        // A junction, which needs no rights of its own.
        #[expect(clippy::disallowed_methods, reason = "the test waits for the junction it needs")]
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([root.join("link"), root.join("real")])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let library = [root.join("link/own/fallback-clips"), root.join("link/away")];
        assert_eq!(refused(&root.join("real/own"), &library), Some(Refused::Library));
        let _cleaned = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_share_and_a_drive_compare_without_the_canonical_prefix() {
        assert_eq!(compared(Path::new(r"\\?\UNC\NAS\Clips")), PathBuf::from(r"\\nas\clips"));
        assert_eq!(compared(Path::new(r"\\?\D:\Clips")), PathBuf::from(r"d:\clips"));
    }
}
