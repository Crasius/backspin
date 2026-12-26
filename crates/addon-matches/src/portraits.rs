//! The champions' pictures, copied once from the League client on this PC: one PNG by champion id.

use std::path::{Path, PathBuf};

use bsp_store::atomic;

/// What every PNG and every JPEG starts with.
const STARTS: [&[u8]; 2] = [b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff"];

/// The picture of the champion `id` in the add-on's `folder`, if it is there.
pub fn of(folder: &Path, id: i64) -> Option<PathBuf> {
    Some(file(folder, id)).filter(|file| file.is_file())
}

/// Copies the pictures of the champions `ids` that are not in `folder` yet; one that does not
/// read is asked for again with the next list.
pub fn fetch(
    folder: &Path,
    ids: impl IntoIterator<Item = i64>,
    get: &impl Fn(&str) -> Result<Vec<u8>, String>,
) {
    for id in ids {
        if of(folder, id).is_some() {
            continue;
        }
        let path = format!("/lol-game-data/assets/v1/champion-icons/{id}.png");
        keep(&file(folder, id), &path, get);
    }
}

/// Copies the client's picture at `path` to `file`; one that does not read is left out.
pub fn keep(file: &Path, path: &str, get: &dyn Fn(&str) -> Result<Vec<u8>, String>) {
    let is_picture = |bytes: &[u8]| STARTS.iter().any(|start| bytes.starts_with(start));
    let kept = get(path)
        .and_then(|bytes| is_picture(&bytes).then_some(bytes).ok_or("no picture".to_owned()))
        .and_then(|bytes| atomic::write(file, &bytes).map_err(|error| error.to_string()));
    if let Err(error) = kept {
        tracing::info!("The picture {path} was not kept: {error}");
    }
}

/// Where the picture of the champion `id` is once it was copied.
pub fn file(folder: &Path, id: i64) -> PathBuf {
    folder.join("portraits").join(format!("{id}.png"))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn each_picture_is_copied_once_and_nothing_else_is() {
        let folder = std::env::temp_dir().join(format!("bsp-portraits-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        let asked = RefCell::new(Vec::new());
        let get = |path: &str| {
            asked.borrow_mut().push(path.to_owned());
            match path {
                "/lol-game-data/assets/v1/champion-icons/121.png" => {
                    Ok(b"\x89PNG\r\n\x1a\n".to_vec())
                }
                "/lol-game-data/assets/v1/champion-icons/5.png" => Ok(b"<html>".to_vec()),
                _ => Err("404".to_owned()),
            }
        };
        fetch(&folder, [121, 5, 7, 121], &get);
        assert!(of(&folder, 121).is_some());
        assert_eq!((of(&folder, 5), of(&folder, 7)), (None, None));
        asked.borrow_mut().clear();
        fetch(&folder, [121], &get);
        assert!(asked.borrow().is_empty(), "it is here already");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
