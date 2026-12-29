//! What add-ons' views showed last, kept over a restart, so the first frame is whole without a
//! host ([`ui_view::Kept`]).
//!
//! All of it is read once, before the window opens, and written by one thread. **Bound:** at most
//! [`MOST`] views of at most [`LARGEST`] bytes; a larger one is not kept, and a folder with more
//! starts empty. It holds nothing that cannot be shown again, so a file that does not read is no
//! view, and a write that fails costs a moment of the next start.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use ui_view::Kept;

const MOST: usize = 200;
const LARGEST: usize = 256 * 1024;

/// Keeps nothing.
pub struct Nothing;

impl Kept for Nothing {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

/// The views in a folder. What waits to be written is on the disk once it is dropped.
pub struct Folder {
    views: RefCell<HashMap<String, Vec<u8>>>,
    writes: Option<Sender<(String, Vec<u8>)>>,
    writer: Option<JoinHandle<()>>,
}

impl Folder {
    /// Reads `folder` and starts its writer.
    pub fn open(folder: PathBuf) -> Self {
        let views = read(&folder);
        let (sender, incoming) = mpsc::channel::<(String, Vec<u8>)>();
        let thread = std::thread::Builder::new().name("kept-views".to_owned()).spawn(move || {
            // Of what waits, the newest of each view is enough.
            while let Ok(first) = incoming.recv() {
                let mut waiting = HashMap::from([first]);
                waiting.extend(incoming.try_iter());
                for (name, content) in waiting {
                    let file = folder.join(name);
                    let _not_kept = if content.is_empty() {
                        std::fs::remove_file(&file)
                    } else {
                        bsp_store::atomic::write(&file, &content)
                    };
                }
            }
        });
        let thread = thread.ok();
        let writes = thread.is_some().then_some(sender);
        Self { views: RefCell::new(views), writes, writer: thread }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.writes = None;
        if let Some(writer) = self.writer.take() {
            let _a_panic_is_in_the_log = writer.join();
        }
    }
}

fn read(folder: &Path) -> HashMap<String, Vec<u8>> {
    let Ok(files) = std::fs::read_dir(folder) else { return HashMap::new() };
    let files: Vec<PathBuf> = files.flatten().map(|file| file.path()).collect();
    if files.len() > MOST {
        let _still_there = std::fs::remove_dir_all(folder);
        return HashMap::new();
    }
    let read = |file: PathBuf| {
        let name = file.file_name()?.to_str()?.to_owned();
        Some((name, std::fs::read(&file).ok()?))
    };
    files.into_iter().filter_map(read).collect()
}

/// A view's name as a file's: what a file name cannot hold is written as its number.
fn file_name(key: &str) -> String {
    let mut name = String::with_capacity(key.len());
    for c in key.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_') {
            name.push(c);
        } else {
            let _never_fails = write!(name, "%{:x}", u32::from(c));
        }
    }
    name
}

impl Kept for Folder {
    fn load(&self, key: &str) -> Option<Vec<u8>> {
        self.views.borrow().get(&file_name(key)).cloned()
    }

    fn keep(&self, key: &str, content: &[u8]) {
        let name = file_name(key);
        let mut views = self.views.borrow_mut();
        if content.is_empty() {
            if let (Some(_), Some(writes)) = (views.remove(&name), &self.writes) {
                // The writer ends only with this folder.
                let _ended = writes.send((name, Vec::new()));
            }
            return;
        }
        let is_same = views.get(&name).is_some_and(|known| known == content);
        let has_room = views.len() < MOST || views.contains_key(&name);
        if is_same || content.len() > LARGEST || !has_room {
            return;
        }
        views.insert(name.clone(), content.to_vec());
        if let Some(writes) = &self.writes {
            // The writer ends only with this folder.
            let _ended = writes.send((name, content.to_vec()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_is_there_again_after_a_restart_and_only_under_its_own_name() {
        let folder = std::env::temp_dir().join(format!("bsp-kept-views-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let key = "matches/Card/league-of-legends";
        std::fs::write(folder.join(file_name(key)), b"last").unwrap();
        let kept = Folder::open(folder.clone());
        assert_eq!(kept.load(key).as_deref(), Some(b"last".as_slice()));
        assert_eq!(kept.load("matches/card/league-of-legends"), None, "another view");
        kept.keep(key, &[]);
        assert_eq!(kept.load(key), None, "thrown away");
        kept.keep("matches/card/new", b"new");
        drop(kept);
        let kept = Folder::open(folder.clone());
        assert_eq!(kept.load(key), None, "gone from the disk too");
        assert_eq!(kept.load("matches/card/new").as_deref(), Some(b"new".as_slice()));
        drop(kept);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
