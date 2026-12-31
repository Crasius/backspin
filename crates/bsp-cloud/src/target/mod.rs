//! The contract a storage target fulfils (`docs/architecture.md`, Cloud, The target contract).
//!
//! One trait, [`Target`], implemented by S3 ([`s3`]) and by a folder on a network share
//! ([`share`]); the transfers, the journal and the checks know only the trait. What a kind of
//! target can do is data, [`TargetTraits`], and the two rules that hang on it hang on the traits,
//! never on a target's name: a local file leaves this PC only for a target that proves an unchanged
//! copy and reads ranges ([`TargetTraits::lets_local_file_go`]), and a clip plays from the cloud
//! only from such a target.
//!
//! # An upload in calls
//! [`Target::begin`] starts an upload or picks up the one a journal names and says which parts
//! the target still holds; [`Target::send`] sends one piece; [`Target::finish`] makes the
//! object; [`Target::abort`] gives up an unfinished upload, which costs storage until then.
//! A file within one part is one piece and needs no upload id.
//!
//! # Names
//! An [`ObjectPlan`] names its object relative to the target's own root (an S3 target's prefix
//! in its bucket): `<game folder>/<file name>`. A [`Session`] and a [`RemoteRef`] carry the
//! object's full name on the target, which is what a sidecar records
//! (`crate::CloudCopy::object`) and what [`Target::stat`], [`Target::read`] and
//! [`Target::delete`] take. What goes beside a video that is there already is named in full
//! ([`ObjectPlan::is_full_name`]): the root may be another one by now.
//!
//! # A name that is given once
//! A bucket keeps an object by its name alone, and two PCs, other programs and earlier builds write to one
//! bucket. A name that can have first this and then that video makes every delete and every resume guess
//! whose write lies there now, and a write there lands on whatever came meanwhile. So **every new object of
//! a bucket gets a name nobody ever had and nobody will have** ([`names::once`]): the one the clip has, and
//! behind it 64 bits of the system's random numbers. What goes with a video has its name, mark and all, with
//! another extension (`crate::CloudCopy::sibling`). So nothing is looked for before a write and nothing after
//! it, no write asks for a condition, and one whose answer was lost goes again under the same name.
//!
//! People see the name without the mark ([`names::bare`]). A target that names its objects by itself
//! ([`Target::names_objects`]) does the same on its side: it takes a name for a label, and two may have the
//! same.
//!
//! **Which write a [`Recorded`] object is** follows from it, and there is no other rule:
//! - under a name that was given once ([`Target::is_once`]) the name says it, whatever the size, the sums,
//!   the version and the clocks say: nobody else writes there;
//! - under any other name its version does, where the target recorded one;
//! - with neither, nothing does. Size, `ETag` and checksum ([`RemoteStat`]) say that two objects
//!   hold the same bytes, and another PC with the same clip writes the same bytes.
//!
//! # A name that is taken
//! Two kinds of names may have others:
//! - **In a folder on a share** people look for their clips, so names stay as the clips are called. A new
//!   object gets one under which nothing lies, whatever its extension ([`Target::free_name`]): the one it is
//!   to have, else the first of ` (2)`, ` (3)`, .. as in the library. Somebody may take it before the upload
//!   ends. What is there stays ([`Problem::Taken`]): a share gives a finished file its name only where
//!   nothing has it, and the transfer starts over under another name.
//! - **In a bucket, the names of copies that earlier builds sent.** Nothing new comes there. An upload such
//!   a build began there is given up and begins again ([`Target::may_go_on`]). Only a file beside such a
//!   video may still change: what takes the place of an object says which ([`Over::One`]), and only
//!   that one goes; one that is new there is made only where nothing is ([`Over::Nothing`]).
//!
//! # Errors
//! [`TargetError`] says what failed in the target's own words and sorts every failure into one
//! of four classes ([`ErrorClass`]): try again later, the target refuses this setup, this clip
//! cannot go, the target lacks the call. The retry rule keys on the class
//! (`crate::transfer::retry`). No error holds a key, a signature or a signed URL.
//!
//! # Deleting
//! What is deleted is the very object that was recorded ([`Recorded`]; A name that is given once). Under a
//! name that was given once that is whatever lies there. Under any other name it is the recorded version
//! where there is one; elsewhere the object is looked at right before and has to be the recorded one in
//! everything the target says of it. One that is not is [`Problem::Replaced`], and one that is gone
//! [`Problem::Missing`]: nothing is asked for then.
//!
//! What another object came in the place of goes by itself ([`Target::retire`]), and only while that
//! one is there and held ([`Target::hold`]). **In a bucket only what has a name that was given once goes so**
//! ([`Target::retires`]). Under any other name two PCs may have the same clip, no record says whose write
//! lies there, and nobody is there to ask: it stays until the user deletes it. A folder on a share tells
//! the very file ([`share`]).

