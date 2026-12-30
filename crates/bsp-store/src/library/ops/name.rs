//! The name of a new clip ([`ClipName`]).
//!
//! The recorder, the app and the add-on host write clips at the same time, and two may want one
//! name: a recording that is split names its parts by the moments the recorder saves clips of. A
//! look whether the name is free is no hold on it, and a clip written meanwhile was replaced by the
//! next one of its name. So whoever writes a clip takes its name first, with a file beside it,
//! `<stem>.mp4.claim`, that only one of them can have open, and holds it until the clip stands
//! under the name. Windows removes the file with its last handle, so a program that dies leaves no
//! name taken; one left by a PC that lost its power is taken over by the next writer.
//!
//! **A clip another program writes** is that one's to hold too: whoever asked for it may die while
//! it still writes. So a worker is started with [`ClipName::for_the_writer`].

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use windows::Win32::Foundation::{ERROR_SHARING_VIOLATION, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE};

use crate::at_path;
use crate::library::{input, picture};

/// `<stem> (2)` up to `<stem> (99)` before a new clip path gives up.
const MAX_SUFFIX: u32 = 99;

/// The video path of a new clip, which no other writer gets while this lives (module doc).
#[derive(Debug)]
pub struct ClipName {
    video: PathBuf,
    held: File,
}

impl ClipName {
    /// The first free name in `dir`: `<stem>.mp4`, then `<stem> (2).mp4` and so on, when a clip has
    /// it or a writer is at one of it. A sidecar alone takes its name too, since
    /// [`super::write_new`] never replaces one, and so does what is left of a clip beside a video: a
    /// new one would have another's input track. `AlreadyExists` once all are taken; a folder that
    /// takes no file says so at the first name.
    pub fn take(dir: &Path, stem: &str) -> io::Result<Self> {
        let next = (2..=MAX_SUFFIX).map(|n| format!("{stem} ({n})"));
        for name in std::iter::once(stem.to_owned()).chain(next) {
            if let Some(taken) = Self::exactly(dir.join(format!("{name}.mp4")))? {
                return Ok(taken);
            }
        }
        Err(at_path(io::ErrorKind::AlreadyExists.into(), &dir.join(stem)))
    }

    /// The name `video`; `None` when a clip has it or a writer is at one of it.
    pub(super) fn exactly(video: PathBuf) -> io::Result<Option<Self>> {
        let beside = ["json", input::EXTENSION, picture::EXTENSION];
        let is_there =
            || video.exists() || beside.iter().any(|own| video.with_extension(own).exists());
        if is_there() {
            return Ok(None);
        }
        let held = claim(&video).map_err(|error| at_path(error, &video))?;
        // Who held it until a moment ago has written its clip.
        Ok(held.filter(|_| !is_there()).map(|held| Self { video, held }))
    }

    pub fn video(&self) -> &Path {
        &self.video
    }

    /// The name's hold for the program that writes the clip, as its standard error: it has the name
    /// until it ends, whoever else is gone by then (module doc). What it says there goes with the
    /// file.
    pub fn for_the_writer(&self) -> io::Result<Stdio> {
        self.held.try_clone().map(Stdio::from)
    }
}

