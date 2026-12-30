//! The name of a new clip ([`ClipName`]).
//!
//! The recorder, the app and the add-on host write clips at the same time, and two may want one
//! name: a recording that is split names its parts by the moments the recorder saves clips of. A
//! look whether the name is free is no hold on it, and a clip written meanwhile was replaced by the
//! next one of its name. So whoever writes a clip takes its name first, with a file beside it,
//! `<stem>.mp4.claim`, that only one of them can make, and holds it until the clip stands under
//! the name. Windows removes the file with its last handle, so a program that dies leaves no name
//! taken.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE};

use crate::at_path;

/// `<stem> (2)` up to `<stem> (99)` before a new clip path gives up.
const MAX_SUFFIX: u32 = 99;

/// The video path of a new clip, which no other writer gets while this lives (module doc).
#[derive(Debug)]
pub struct ClipName {
    video: PathBuf,
    _held: File,
}

impl ClipName {
    /// The first free name in `dir`: `<stem>.mp4`, then `<stem> (2).mp4` and so on, when a clip has
    /// it or a writer is at one of it. A sidecar alone takes its name too, since
    /// [`super::write_new`] never replaces one. `AlreadyExists` once all are taken.
    pub fn take(dir: &Path, stem: &str) -> io::Result<Self> {
        let next = (2..=MAX_SUFFIX).map(|n| format!("{stem} ({n})"));
        let mut refused = None;
        for name in std::iter::once(stem.to_owned()).chain(next) {
            match Self::exactly(dir.join(format!("{name}.mp4"))) {
                Ok(Some(taken)) => return Ok(taken),
                Ok(None) => {}
                // The claim of a writer that ends right now, or a folder nobody may write to.
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    refused = Some(error);
                }
                Err(error) => return Err(error),
            }
        }
        let taken = || at_path(io::ErrorKind::AlreadyExists.into(), &dir.join(stem));
        Err(refused.unwrap_or_else(taken))
    }

    /// The name `video`; `None` when a clip has it or a writer is at one of it.
    pub(super) fn exactly(video: PathBuf) -> io::Result<Option<Self>> {
        let is_there = || video.exists() || video.with_extension("json").exists();
        if is_there() {
            return Ok(None);
        }
        let mut claim = video.clone().into_os_string();
        claim.push(".claim");
        let held = OpenOptions::new()
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_WRITE.0 | DELETE.0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(claim);
        let held = match held {
            Ok(held) => held,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(None),
            Err(error) => return Err(at_path(error, &video)),
        };
        // Who held it until a moment ago has written its clip.
        Ok((!is_there()).then_some(Self { video, _held: held }))
    }

    pub fn video(&self) -> &Path {
        &self.video
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Arc, Barrier};
    use std::thread;

    use super::*;
    use crate::scratch::Scratch;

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

    #[test]
    fn a_name_is_free_only_without_a_video_a_sidecar_and_a_writer_up_to_the_last() {
        let scratch = Scratch::new("clip-name-free");
        let dir = scratch.path();
        fs::write(dir.join("Ace.mp4"), b"video").unwrap();
        fs::write(dir.join("Ace (2).json"), b"{}").unwrap();
        assert_eq!(named(&ClipName::take(dir, "Ace").unwrap()), "Ace (3).mp4");
        let held: Vec<ClipName> = (3..=99).map(|_| ClipName::take(dir, "Ace").unwrap()).collect();
        assert_eq!(held.last().map(named).as_deref(), Some("Ace (99).mp4"));
        let error = ClipName::take(dir, "Ace").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            ClipName::exactly(dir.join("Ace (99).mp4")).unwrap().map(|own| named(&own)),
            None
        );
    }
}