mod blocks;
mod cut;
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
pub mod names;
pub mod s3;
pub mod share;
pub mod word;

use std::io::{self, Read};
use std::path::Path;

use bsp_i18n::{Kept, kept, text};
use serde::{Deserialize, Serialize};

use crate::CloudCopy;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::HeldFile;

pub use self::blocks::failure_of;
pub use self::cut::Cut;
pub use self::names::{Whose, whose};
use self::word::Word;
use crate::verify::{Md5, bare_etag};

/// Bytes of one ranged read of [`read_whole`] (our own).
const READ: u64 = 4 << 20;

/// A storage target (module doc).
pub trait Target: Send + Sync {
    /// What this kind of target can do; decides what the settings offer.
    fn traits(&self) -> TargetTraits;
    /// Whether the target answers and the credentials hold; what the probe found.
    fn check(&self) -> Result<Probe, TargetError>;
    /// What proves the parts of an upload to it, as its last probe found it.
    fn proof(&self) -> Proof {
        Proof::Ahead
    }
    /// Where its objects lie, for one whose id does not say it: what is known of an upload to another
    /// place is no use here.
    fn place(&self) -> Option<String> {
        None
    }
    /// Starts an upload, or picks up the one the journal names. A `resume` the target no longer
    /// knows is [`Problem::Missing`].
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError>;
    /// Sends one piece of a session; the answer goes into the journal.
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError>;
    /// Makes the object from the pieces, all of them, in order. `crc64nvme` is the checksum of
    /// the whole object, for a session that sends checksums.
    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError>;
    /// Gives up an unfinished upload and frees what it holds.
    fn abort(&self, session: &Session) -> Result<(), TargetError>;
    /// The unfinished uploads of `object` (its name under the target's root), or with `None`
    /// every one under the root, whoever began them. A target may answer the second with
    /// fewer than there are: `MinIO` lists unfinished uploads by their object's whole name only.
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError>;
    /// What the target holds for a finished upload: size and checksum, as far as it tells.
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError>;
    /// Bytes of a stored object from `range.start`, at most `into.len()` and `range.len` of
    /// them; fewer at the object's end. With an `ETag` in `remote`, a replaced object is
    /// [`Problem::Replaced`]. A target without ranged reads answers [`Problem::Unsupported`].
    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError>;
    /// The same for a range that is too long for one piece of memory: `into` takes the bytes as they
    /// come. How many did; fewer than asked for is no failure, the rest is asked for again.
    fn fetch(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut dyn Sink,
    ) -> Result<u64, TargetError> {
        let room = into.room();
        let len = u64::try_from(room.len()).unwrap_or(u64::MAX).min(range.len);
        let read = self.read(remote, ByteRange { len, ..range }, room)?;
        into.came(read).map_err(|_told_by_the_sink| TargetError::stopped(text!("call.read")))?;
        Ok(u64::try_from(read).unwrap_or(0))
    }
    /// The same for whoever reads them at a pace of their own: another target's upload. They end early
    /// only with an error ([`failure_of`]).
    fn open<'a>(
        &'a self,
        remote: &'a RemoteRef,
        range: ByteRange,
    ) -> Result<Box<dyn Read + Send + 'a>, TargetError> {
        Ok(Box::new(blocks::Blocks::new(self, remote, range)))
    }
    /// The full name for a new object that is to be called `name` under the root (module doc, A name that
    /// is given once; A name that is taken).
    fn free_name(&self, name: &str) -> Result<String, TargetError>;
    /// Whether it names its objects by itself and takes a name for a label.
    fn names_objects(&self) -> bool {
        false
    }
    /// Whether the name `object` was given to one upload alone, ever (module doc, A name that is given
    /// once). What lies under it, and beside it, is that upload's.
    fn is_once(&self, _object: &str) -> bool {
        self.names_objects()
    }
    /// Whether an upload that began under the name `object` goes on there: not where every new object gets a
    /// name that is given once and this is none (module doc, A name that is taken).
    fn may_go_on(&self, _object: &str) -> bool {
        true
    }
    /// Whether what lies under the name of `video` and beside it says that it is `clip`'s; asked before
    /// that video is deleted. Only a place where other programs put clips too has to look.
    fn names(&self, _video: &str, _clip: ClipId) -> Result<bool, TargetError> {
        Ok(true)
    }
    /// Whether two full names are one object's now.
    fn is_one(&self, one: &str, other: &str) -> Result<bool, TargetError> {
        Ok(one == other)
    }
    /// The object that was recorded, asked for at this moment and held where the target can hold one.
    /// `None` when it is gone or another one is in its place; every other failure is no answer.
    fn hold(&self, own: &Recorded) -> Result<Option<Hold>, TargetError> {
        looked_at(self, own)
    }
    /// The same with its bytes looked at once more, where all that is known of them is what was sent:
    /// what another copy's delete rests on.
    fn prove(&self, own: &Recorded) -> Result<Option<Hold>, TargetError> {
        self.hold(own)
    }
    /// Whether [`Target::prove`] reads all of the object.
    fn reads_to_prove(&self) -> bool {
        false
    }
    /// Whether the file at `path` is the very one that is stored as `own` here.
    fn is_at(&self, _own: &str, _path: &Path) -> Result<bool, TargetError> {
        Ok(false)
    }
    /// Whether `folder` is where the objects lie, or in it, or holds it.
    fn meets(&self, _folder: &Path) -> Result<bool, TargetError> {
        Ok(false)
    }
    /// The words that lie right under the target's folder and whose names begin with `start`
    /// ([`word`]); none where it has none to show.
    fn words(&self, _start: &str) -> Result<Vec<Word>, TargetError> {
        Ok(Vec::new())
    }
    /// Deletes the object that was recorded and no other one (module doc, Deleting).
    fn delete(&self, own: &Recorded) -> Result<(), TargetError>;
    /// Whether it deletes many objects with one call ([`Target::delete_many`]).
    fn deletes_many(&self) -> bool {
        false
    }
    /// [`Target::delete`] of each of `own`, in as few calls as the target has for them; what became of
    /// each, in their order.
    fn delete_many(&self, own: &[Recorded]) -> Vec<Result<(), TargetError>> {
        own.iter().map(|own| self.delete(own)).collect()
    }
    /// Whether an object of the name `object` that was sent from here may go by itself (module doc,
    /// Deleting).
    fn retires(&self, object: &str) -> bool {
        self.is_once(object)
    }
    /// The same as [`Self::delete`] with nobody who asked for it, because another one came in its place. A
    /// target whose place the user may swap for a copy of it takes only what it knows for the very one.
    fn retire(&self, own: &Recorded) -> Result<(), TargetError> {
        self.delete(own)
    }
    /// Closes every connection to the target now; a call in flight on another thread fails at
    /// once instead of waiting on its socket. Later calls connect anew.
    fn hang_up(&self);
}

