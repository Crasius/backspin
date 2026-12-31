//! A file on its way to its name ([`Unfinished`]): a clip that is written, or the encoded video it is
//! made of. It lies in a folder of the user's and can be gigabytes, so it must not outlive its
//! program.
//!
//! - **Windows deletes it.** It is marked for that as soon as it is there ([`set_doomed`]), and goes with
//!   its handle, however the program ends. Only a whole file loses the mark ([`Unfinished::keep`]), and gets
//!   its name while it is still open. Until then nobody else opens it.
//! - **What stays after all** was left by a PC that lost its power, by a drive that does not know the mark,
//!   or by a version before this one. Its name tells it ([`is_one`]): whoever looks at the folder
//!   may delete it, unless somebody has it open or it is a whole video ([`is_whole`]). That one only
//!   lacks its name, and nobody may have its moment a second time.
//! - **What has to outlive its program is none of these**: a download that goes on where it was, or
//!   the old video of a clip while a new one takes its place. Both have the hidden names of
//!   `bsp_store::atomic`, `.<name>.<process>-<number>.tmp`, which nobody may delete by the name.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write};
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
    goes: Goes,
}

/// Who deletes an [`Unfinished`] in its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goes {
    /// Windows, with its handle.
    ByItself,
    /// This program, on a drive that does not know the mark.
    ByUs,
    /// Nobody: it is whole.
    Never,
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
                    let goes = set_doomed(&file, true).map_or(Goes::ByUs, |()| Goes::ByItself);
                    return Ok(Self { file, path, goes });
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

    /// It is whole: from now on nobody deletes it, whatever becomes of the program.
    pub fn keep(&mut self) -> io::Result<()> {
        if self.goes == Goes::ByItself {
            set_doomed(&self.file, false)?;
        }
        self.goes = Goes::Never;
        Ok(())
    }

    /// It is whole ([`Self::keep`]) and gets the name `target` in its folder, in the place of a file that has
    /// it. One that cannot get it stays under its own.
    pub fn becomes(mut self, target: &Path) -> io::Result<()> {
        self.keep()?;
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
        if self.goes == Goes::ByUs {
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

/// The clip that a file called `name` was to become ([`is_one`]).
pub fn clip_of(name: &str) -> &str {
    let mut own = name;
    while let Some(rest) = own.strip_suffix(ENDING).or_else(|| own.strip_suffix(".tmp")) {
        own = target_of(rest).unwrap_or(rest);
    }
    own.strip_suffix(".mp4").unwrap_or(own)
}

/// Whether `file` is a video that was written to its end: an MP4 whose parts, its index among them, fill
/// it to the last byte. The room for all of it is there from the start, in whole blocks, and is cut back at
/// the end (`bsp_media`, moov-first writer), so a half one is too long or too short.
pub fn is_whole(file: &File) -> io::Result<bool> {
    match has_all_parts(file) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        told => told,
    }
}

fn has_all_parts(mut file: &File) -> io::Result<bool> {
    let len = file.metadata()?.len();
    let (mut at, mut has_index) = (0_u64, false);
    while at < len {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [[0; 4]; 2];
        file.read_exact(head.as_flattened_mut())?;
        let [size, kind] = head;
        let size = match u32::from_be_bytes(size) {
            // It needs more room.
            1 => {
                let mut long = [0; 8];
                file.read_exact(&mut long)?;
                u64::from_be_bytes(long)
            }
            size => size.into(),
        };
        if size < 8 || at == 0 && kind != *b"ftyp" {
            return Ok(false);
        }
        has_index |= kind == *b"moov";
        at = at.saturating_add(size);
    }
    Ok(has_index && at == len)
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
        own.goes = Goes::ByUs;
        drop(own);
        assert_eq!(names(&dir), ["Ace.mp4"]);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Regression (30 December): a clip that was whole went when it could not get its name, or when the program
    /// died before that. Up to 0.7.3 it stayed under the hidden one.
    #[test]
    fn a_whole_one_that_gets_no_name_stays() {
        let (dir, clip) = folder("nameless");
        for knows_the_mark in [true, false] {
            let mut own = beside(&clip);
            own.write_all(b"whole").unwrap();
            if !knows_the_mark {
                set_doomed(&own.file, false).unwrap();
                own.goes = Goes::ByUs;
            }
            let hidden = own.path().to_owned();
            own.becomes(&dir.join("gone").join("Ace.mp4")).unwrap_err();
            assert_eq!(fs::read(hidden).unwrap(), b"whole", "{knows_the_mark}");
        }
        let mut own = beside(&clip);
        own.keep().unwrap();
        // Its handle goes with the program.
        drop(own);
        assert_eq!(names(&dir).len(), 4);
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
