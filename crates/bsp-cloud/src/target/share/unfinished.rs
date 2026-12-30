//! The temp files of unfinished copies (`super`, Never a half file under the final name): their names,
//! and which there are.
//!
//! **One rule says which name is one ([`of`])**, for the list the sweep deletes from and for the look at
//! which names are taken: `<file>.bsppart-<id>`, where `<file>` ends as an object of ours does and the
//! id is one we give, up to the end of the name. The user names their clips, and other programs put
//! files into the folder: `Ace.bsppart-final.mp4` is a clip.

use std::io;
use std::path::{Path, PathBuf};

use bsp_i18n::text;
use bsp_model::time::WallTime;

use super::ShareTarget;
use crate::beside::{INPUT, PICTURE, SIDECAR};
use crate::source::LAYOUT_EXTENSION;
use crate::target::{Session, TargetError, Unfinished, names};

/// What stands between a file's name and the upload id.
const MARK: &str = ".bsppart";
/// What an object of ours ends in: a video, or what lies beside it.
const ENDINGS: [&str; 5] = ["mp4", PICTURE, INPUT, SIDECAR, LAYOUT_EXTENSION];

/// The temp file of the upload `id` of `path`.
pub(super) fn temp_of(path: &Path, id: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(MARK);
    name.push("-");
    name.push(id);
    PathBuf::from(name)
}

/// The file the temp file `name` is of, and its upload id, which one in one piece of an earlier build
/// has none of; `None` for any other name (module doc).
pub(super) fn of(name: &str) -> Option<(&str, Option<&str>)> {
    let (file, end) = name.rsplit_once(MARK)?;
    let (_, ending) = file.rsplit_once('.')?;
    let id = end.strip_prefix('-');
    let is_ours = ENDINGS.iter().any(|own| ending.eq_ignore_ascii_case(own));
    let is_end = end.is_empty() || id.is_some_and(names::is_id);
    (is_ours && is_end).then_some((file, id))
}

/// The unfinished copies under the folder of `target`, or those of `object` alone.
pub(super) fn all(
    target: &ShareTarget,
    object: Option<&str>,
) -> Result<Vec<Unfinished>, TargetError> {
    let wanted = object.map(|name| target.path_of(name)).transpose()?;
    let folders: Vec<PathBuf> = if let Some(wanted) = &wanted {
        wanted.parent().map(Path::to_path_buf).into_iter().collect()
    } else {
        let listed = std::fs::read_dir(&target.root)
            .map_err(|error| target.failed(&error, text!("share.list_folder")))?;
        let mut folders = vec![target.root.clone()];
        for entry in listed.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(entry.path());
            }
        }
        folders
    };
    let mut sessions = Vec::new();
    for folder in folders {
        let found = match in_folder(&folder) {
            Ok(found) => found,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(target.failed(&error, text!("share.list_unfinished"))),
        };
        for (place, id, since) in found {
            if wanted.as_ref().is_some_and(|wanted| *wanted != place) {
                continue;
            }
            let Ok(relative) = place.strip_prefix(&target.root) else { continue };
            let parts: Vec<String> =
                relative.iter().map(|part| part.to_string_lossy().into_owned()).collect();
            let session = Session {
                object: parts.join("/"),
                upload_id: Some(id),
                held: Vec::new(),
                checksum: false,
                over: None,
            };
            sessions.push(Unfinished { session, since });
        }
    }
    Ok(sessions)
}

/// The temp files with an upload id in `folder`: each one's place (the name without its temp end), id
/// and last write.
fn in_folder(folder: &Path) -> io::Result<Vec<(PathBuf, String, Option<WallTime>)>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some((file, Some(id))) = name.to_str().and_then(of) else { continue };
        if entry.file_type()?.is_file() {
            let written = entry.metadata().and_then(|meta| meta.modified()).ok();
            let written = written.map(bsp_store::library::wall_time);
            found.push((folder.join(file), id.to_owned(), written));
        }
    }
    Ok(found)
}