/// An object that was there ([`Target::hold`]). In a folder nobody writes to it, deletes it or takes its
/// name while this lives; elsewhere nothing can be held.
#[derive(Debug, Default)]
pub struct Hold {
    file: Option<HeldFile>,
}

impl Hold {
    /// Whether a file is held: it is there as long as this lives.
    pub const fn is_of_a_file(&self) -> bool {
        self.file.is_some()
    }
}

/// [`Target::hold`] where nothing can be held: by what the `target` says of the object.
pub fn looked_at<T: Target + ?Sized>(
    target: &T,
    own: &Recorded,
) -> Result<Option<Hold>, TargetError> {
    match target.stat(&RemoteRef::of(own)) {
        Ok(now) => Ok(own.is(&now).then(Hold::default)),
        Err(error) if matches!(error.problem, Problem::Missing | Problem::Replaced) => Ok(None),
        Err(error) => Err(error),
    }
}

/// What a kind of target can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "six independent abilities of a target; each is asked for by its name"
)]
pub struct TargetTraits {
    /// It returns any range of a stored object.
    pub reads_ranges: bool,
    /// It reports the size and a checksum of the bytes it holds.
    pub proves_copy: bool,
    /// It stores the bytes as they were sent (a video platform re-encodes).
    pub keeps_bytes: bool,
    /// An upload goes on after a pause or a crash.
    pub resumes: bool,
    /// The user signs in in a browser instead of entering keys.
    pub needs_sign_in: bool,
    /// The target counts uploads per day.
    pub daily_count: bool,
}

