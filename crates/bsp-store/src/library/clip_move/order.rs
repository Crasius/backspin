//! A move as it is on the disk: what the user ordered ([`Order`], `AppPaths::clip_move_file`), and which
//! of its clips are done ([`Book`], beside it).
//!
//! - **The order is written when the user decides something**: at its start, a stop, a "Continue", and
//!   when the move holds or ends. Thousands of clips are in it once and are never written again for one
//!   of them.
//! - **The order says which places it is for** ([`Pins`]), not only whose they are: the user may set up
//!   another bucket, folder or account before the move is over, and a clip that went to the first one is
//!   not in the second.
//! - **The book gets one line for each clip** that ended, at its end, so a thousand clips cost a
//!   thousand short writes, and every [`FLUSHED`] of them go to the disk. A line that a power cut takes
//!   with it costs one look at that clip's own files, which say how far it is ([`super::step`]), and
//!   nothing else.
//! - **A move of a version up to 0.8.0**, whose app moved one clip after another, is taken over: what
//!   waited, was on its way or failed is what is left.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use bsp_i18n::Kept;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use serde::{Deserialize, Serialize};

use super::step::Goal;
use crate::json_file;

/// Lines of the book that go to the disk together (our own).
const FLUSHED: u32 = 64;

/// Where a move goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Goes {
    /// To the storage of this add-on.
    Place(AddonId),
    Out(Out),
}

/// A goal that is no storage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Out {
    /// Back into the library's folder.
    ThisPc {},
    /// Into this folder, outside the library.
    Folder(PathBuf),
}

impl Goes {
    pub const THIS_PC: Self = Self::Out(Out::ThisPc {});

    pub const fn goal(&self) -> Goal {
        match self {
            Self::Place(_) => Goal::Place,
            Self::Out(Out::ThisPc {}) => Goal::ThisPc,
            Self::Out(Out::Folder(_)) => Goal::Folder,
        }
    }

    pub const fn place(&self) -> Option<&AddonId> {
        if let Self::Place(id) = self { Some(id) } else { None }
    }

    pub fn folder(&self) -> Option<&Path> {
        if let Self::Out(Out::Folder(folder)) = self { Some(folder) } else { None }
    }
}

/// How a move stands by the user's word and its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stand {
    #[default]
    Goes,
    /// It waits for the user, for this reason.
    Holds(Kept),
    Stopped,
    /// Every clip had its turn.
    Ended,
}

/// Which place of a storage it is: the bucket, the folder or the account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    /// The id copies there are recorded under.
    pub target: String,
    /// Where it lies, for a folder: its id does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

/// The places a move is between (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pins {
    pub from: Pin,
    /// None where the clips go to no storage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Pin>,
}

/// What the user ordered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    /// Which move it is, among those of every PC; empty until it began.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// `None` until both places were there once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<Pins>,
    pub from: AddonId,
    pub to: Goes,
    /// The copies in `from` go once `to` has its own.
    pub delete: bool,
    /// The clips in the order they go, each with its bytes.
    pub list: Vec<(ClipId, u64)>,
    pub stand: Stand,
}

impl Order {
    /// A move of the clips of `list` that has not begun.
    pub const fn new(from: AddonId, to: Goes, delete: bool, list: Vec<(ClipId, u64)>) -> Self {
        Self { id: String::new(), pins: None, from, to, delete, list, stand: Stand::Goes }
    }
}

/// The file of a version up to 0.8.0. What it lacks has its default.
#[derive(Deserialize)]
struct Old {
    from: AddonId,
    to: Goes,
    #[serde(default)]
    delete: bool,
    #[serde(default)]
    waiting: Vec<ClipId>,
    #[serde(default)]
    current: Option<ClipId>,
    #[serde(default)]
    failed: Vec<OldFailed>,
    #[serde(default)]
    held: Option<Kept>,
    #[serde(default)]
    stopping: bool,
    #[serde(default)]
    ended: bool,
}

#[derive(Deserialize)]
struct OldFailed {
    clip: ClipId,
}

impl From<Old> for Order {
    fn from(old: Old) -> Self {
        let left = old.current.into_iter().chain(old.waiting);
        let left = left.chain(old.failed.into_iter().map(|own| own.clip));
        let list: Vec<(ClipId, u64)> = left.map(|clip| (clip, 0)).collect();
        let stand = match old.held {
            Some(why) => Stand::Holds(why),
            None if list.is_empty() => Stand::Ended,
            None if old.ended || old.stopping => Stand::Stopped,
            None => Stand::Goes,
        };
        Self { stand, ..Self::new(old.from, old.to, old.delete, list) }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Read {
    Now(Order),
    Old(Old),
}

/// The move `file` has, if there is one, and whether one is there that does not read.
pub fn load(file: &Path) -> (Option<Order>, bool) {
    let loaded = json_file::load_json::<Option<Read>>(file);
    if let Some(note) = &loaded.note {
        tracing::warn!("The move of clips was not read: {note:?}");
    }
    let order = loaded.value.map(|read| match read {
        Read::Now(order) => order,
        Read::Old(old) => old.into(),
    });
    (order, loaded.note.is_some())
}

/// Writes `order`, or that there is none.
pub fn save(file: &Path, order: Option<&Order>) -> io::Result<()> {
    json_file::save_json(file, &order)
}

/// What the book says of a clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// It is where it goes, with so many bytes.
    Done(u64),
    /// The same, and something of it is still at the place it left, for this reason.
    Left(u64, Kept),
    /// The same, and an older copy of it stays beside the new one.
    Twice(u64),
    Failed(Kept),
    /// What failed gets another turn.
    Again,
}

/// How far the clips of the move are, line by line (module doc).
pub struct Book {
    path: PathBuf,
    file: Option<File>,
    /// Lines since the last flush.
    lines: u32,
}

impl Book {
    /// The book beside the order's `file`.
    pub fn beside(file: &Path) -> Self {
        Self { path: file.with_extension("log"), file: None, lines: 0 }
    }

