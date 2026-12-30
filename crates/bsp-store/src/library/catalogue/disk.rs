//! What the files of one clip hold now: the one way a row of the catalogue comes to be. A step of
//! a writer, a look and a reader without a catalogue all read a clip here, so a row is what the
//! disk said at one moment, never what a caller remembered.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;

use super::super::picture::{self, Stamp};
use super::listing::FileStamp;

/// How much of a picture is read for its stamp: the comment stands right behind the header
/// (`super::super::picture`, Stale or not).
const PICTURE_HEAD: u64 = 1024;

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

/// The sidecar of the clip whose video is, or was, at `video`.
pub(super) fn sidecar_path(video: &Path) -> PathBuf {
    video.with_extension("json")
}

/// Reads the clip whose video is, or was, at `video`.
pub(super) fn read(video: &Path) -> OnDisk {
    let (sidecar_stamp, bytes) = match read_stamped(&sidecar_path(video), u64::MAX) {
        Ok(read) => read,
        Err(error) if is_gone(&error) => return OnDisk::Nothing,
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
    let picture = read_stamped(&picture::picture_path(video), PICTURE_HEAD).ok();
    OnDisk::Clip(Box::new(Clip {
        sidecar_stamp,
        sidecar,
        words: without_space(&bytes),
        video: here.as_ref().map(FileStamp::of),
        picture: picture.map(|(file, head)| Pictured { file, made_for: picture::stamp_of(&head) }),
    }))
}

/// The file's stamp and its first `limit` bytes, both of the one file that was opened.
fn read_stamped(path: &Path, limit: u64) -> io::Result<(FileStamp, Vec<u8>)> {
    let file = File::open(path)?;
    let own = file.metadata()?;
    if !own.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(own.len().min(limit)).unwrap_or(0));
    file.take(limit).read_to_end(&mut bytes)?;
    Ok((FileStamp::of(&own), bytes))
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