impl TargetTraits {
    /// Whether a verified copy on such a target lets the local file go, and whether a clip
    /// plays from it (module doc).
    pub const fn lets_local_file_go(self) -> bool {
        self.reads_ranges && self.proves_copy && self.keeps_bytes
    }
}

/// What a connection test found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probe {
    /// The key may delete objects.
    pub can_delete: bool,
    /// The target stores a full-object CRC64NVME and returns it.
    pub stores_crc64nvme: bool,
    pub proof: Proof,
}

/// What proves that the parts of an upload arrived as they were sent. A target is asked for no more
/// than it was seen to do ([`Probe::proof`]): the connection test makes an upload in parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    /// Each part goes with its MD5 ahead, and its CRC64NVME where the target stores one, and the
    /// target refuses one that is damaged. Every target does this, so it holds until more is known.
    #[default]
    Ahead,
    /// The target keeps a CRC64NVME of every object by itself. It is held against ours once the
    /// object is made.
    Checksum,
    /// The target answers each part with its MD5 as the `ETag`, which is held against that of the bytes
    /// that went: for bytes nobody can sum up before they go (`crate::transfer`, Stored).
    Passing,
}

/// The object an upload makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectPlan {
    /// The object's name under the target's root (module doc, Names).
    pub name: String,
    /// `name` is the full name already, as a sidecar records it (module doc, Names).
    pub is_full_name: bool,
    pub size: ByteSize,
    /// The size of every piece but the last.
    pub part_size: ByteSize,
    /// The upload sends a CRC64NVME with every piece and for the whole object.
    pub checksum: bool,
    /// What has to be there under a name that others may have; `None` where nobody asks (module doc, A name
    /// that is taken).
    pub over: Option<Over>,
}

/// What lies under the name of an object that is about to be made there ([`ObjectPlan::over`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    /// Nothing. [`Problem::Unsupported`] from a target that cannot hold to it.
    Nothing,
    /// The object the target said this of, whose place it takes.
    One(RemoteStat),
}

impl ObjectPlan {
    /// Whether the object goes up as one piece, without an upload id.
    pub fn is_single(&self) -> bool {
        self.size <= self.part_size
    }
}

/// The upload a journal names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resume {
    pub upload_id: String,
}

/// A running upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// The object's full name on the target.
    pub object: String,
    /// `None` for an object that goes up as one piece.
    pub upload_id: Option<String>,
    /// The pieces the target holds of a resumed upload.
    pub held: Vec<HeldPiece>,
    pub checksum: bool,
    /// As in its plan ([`ObjectPlan::over`]); `None` for an upload that is only given up.
    pub over: Option<Over>,
}

/// An upload the target holds unfinished, whoever began it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub session: Session,
    /// When it began, or was written to last; `None` where the target does not say.
    pub since: Option<WallTime>,
}

/// A piece the target holds of an unfinished upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldPiece {
    pub number: u32,
    pub len: u64,
    pub etag: String,
}

/// One piece on its way: its number from 1, its length, its MD5 and its bytes.
pub struct Piece<'a> {
    pub number: u32,
    pub len: u64,
    /// What the target is to hold the bytes against as they arrive; none where the proof comes after
    /// ([`Proof`]).
    pub md5: Option<Md5>,
    /// The CRC64NVME of this piece, for a session that sends checksums.
    pub crc64nvme: Option<u64>,
    pub body: &'a mut (dyn Read + Send),
    /// Ends the call alone, for a piece that goes over two connections.
    pub cut: Option<&'a Cut>,
}

/// A piece the target took, as the journal keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceDone {
    pub number: u32,
    pub len: u64,
    /// None where the whole object's checksum is the proof ([`Proof::Checksum`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md5: Option<Md5>,
    /// What the target answered; [`Target::finish`] sends it back.
    pub etag: String,
    /// The CRC64NVME of this piece; [`Target::finish`] names it again where it was sent with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc64nvme: Option<u64>,
    /// The version an object of one piece became ([`RemoteStat::version`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// A stored object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRef {
    /// The object's full name on the target.
    pub object: String,
    /// The `ETag` it had when it was stored; reads send it, so a replaced object is an error.
    pub etag: Option<String>,
    /// The version it was stored as, where the target said one.
    pub version: Option<String>,
    /// How long it is, where that is known; an answer that holds the whole object is held against it.
    pub size: Option<ByteSize>,
}