/// The hold on the name `video`; `None` when another writer has it. Nobody else opens the file
/// meanwhile, not to look into it either: that would keep it there after its writer.
fn claim(video: &Path) -> io::Result<Option<File>> {
    let mut file = video.as_os_str().to_owned();
    file.push(".claim");
    let open = || {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .access_mode(GENERIC_WRITE.0 | DELETE.0)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(&file)
    };
    let is_held = |error: &io::Error| {
        error.raw_os_error().map(i32::cast_unsigned) == Some(ERROR_SHARING_VIOLATION.0)
            // On its way out: it is in the folder until its last handle is closed.
            || error.kind() == io::ErrorKind::PermissionDenied
                && Path::new(&file).try_exists().unwrap_or(false)
    };
    let held = open().or_else(|error| {
        let is_denied = error.kind() == io::ErrorKind::PermissionDenied && !is_held(&error);
        // It went since, or the folder takes no file, which the second try says.
        if is_denied { open() } else { Err(error) }
    });
    match held {
        Ok(held) => Ok(Some(held)),
        Err(error) if is_held(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{BufRead as _, BufReader, Read as _};
    use std::os::windows::process::CommandExt as _;
    use std::process::Command;
    use std::sync::{Arc, Barrier};
    use std::thread;

    use windows::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

    use super::*;
    use crate::scratch::Scratch;

    /// `CREATE_NO_WINDOW`.
    const NO_WINDOW: u32 = 0x0800_0000;

    fn named(name: &ClipName) -> String {
        name.video().file_name().unwrap().to_string_lossy().into_owned()
    }

    /// Regression: two writers that looked for a name at the same time took the same one, and the
    /// clip written first was replaced by the other.
    #[test]
    fn two_writers_at_once_never_get_one_name() {
        let scratch = Scratch::new("clip-name");
        let dir = scratch.path().to_owned();
        let (one, other) = (ClipName::take(&dir, "Ace"), ClipName::take(&dir, "Ace"));
        let (one, other) = (one.unwrap(), other.unwrap());
        assert_eq!([named(&one), named(&other)], ["Ace.mp4", "Ace (2).mp4"]);
        // The first clip stands, and its writer lets go: the name is the clip's now.
        fs::write(one.video(), b"video").unwrap();
        drop((one, other));
        assert_eq!(named(&ClipName::take(&dir, "Ace").unwrap()), "Ace (2).mp4");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "a claim leaves nothing behind");

        let (writers, start) = (8, Arc::new(Barrier::new(8)));
        let writing = (0..writers).map(|at: u8| {
            let (dir, start) = (dir.clone(), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                let name = ClipName::take(&dir, "Knife").unwrap();
                fs::write(name.video(), [at]).unwrap();
                (name.video().to_owned(), at)
            })
        });
        for writer in writing.collect::<Vec<_>>() {
            let (video, at) = writer.join().unwrap();
            assert_eq!(fs::read(video).unwrap(), [at], "nobody wrote over it");
        }
    }

    /// The program that asked for a clip, in a process of its own: it takes the name, starts what
    /// writes the clip, and waits. The writer is one that ends with its input.
    #[test]
    #[ignore = "a part of the test after it, which starts it"]
    fn asks_a_writer() {
        let name = ClipName::take(Path::new(&std::env::var("BSP_TEST_DIR").unwrap()), "Ace");
        let name = name.unwrap();
        let mut writer = Command::new("findstr");
        writer.arg("x").stderr(name.for_the_writer().unwrap()).creation_flags(NO_WINDOW);
        let mut writer = writer.spawn().unwrap();
        println!("it writes");
        writer.wait().unwrap();
    }

    /// Regression: only the program that asked for the clip had its name. When it died, the name was
    /// free although the worker still wrote, and the next writer wrote into the same file.
    #[test]
    fn a_name_is_its_writers_after_the_program_that_asked_died() {
        let scratch = Scratch::new("clip-name-writer");
        let dir = scratch.path();
        let mut asks = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "library::ops::name::tests::asks_a_writer", "--ignored"])
            .arg("--nocapture")
            .env("BSP_TEST_DIR", dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        let (input, output) = (asks.stdin.take(), asks.stdout.take().unwrap());
        let mut output = BufReader::new(output);
        let mut line = String::new();
        while !line.contains("it writes") {
            line.clear();
            assert_ne!(output.read_line(&mut line).unwrap(), 0, "it takes the name");
        }

        asks.kill().unwrap();
        asks.wait().unwrap();
        let ace = || ClipName::exactly(dir.join("Ace.mp4")).unwrap();
        assert!(ace().is_none(), "the writer still has it");

        // The writer ends, and with it the last who has the output.
        drop(input);
        output.read_to_end(&mut Vec::new()).unwrap();
        assert!(ace().is_some());
    }

    /// Regression: the file that says a name is taken stayed when the PC lost its power, and the name
    /// was taken for good.
    #[test]
    fn what_a_dead_writer_left_holds_no_name() {
        let scratch = Scratch::new("clip-name-left");
        let left = scratch.path().join("Ace.mp4.claim");
        fs::write(&left, b"").unwrap();
        let name = ClipName::take(scratch.path(), "Ace").unwrap();
        assert_eq!(named(&name), "Ace.mp4");
        drop(name);
        assert!(!left.exists());
    }

    /// Regression: a folder that takes no file was asked for 99 names before anybody heard of it.
    #[test]
    fn a_folder_that_takes_no_file_says_so_at_the_first_name() {
        let scratch = Scratch::new("clip-name-refused");
        let dir = scratch.path().join("going");
        fs::create_dir(&dir).unwrap();
        // One that is on its way out takes none until its last handle is closed.
        let open = |flags: u32| {
            let mut own = OpenOptions::new();
            own.access_mode(DELETE.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | flags);
            own.open(&dir).unwrap()
        };
        let _held = open(0);
        drop(open(FILE_FLAG_DELETE_ON_CLOSE.0));
        let error = ClipName::take(&dir, "Ace").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains("Ace.mp4"), "{error}");
    }

    #[test]
    fn a_name_is_free_only_without_a_file_of_a_clip_and_a_writer_up_to_the_last() {
        let scratch = Scratch::new("clip-name-free");
        let dir = scratch.path();
        fs::write(dir.join("Ace.mp4"), b"video").unwrap();
        // What a delete left because somebody had it open, the keys of another clip among it.
        for left in ["Ace (2).json", "Ace (3).bspinput", "Ace (4).jpg"] {
            fs::write(dir.join(left), b"{}").unwrap();
        }
        assert_eq!(named(&ClipName::take(dir, "Ace").unwrap()), "Ace (5).mp4");
        let held: Vec<ClipName> = (5..=99).map(|_| ClipName::take(dir, "Ace").unwrap()).collect();
        assert_eq!(held.last().map(named).as_deref(), Some("Ace (99).mp4"));
        let error = ClipName::take(dir, "Ace").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            ClipName::exactly(dir.join("Ace (99).mp4")).unwrap().map(|own| named(&own)),
            None
        );
    }
}
