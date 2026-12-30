//! A file on its way to its name ([`Unfinished`]): a clip that is written, or the encoded video it is
//! made of. It lies in a folder of the user's and can be gigabytes, so it must not outlive its
//! program.
//!
//! - **Windows deletes it.** It is marked for that as soon as it is there ([`set_doomed`]), and goes with
//!   its handle, however the program ends. Only a whole file loses the mark, and gets its name while
//!   it is still open. Until then nobody else opens it.
//! - **What stays after all** was left by a PC that lost its power, by a drive that does not know the mark,
//!   or by a version before this one. Its name tells it ([`is_one`]): whoever looks at the folder
//!   may delete it, unless somebody has it open.
//! - **What has to outlive its program is none of these**: a download that goes on where it was, or
//!   the old video of a clip while a new one takes its place. Both have the hidden names of
//!   `bsp_store::atomic`, `.<name>.<process>-<number>.tmp`, which nobody may delete by the name.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ};

pub use crate::platform::set_doomed;

/// What the name ends in: `.<name>.<process>-<number>.part`.
const ENDING: &str = ".part";

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A file that goes with this value or its program, unless it [becomes](Self::becomes) one that
/// stays (module doc).
#[derive(Debug)]
pub struct Unfinished {
    file: File,
    path: PathBuf,
    is_doomed: bool,
}

impl Unfinished {
    /// An empty one beside `target`, to be read and written by this one alone. `options` say how it
    /// is opened beyond that.
    pub fn beside(target: &Path, options: &mut OpenOptions) -> io::Result<Self> {
        let name = target.file_name().ok_or(io::ErrorKind::InvalidFilename)?.to_string_lossy();
        options
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            // It gets its name while it is open.
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let own = format!(".{name}.{}-{number}{ENDING}", std::process::id());
            let path = target.with_file_name(own);
            match options.open(&path) {
                // Left by a program that had this one's number.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                file => {
                    let file = file?;
                    let is_doomed = set_doomed(&file, true).is_ok();
                    return Ok(Self { file, path, is_doomed });
                }
            }
        }
    }

    pub const fn file(&self) -> &File {
        &self.file
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// It is whole: it gets the name `target` in its folder, in the place of a file that has it. On an
    /// error it goes.
    pub fn becomes(mut self, target: &Path) -> io::Result<()> {
        if self.is_doomed {
            set_doomed(&self.file, false)?;
            self.is_doomed = false;
        }
        fs::rename(&self.path, target)
    }
}

impl Write for Unfinished {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&self.file).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&self.file).flush()
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if !self.is_doomed {
            // One that has its name by now is not there under this one.
            let _gone = fs::remove_file(&self.path);
        }
    }
}

/// Whether a file called `name` is an [`Unfinished`], or what a version before it left of a clip that
/// it made again: the half video, `.<clip>.mp4.<process>-<number>.tmp.part`, or the encoded one,
/// `..<clip>.mp4.<process>-<number>.tmp.<process>-<number>.tmp`.
pub fn is_one(name: &str) -> bool {
    let is_new_or_half = |own| target_of(own).is_some() || is_of_a_clip(own);
    name.strip_suffix(ENDING).is_some_and(is_new_or_half)
        || name.strip_suffix(".tmp").and_then(target_of).is_some_and(is_of_a_clip)
}

/// The target of `.<target>.<process>-<number>`.
fn target_of(own: &str) -> Option<&str> {
    let (target, maker) = own.strip_prefix('.')?.rsplit_once('.')?;
    let (process, number) = maker.split_once('-')?;
    let is_number = |own: &str| own.parse::<u64>().is_ok_and(|number| number.to_string() == own);
    (!target.is_empty() && is_number(process) && is_number(number)).then_some(target)
}

/// Whether `name` is a hidden one of a clip's video, `.<clip>.mp4.<process>-<number>.tmp`.
fn is_of_a_clip(name: &str) -> bool {
    let video = name.strip_suffix(".tmp").and_then(target_of);
    video.and_then(|own| own.strip_suffix(".mp4")).is_some_and(|clip| !clip.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for the test `name`, with a clip in it.
    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let own = format!("bsp-model-unfinished-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(own);
        let _absent = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        let clip = dir.join("Ace.mp4");
        fs::write(&clip, b"before").unwrap();
        (dir, clip)
    }

    fn names(dir: &Path) -> Vec<String> {
        let all = fs::read_dir(dir).unwrap();
        all.map(|own| own.unwrap().file_name().into_string().unwrap()).collect()
    }

    fn beside(target: &Path) -> Unfinished {
        Unfinished::beside(target, &mut OpenOptions::new()).unwrap()
    }

    #[test]
    fn it_is_nobodys_until_it_is_whole_and_nothing_stays_of_one_that_never_was() {
        let (dir, clip) = folder("whole");
        let mut own = beside(&clip);
        own.write_all(b"after").unwrap();
        assert!(is_one(own.path().file_name().unwrap().to_str().unwrap()));
        let denied = File::open(own.path()).unwrap_err();
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&clip).unwrap(), b"before");
        own.becomes(&clip).unwrap();
        assert_eq!((fs::read(&clip).unwrap().as_slice(), names(&dir).len()), (&b"after"[..], 1));

        drop(beside(&clip));
        assert_eq!(names(&dir), ["Ace.mp4"]);
        // As on a drive that does not know the mark.
        let mut own = beside(&clip);
        set_doomed(&own.file, false).unwrap();
        own.is_doomed = false;
        drop(own);
        assert_eq!(names(&dir), ["Ace.mp4"]);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Windows gives a new program the number of one that is gone.
    #[test]
    fn a_file_that_a_program_of_the_same_number_left_is_in_nobodys_way() {
        let (dir, clip) = folder("left");
        let next = NEXT.load(Ordering::Relaxed);
        for number in next..next + 3 {
            let left = format!(".Ace.mp4.{}-{number}.part", std::process::id());
            fs::write(dir.join(left), b"half").unwrap();
        }
        beside(&clip).becomes(&clip).unwrap();
        assert_eq!((fs::read(&clip).unwrap().len(), names(&dir).len()), (0, 4));
        fs::remove_dir_all(dir).unwrap();
    }

    /// Whoever looks at a folder deletes by this: the old video of a clip that is just replaced and
    /// a download that goes on later must not be among them.
    #[test]
    fn its_names_are_told_from_all_others() {
        let own = [
            ".Ace.mp4.4711-2.part",
            "..Ace.mp4.4711-2.tmp.4712-0.part",
            ".Ace.mp4.4711-2.tmp.part",
            "..Ace.mp4.4711-2.tmp.4712-0.tmp",
        ];
        for name in own {
            assert!(is_one(name), "{name}");
        }
        let others = [
            ".Ace.mp4.4711-2.tmp",
            ".Ace.json.4711-2.tmp",
            "..Ace.json.4711-2.tmp.4712-0.tmp",
            ".Ace.bspinput.4711-2.cut",
            "Ace.mp4.part",
            ".Ace.mp4.part",
            "Ace.mp4.4711-2.part",
            ".Ace.mp4.04711-2.part",
            ".Ace.mp4.4711-2.part.mp4",
            "..4711-2.part",
            ".part",
            "",
        ];
        for name in others {
            assert!(!is_one(name), "{name}");
        }
    }
}
