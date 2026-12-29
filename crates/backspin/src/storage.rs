//! A place that keeps clips elsewhere: say where it is, and the app copies, checks and plays.
//!
//! ```ignore
//! app.storage("NAS", Self::storage);
//! app.may(Permission::Storage, "Copies your clips to the folder you pick");
//!
//! fn storage(&self) -> Option<Storage> {
//!     let prefs = settings::<Prefs>();
//!     let folder = Folder { path: prefs.path, ..Folder::default() };
//!     let rules = Rules { after_days: prefs.after_days, ..Rules::default() };
//!     Some(Storage { rules, ..Storage::new("NAS", folder) })
//! }
//! ```
//!
//! It is read like a view: once a setting changes the app asks again. `None` is a place that is
//! not set up yet. The app keeps the last answer, so clips go up while the add-on rests.
//!
//! For its own page an add-on reads [`state`] and has [`check`], [`pause`], [`try_again`] and the
//! others. The entries in a clip's menu, the cloud on its card and playing from there are the
//! app's, the same for every storage.
//!
//! A service that signs an address for each piece of a clip has an add-on that provides [`Signs`]
//! and names its place with [`Signed`]. The app asks it for addresses and sends the bytes itself.

use backspin_contract::clip::ClipId;
use backspin_contract::op::{Answer, Media, Op, Question};
use backspin_contract::storage::StorageOp;

pub use backspin_contract::storage::{
    Begin, Begun, Check, Doing, Folder, Found, HeldPart, Line, PartAddress, ReadAddress, Rules, S3,
    SignIn, Signed, Space, Storage, StorageState, Stored, Upload, WhichParts,
};

use crate::error::Result;
use crate::interface::interface;
use crate::run;

/// How it goes. A view that reads it is drawn again while clips go up, at most once a second.
pub fn state() -> StorageState {
    match run::ask(Question::Storage) {
        Answer::Storage(Some(state)) => *state,
        _ => StorageState::default(),
    }
}

/// Looks whether the place can be used: writes a small file, reads it back, removes it. What it
/// found is in [`StorageState::check`] too.
pub async fn check() -> Result {
    run::work_only(Op::Storage(StorageOp::Check)).await
}

/// Holds the clips that go by themselves, or lets them go on.
pub fn pause(is_paused: bool) {
    run::order(Op::Storage(StorageOp::Pause(is_paused)));
}

/// Goes on after the place refused, and with the clips that did not go.
pub fn try_again() {
    run::order(Op::Storage(StorageOp::TryAgain));
}

/// Tests how fast the line is; [`StorageState::speed`] has the result.
pub fn measure() {
    run::order(Op::Storage(StorageOp::Measure));
}

/// Sends clips now, however old they are.
pub fn send(clips: impl IntoIterator<Item = ClipId>) {
    run::order(Op::Storage(StorageOp::Send(clips.into_iter().collect())));
}

/// Brings the clips into the library that lie there and are missing here.
pub fn find() {
    run::order(Op::Storage(StorageOp::Find));
}

/// Sends one more file there, beside no clip: what [`crate::media`] made. Its name there.
pub async fn put(name: impl Into<String>, file: Media) -> Result<String> {
    run::work(Op::Storage(StorageOp::Put { name: name.into(), file })).await
}

/// Deletes what [`put`] made.
pub async fn remove(object: impl Into<String>) -> Result {
    run::work_only(Op::Storage(StorageOp::Remove(object.into()))).await
}

/// What an add-on with a [`Signed`] place does for the app: `app.provide::<Signs>()`. An error's
/// [`crate::contract::op::FaultKind`] says what follows: `Missing` what is not there, `Full` no
/// room, `Busy` and `Unreachable` try again later, `NotAllowed` the user has to do something.
#[interface("backspin.signs/1")]
pub trait Signs {
    /// Starts an upload.
    async fn begin(&self, file: Begin) -> Result<Begun>;
    /// The parts that arrived.
    async fn held(&self, upload: String) -> Result<Vec<HeldPart>>;
    /// Where these parts go.
    async fn parts(&self, which: WhichParts) -> Result<Vec<PartAddress>>;
    /// Makes the file of its parts.
    async fn finish(&self, upload: String) -> Result<Stored>;
    async fn give_up(&self, upload: String) -> Result;
    /// Uploads whose time ran out and that still take space.
    async fn ended(&self) -> Result<Vec<String>>;
    /// Where a file is read from.
    async fn read(&self, object: String) -> Result<ReadAddress>;
    async fn list(&self) -> Result<Vec<Stored>>;
    async fn delete(&self, object: String) -> Result;
}
