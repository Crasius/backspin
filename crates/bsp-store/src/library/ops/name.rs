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
use crate::library::proven::sidecar_of;
use crate::library::{input, picture};

/// `<stem> (2)` up to `<stem> (99)` before a new clip path gives up.
const MAX_SUFFIX: u32 = 99;
/// How often a name is tried that is denied with no writer's file there ([`claim`]; ours).
const MAX_TRIES: u32 = 100;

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
        for video in Self::all(dir, stem) {
            if let Some(taken) = Self::exactly(video)? {
                return Ok(taken);
            }
        }
        Err(at_path(io::ErrorKind::AlreadyExists.into(), &dir.join(stem)))
    }

    /// The names [`Self::take`] gives a clip, in their order.
    pub fn all(dir: &Path, stem: &str) -> impl Iterator<Item = PathBuf> {
        let next = (2..=MAX_SUFFIX).map(move |n| format!("{stem} ({n})"));
        std::iter::once(stem.to_owned())
            .chain(next)
            .map(move |name| dir.join(format!("{name}.mp4")))
    }

    /// The name `video`; `None` when a clip has it or a writer is at one of it.
    pub(super) fn exactly(video: PathBuf) -> io::Result<Option<Self>> {
        let is_there = || {
            let beside =
                [input::EXTENSION, picture::EXTENSION].map(|own| video.with_extension(own));
            video.exists() || sidecar_of(&video).exists() || beside.iter().any(|own| own.exists())
        };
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
pub(in crate::library) fn claim(video: &Path) -> io::Result<Option<File>> {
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
    let mut tries = MAX_TRIES;
    loop {
        let error = match open() {
            Ok(held) => return Ok(Some(held)),
            Err(error) => error,
        };
        if error.raw_os_error().map(i32::cast_unsigned) == Some(ERROR_SHARING_VIOLATION.0) {
            return Ok(None);
        }
        let is_denied = error.kind() == io::ErrorKind::PermissionDenied;
        // On its way out: it is in the folder until its last handle is closed.
        if is_denied && Path::new(&file).try_exists().unwrap_or(false) {
            return Ok(None);
        }
        // It went since, and the next try may meet the file of yet another writer that goes; or the
        // folder takes no file, and none of them does.
        tries -= 1;
        if !is_denied || tries == 0 {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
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

    /// Regression: only the program that asked for the clip had its name. When it died, the name was
    /// free although the worker still wrote, and the next writer wrote into the same file. This test is
    /// who asked; it lets go of all it has, as a program that dies does. The writer is one that ends
    /// with its input.
    #[test]
    fn a_name_is_its_writers_after_the_one_that_asked_is_gone() {
        let scratch = Scratch::new("clip-name-writer");
        let ace = || ClipName::exactly(scratch.path().join("Ace.mp4")).unwrap();
        let mut writer = {
            let asked = ace().unwrap();
            let mut writer = Command::new("findstr");
            writer.arg("x").stdin(Stdio::piped()).stdout(Stdio::null());
            writer.stderr(asked.for_the_writer().unwrap()).creation_flags(NO_WINDOW);
            writer.spawn().unwrap()
        };
        assert!(ace().is_none(), "the writer still has it");
        // It closes the input first. A program's end is told when its last handle is closed.
        writer.wait().unwrap();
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