    /// A new move begins, or none is there any more.
    pub fn clear(&mut self) -> io::Result<()> {
        self.file = None;
        match std::fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// What it says of each clip last. A line that was cut off says nothing.
    pub fn read(&self) -> HashMap<ClipId, Line> {
        let mut said = HashMap::new();
        let text = std::fs::read(&self.path).unwrap_or_default();
        for line in text.split(|byte| *byte == b'\n') {
            match serde_json::from_slice(line) {
                Ok((None::<ClipId>, Line::Again)) => {
                    said.retain(|_, line| !matches!(line, Line::Failed(_)));
                }
                Ok((Some(clip), line)) => {
                    said.insert(clip, line);
                }
                _ => {}
            }
        }
        said
    }

    /// Writes `line` of `clip`, or of the whole move.
    pub fn write(&mut self, clip: Option<ClipId>, line: &Line) -> io::Result<()> {
        let mut text = serde_json::to_vec(&(clip, line))?;
        text.push(b'\n');
        let file = match &mut self.file {
            Some(file) => file,
            none => none.insert(open(&self.path)?),
        };
        file.write_all(&text)?;
        self.lines += 1;
        if self.lines == FLUSHED {
            self.flush();
        }
        Ok(())
    }

    /// What was written outlives a power cut.
    pub fn flush(&mut self) {
        self.lines = 0;
        if let Some(Err(error)) = self.file.as_ref().map(File::sync_data) {
            tracing::warn!("The book of the move was not flushed: {error}");
        }
    }
}

/// Opens the book for its next line. A line that was cut off is ended first.
fn open(path: &Path) -> io::Result<File> {
    let is_cut = std::fs::read(path).is_ok_and(|text| text.last().is_some_and(|own| *own != b'\n'));
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    if is_cut {
        file.write_all(b"\n")?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const fn clip(n: u128) -> ClipId {
        ClipId::from_u128(n)
    }

    /// What a crash leaves: half a line at the end. Everything before it holds, and the next line
    /// stands on its own.
    #[test]
    fn a_line_that_was_cut_off_costs_that_line_alone() {
        let scratch = Scratch::new("carry-book");
        // The order is there before its book.
        save(&scratch.paths().clip_move_file(), None).unwrap();
        let mut book = Book::beside(&scratch.paths().clip_move_file());
        assert!(book.read().is_empty());
        let failed = Line::Failed("gone".to_owned().into());
        book.write(Some(clip(1)), &Line::Done(5)).unwrap();
        book.write(Some(clip(2)), &failed).unwrap();
        let mut text = std::fs::read(&book.path).unwrap();
        text.extend_from_slice(b"[\"0000");
        std::fs::write(&book.path, text).unwrap();
        let mut book = Book::beside(&scratch.paths().clip_move_file());
        book.write(Some(clip(3)), &Line::Done(7)).unwrap();
        let said = |own: &[(u128, Line)]| -> HashMap<ClipId, Line> {
            own.iter().map(|(n, line)| (clip(*n), line.clone())).collect()
        };
        let (one, three) = ((1, Line::Done(5)), (3, Line::Done(7)));
        assert_eq!(book.read(), said(&[one.clone(), (2, failed), three.clone()]));
        book.write(None, &Line::Again).unwrap();
        assert_eq!(book.read(), said(&[one, three]), "what failed waits again");
        book.clear().unwrap();
        assert!(book.read().is_empty());
    }

    /// A move that 0.8.0 left goes on with what it had not done, and one that holds or was stopped
    /// waits for the user.
    #[test]
    fn a_move_of_the_version_before_is_taken_over() {
        let scratch = Scratch::new("carry-old");
        let file = scratch.paths().clip_move_file();
        let (a, b, c) = (clip(1), clip(2), clip(3));
        let old = |rest: &str| {
            format!(
                r#"{{"from":"cloud-s3","to":"backspin-cloud","delete":true,"clips":9,"bytes":90,
                "done":6,"done_bytes":60,"waiting":["{a}"],"current":"{b}","fetched":["{b}"],
                "leaving":null,"failed":[{{"clip":"{c}","title":"x","reason":"y"}}],{rest}}}"#
            )
        };
        let whole = old(r#""held":null,"stopping":false,"ended":false"#);
        crate::atomic::write(&file, whole.as_bytes()).unwrap();
        let (order, is_broken) = load(&file);
        let order = order.unwrap();
        assert!(!is_broken && order.delete && order.to.goal() == Goal::Place);
        assert_eq!(order.list, [(b, 0), (a, 0), (c, 0)]);
        assert_eq!(order.stand, Stand::Goes);
        for (rest, wanted) in [
            (r#""held":"why""#, Stand::Holds("why".to_owned().into())),
            (r#""ended":true"#, Stand::Stopped),
        ] {
            crate::atomic::write(&file, old(rest).as_bytes()).unwrap();
            assert_eq!(load(&file).0.unwrap().stand, wanted);
        }
        let pin = |place: Option<&str>| Pin {
            target: "share".to_owned(),
            place: place.map(str::to_owned),
        };
        let pins = Pins { from: pin(None), to: Some(pin(Some("Z:"))) };
        let order = Order { id: "7".to_owned(), pins: Some(pins), ..order };
        save(&file, Some(&order)).unwrap();
        assert_eq!(load(&file), (Some(order), false));
        save(&file, None).unwrap();
        assert_eq!(load(&file), (None, false));
        crate::atomic::write(&file, b"{").unwrap();
        assert_eq!(load(&file), (None, true));
    }
}
