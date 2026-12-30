//! What the files of one clip hold now: the one way a row of the catalogue comes to be. A step of
//! a writer, a look and a reader without a catalogue all read a clip here, so a row is what the
//! disk said at one moment, never what a caller remembered. That is also how the disk spells the
//! names and which volume it was: a folder of the same path may be on another one a moment later. The
//! volume is the one of the clips folder ([`Under`]). A game's folder in it may be the door to another
//! drive, or to a folder of another name (a junction); its clips are the library's all the same, under
//! the name the clips folder has for it.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;

use super::super::picture::{self, Stamp};
use super::listing::FileStamp;
use super::names;
#[cfg(test)]
use super::seams::volume_serial;
#[cfg(not(test))]
use crate::platform::volume_serial;
use crate::platform::{self, FileFacts};

/// How much of a picture is read for its stamp: the comment stands right behind the header
/// (`super::super::picture`, Stale or not).
const PICTURE_HEAD: u64 = 1024;

/// What the disk said of one clip.
#[derive(Debug)]
pub(super) struct Read {
    pub disk: OnDisk,
    /// The volume that said it; `None` when nobody can tell, and then it says nothing.
    pub volume: Option<u32>,
    /// The clip's stem and its folder's name as the disk spells them.
    pub stem: String,
    pub folder: String,
}

/// What stands on the disk under the name of one clip.
#[derive(Debug)]
pub(super) enum OnDisk {
    /// No sidecar: no clip has this name.
    Nothing,
    /// The sidecar is there and did not read now, with why: what is known of the clip stays.
    Unreadable(String),
    /// A file of the sidecar's name that is none, with why.
    Foreign {
        sidecar: FileStamp,
        why: String,
    },
    Clip(Box<Clip>),
}

/// A clip as its files are.
#[derive(Clone, Debug)]
pub(super) struct Clip {
    pub sidecar_stamp: FileStamp,
    pub sidecar: Sidecar,
    /// The sidecar's own words without the space between them.
    pub words: Vec<u8>,
    /// `None` when the video is not here.
    pub video: Option<FileStamp>,
    pub picture: Option<Pictured>,
}

/// The stored picture of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pictured {
    pub file: FileStamp,
    /// What it was made for; `None` for a picture of another program.
    pub made_for: Option<Stamp>,
}

impl Clip {
    /// The clip's video is here, and beside it no picture of the video as it is now.
    pub fn needs_picture(&self) -> bool {
        self.video.is_some_and(|video| {
            let right = Stamp { moment: picture::moment(&self.sidecar), video_bytes: video.len };
            self.picture.and_then(|own| own.made_for) != Some(right)
        })
    }
}

/// A folder clips are read in or under, and the volume it was on before.
pub(super) struct Under<'r> {
    root: &'r Path,
    volume: Option<u32>,
}

impl<'r> Under<'r> {
    pub fn of(root: &'r Path) -> Self {
        Self { root, volume: volume_serial(root).ok() }
    }

    /// The volume the folder was on while a file under it was read from the volume `own`.
    fn volume_of(&self, own: u32) -> Option<u32> {
        if self.volume == Some(own) {
            return self.volume;
        }
        let now = volume_serial(self.root).ok();
        // It is another one since, or the file is behind a junction.
        now.filter(|now| *now == own || self.volume == Some(*now))
    }

    /// The volume that has no file at `path`: the same one before it was looked for once more and
    /// after. A drive that was out for that moment has none.
    fn volume_without(&self, path: &Path) -> Option<u32> {
        let volume = volume_serial(self.root).ok()?;
        let is_sure = File::open(path).is_err_and(|error| is_gone(&error));
        (is_sure && volume_serial(self.root).ok() == Some(volume)).then_some(volume)
    }
}

/// The sidecar of the clip whose video is, or was, at `video`.
pub(super) fn sidecar_path(video: &Path) -> PathBuf {
    video.with_extension("json")
}