impl RemoteRef {
    /// The video a sidecar's copy records.
    pub fn of_copy(copy: &CloudCopy) -> Self {
        Self::of(&copy.video())
    }

    /// An object as it was recorded; a label's file has only its name.
    pub fn of(own: &Recorded) -> Self {
        let RemoteStat { size, etag, version, .. } = own.stat.clone();
        let etag = Some(etag).filter(|own| !own.is_empty());
        let size = Some(size).filter(|own| own.as_bytes() > 0);
        Self { object: own.object.clone(), etag, version, size }
    }

    /// An object by its name alone, whatever it holds now.
    pub fn named(object: String) -> Self {
        Self { object, etag: None, version: None, size: None }
    }
}

/// What the target reports for a stored object.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteStat {
    pub size: ByteSize,
    pub etag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc64nvme: Option<u64>,
    /// Which of the objects that ever had the name it is, where the target tells them apart: a
    /// bucket's version id; in a folder, which file it is and when it was changed last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl RemoteStat {
    /// Whether `now` reports the bytes this one did, in everything this one knows of them.
    pub fn matches(&self, now: &Self) -> bool {
        self.size == now.size
            && bare_etag(&self.etag) == bare_etag(&now.etag)
            && (self.crc64nvme.is_none() || self.crc64nvme == now.crc64nvme)
    }
}

/// An object as it was when it was stored or proven: what a delete holds the one that is there
/// against (module doc, Deleting).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recorded {
    /// Its full name on the target.
    pub object: String,
    #[serde(flatten)]
    pub stat: RemoteStat,
}

impl Recorded {
    /// Whether it is what lies under its name `now`. A target that names its objects by itself gives a name
    /// to one alone, and none of the rest is recorded ([`CloudCopy::stored`]).
    pub fn is(&self, now: &RemoteStat) -> bool {
        self.stat.etag.is_empty() || self.stat.matches(now)
    }
}

/// Takes the bytes of a range as they come ([`Target::fetch`]).
pub trait Sink {
    /// Memory for the next bytes: never none before the range is whole.
    fn room(&mut self) -> &mut [u8];
    /// `count` bytes came into it. A failure ends the call.
    fn came(&mut self, count: usize) -> io::Result<()>;
    /// What ends the call alone, for a range that comes over two connections.
    fn cut(&self) -> Option<&Cut> {
        None
    }
}

/// `len` bytes from `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub len: u64,
}

impl ByteRange {
    /// What is left of it behind its first `came` bytes.
    pub(crate) const fn from(self, came: u64) -> Self {
        Self { start: self.start + came, len: self.len.saturating_sub(came) }
    }
}

/// What a caller does about a failure (module doc, Errors).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    /// It may pass: try again later.
    Later,
    /// The target refuses the keys or is not where the settings say; it stays stopped until
    /// the user tests the connection again.
    Refused,
    /// This object cannot go, or is not there.
    Clip,
    /// The target lacks the call.
    Unsupported,
}

/// What went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No route, no name, a timeout, a dropped connection.
    Unreachable,
    /// The target is busy or failed inside (5xx, 429, a request timeout).
    Busy,
    /// A piece arrived damaged; it is sent again.
    Damaged,
    /// The transfer was told to stop, or the connections were hung up.
    Stopped,
    /// The keys are refused or lack the right.
    KeysRefused,
    /// The bucket is not there, or is somewhere else than the settings say.
    NoBucket,
    /// The target's place is not one this module connects to (an endpoint that is neither
    /// `https` nor loopback, a name that is no bucket's).
    BadSetup,
    /// The space the target gives the user is used up.
    Full,
    /// The target will not take this object.
    Rejected,
    /// The object or the upload is not there.
    Missing,
    /// The object was replaced since it was stored.
    Replaced,
    /// Another object has the name (module doc, A name that is taken).
    Taken,
    /// A read starts at or past the object's end.
    PastEnd,
    /// The target lacks the call.
    Unsupported,
}

impl Problem {
    pub const fn class(self) -> ErrorClass {
        match self {
            Self::Unreachable | Self::Busy | Self::Damaged | Self::Stopped => ErrorClass::Later,
            Self::KeysRefused | Self::NoBucket | Self::BadSetup | Self::Full => ErrorClass::Refused,
            Self::Rejected | Self::Missing | Self::Replaced | Self::Taken | Self::PastEnd => {
                ErrorClass::Clip
            }
            Self::Unsupported => ErrorClass::Unsupported,
        }
    }
}

/// A failed call on a target (module doc, Errors).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", .what.source())]
pub struct TargetError {
    pub problem: Problem,
    /// What failed, for the log and the settings page. Never a secret.
    pub what: Kept,
    /// How long the target asked to wait (`Retry-After`).
    pub retry_after: Option<TimeSpan>,
}

impl TargetError {
    pub fn new(problem: Problem, what: impl Into<Kept>) -> Self {
        Self { problem, what: what.into(), retry_after: None }
    }

    /// The call `what` failed because of `why`.
    pub fn of_call(problem: Problem, what: impl Into<Kept>, why: impl Into<Kept>) -> Self {
        Self::new(problem, kept!("call.failed", what = what.into(), why = why.into()))
    }

    /// The call `what` found another object under the name.
    pub fn taken(what: impl Into<Kept>) -> Self {
        Self::of_call(Problem::Taken, what, text!("why.taken"))
    }

    /// The call `what` was told to stop.
    pub fn stopped(what: impl Into<Kept>) -> Self {
        Self::of_call(Problem::Stopped, what, text!("why.stopped"))
    }

    pub const fn class(&self) -> ErrorClass {
        self.problem.class()
    }

    pub fn is(&self, problem: Problem) -> bool {
        self.problem == problem
    }

    /// The same as a matter of one clip where it says that the target refuses: it may refuse a delete and
    /// take uploads, and a key that may not list a bucket is refused what is not there.
    #[must_use]
    pub fn of_one_clip(mut self) -> Self {
        if self.class() == ErrorClass::Refused {
            self.problem = Problem::Rejected;
        }
        self
    }
}

/// What `target` holds under the name `object` now, if anything.
pub fn there(target: &dyn Target, object: &str) -> Result<Option<RemoteStat>, TargetError> {
    match target.stat(&RemoteRef::named(object.to_owned())) {
        Err(error) if error.is(Problem::Missing) => Ok(None),
        found => found.map(Some),
    }
}

/// The bytes of an object as it was recorded, at most `largest`; `None` when it is longer, or not there any
/// more under its name.
pub fn read_recorded(
    target: &dyn Target,
    own: &Recorded,
    largest: u64,
) -> Result<Option<Vec<u8>>, TargetError> {
    let read = read_named(target, &own.object, largest)?;
    Ok(read.filter(|(now, _)| own.is(now)).map(|(_, bytes)| bytes))
}

/// The bytes of the stored object `object` of at most `largest` bytes; `None` when it is not there or
/// longer.
pub fn read_whole(
    target: &dyn Target,
    object: &str,
    largest: u64,
) -> Result<Option<Vec<u8>>, TargetError> {
    Ok(read_named(target, object, largest)?.map(|(_, bytes)| bytes))
}

/// The same with what the target says of the object: the bytes are read in ranges under the `ETag` it
/// has now.
pub fn read_named(
    target: &dyn Target,
    object: &str,
    largest: u64,
) -> Result<Option<(RemoteStat, Vec<u8>)>, TargetError> {
    let Some(stat) = there(target, object)? else { return Ok(None) };
    let size = stat.size.as_bytes();
    if size > largest {
        tracing::warn!("The object {object} is {size} bytes; not read.");
        return Ok(None);
    }
    let remote = RemoteRef::of(&Recorded { object: object.to_owned(), stat: stat.clone() });
    let mut bytes = vec![0_u8; usize::try_from(size).unwrap_or(0)];
    let mut got = 0_usize;
    while got < bytes.len() {
        let into = bytes.get_mut(got..).unwrap_or_default();
        let len = u64::try_from(into.len()).unwrap_or(0).min(READ);
        let range = ByteRange { start: u64::try_from(got).unwrap_or(0), len };
        let read = target.read(&remote, range, into)?;
        if read == 0 {
            return Err(TargetError::new(Problem::PastEnd, text!("copy.ends_early")));
        }
        got += read;
    }
    Ok(Some((stat, bytes)))
}