/// Reads the clip whose video is, or was, at `video`, in or under the folder `under`.
pub(super) fn read(video: &Path, under: &Under<'_>) -> Read {
    let path = sidecar_path(video);
    let name = |path: Option<&OsStr>| path.unwrap_or_default().to_string_lossy().into_owned();
    let given = |disk, volume| {
        let folder = video.parent().and_then(Path::file_name);
        Read { disk, volume, stem: name(video.file_stem()), folder: name(folder) }
    };
    let (file, facts) = match open(&path) {
        Ok(own) => own,
        Err(error) if is_gone(&error) => {
            return given(OnDisk::Nothing, under.volume_without(&path));
        }
        Err(error) => return given(OnDisk::Unreadable(error.to_string()), None),
    };
    let own = given(OnDisk::Nothing, under.volume_of(facts.volume));
    let own = match platform::spelled(&file) {
        Some(path) => {
            // Behind a junction or a link it has another name, by which nobody finds it here.
            let spelled = |of: String, spelled| {
                let spelled = name(spelled);
                if names::key(&spelled) == names::key(&of) { spelled } else { of }
            };
            Read {
                stem: spelled(own.stem, path.file_stem()),
                folder: spelled(own.folder, path.parent().and_then(Path::file_name)),
                ..own
            }
        }
        None => own,
    };
    Read { disk: read_opened(video, (&file, FileStamp::of(&facts))), ..own }
}

/// Reads the clip at `video`, whose sidecar is open.
fn read_opened(video: &Path, (file, sidecar_stamp): (&File, FileStamp)) -> OnDisk {
    let bytes = match read_up_to(file, sidecar_stamp.len, u64::MAX) {
        Ok(bytes) => bytes,
        Err(error) => return OnDisk::Unreadable(error.to_string()),
    };
    let sidecar: Sidecar = match serde_json::from_slice(&bytes) {
        Ok(sidecar) => sidecar,
        Err(error) => {
            return OnDisk::Foreign { sidecar: sidecar_stamp, why: error.to_string() };
        }
    };
    let here = match fs::metadata(video) {
        Ok(video) => Some(video).filter(fs::Metadata::is_file),
        Err(error) if is_gone(&error) => None,
        Err(error) => return OnDisk::Unreadable(error.to_string()),
    };
    let picture = open(&picture::picture_path(video)).and_then(|(file, facts)| {
        let head = read_up_to(&file, facts.len, PICTURE_HEAD)?;
        Ok(Pictured { file: FileStamp::of(&facts), made_for: picture::stamp_of(&head) })
    });
    OnDisk::Clip(Box::new(Clip {
        sidecar_stamp,
        sidecar,
        words: without_space(&bytes),
        video: here.as_ref().map(FileStamp::of_listed),
        picture: picture.ok(),
    }))
}

/// Opens the file at `path` with what Windows says of it.
fn open(path: &Path) -> io::Result<(File, FileFacts)> {
    let file = File::open(path)?;
    let facts = platform::file_facts(&file)?;
    Ok((file, facts))
}

/// The first `limit` bytes of `file`, which is `len` long.
fn read_up_to(file: &File, len: u64, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(usize::try_from(len.min(limit)).unwrap_or(0));
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The file is not there, or its folder is not.
fn is_gone(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

/// JSON without the space between its words.
fn without_space(json: &[u8]) -> Vec<u8> {
    let mut words = Vec::with_capacity(json.len());
    let (mut in_text, mut is_escaped) = (false, false);
    for &byte in json {
        if in_text {
            in_text = is_escaped || byte != b'"';
            is_escaped = !is_escaped && byte == b'\\';
        } else if byte == b'"' {
            in_text = true;
        } else if byte.is_ascii_whitespace() {
            continue;
        }
        words.push(byte);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_space_between_words_goes() {
        let pretty = b"{\n  \"a b\": \"c \\\" \\\\\",\n\t\"d\": [1, 2 ]\r\n}";
        let bare = b"{\"a b\":\"c \\\" \\\\\",\"d\":[1,2]}";
        assert_eq!(without_space(pretty), bare, "{}", String::from_utf8_lossy(pretty));
    }
}
