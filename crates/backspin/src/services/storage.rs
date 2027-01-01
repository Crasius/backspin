//! A place that keeps clips elsewhere: say where it is, and the app copies, checks and plays.
//!
//! ```ignore
//! app.storage("NAS", Self::storage);
//! app.may(Permission::Storage, "Copies your clips to the folder you pick");
//!
//! fn storage(&self) -> Option<Storage> {
//!     let prefs = settings::<Prefs>();
//!     let folder = Folder { path: prefs.path, ..Folder::default() };
//!     let rules = Rules { recordings: prefs.recordings, ..Rules::default() };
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

use std::future::{Future, IntoFuture};
use std::pin::Pin;

use backspin_contract::answer;
use backspin_contract::clip::ClipId;
use backspin_contract::op::{Answer, Op, Question};
pub(crate) use backspin_contract::storage::STORAGE;
use backspin_contract::storage::StorageOp;

pub use backspin_contract::storage::{
    Age, AgeUnit, Begin, Begun, Bringing, Brought, Check, ComesTo, Days, Details, Doing, Failed,
    Folder, Found, HeldPart, Hours, Line, Making, MakingStep, ObjectAddress, PartAddress, Plays,
    Published, Quality, ReadAddress, Rules, S3, Signed, Space, Speed, SpeedTest, Storage,
    StorageState, Stored, Upload, WhichParts,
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

/// The user came to the page: what it shows is looked up now.
pub fn show() {
    run::order(Op::Storage(StorageOp::Show));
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

/// Puts the clips that lie there and are missing in this library into it; how many. Their videos
/// stay there. How far it is stands in [`StorageState::bringing`].
pub async fn bring_back() -> Result<u32> {
    run::work(Op::Storage(StorageOp::BringBack), answer::COUNT).await
}

/// Brings what a public link to the clip plays to a [`Signed`] place: the clip itself when browsers
/// play it, else a copy made for them. Its files stay as long as [`Storage::keeps`] names them.
///
/// ```ignore
/// let shown = own.making.clone();
/// let published = storage::publish(clip.id, Quality::High)
///     .progress(move |making| shown.set(Some(making)))
///     .await?;
/// ```
pub fn publish(clip: ClipId, quality: Quality) -> Publish {
    Publish { clip, quality, shown: None }
}

/// See [`publish`].
#[must_use = "`.await` makes it"]
pub struct Publish {
    clip: ClipId,
    quality: Quality,
    shown: Option<Box<dyn Fn(Making)>>,
}

impl Publish {
    /// Hears which step it is at and how far that is.
    pub fn progress(mut self, shown: impl Fn(Making) + 'static) -> Self {
        self.shown = Some(Box::new(shown));
        self
    }
}

impl IntoFuture for Publish {
    type Output = Result<Published>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output>>>;

    fn into_future(self) -> Self::IntoFuture {
        let op = Op::Storage(StorageOp::Publish { clip: self.clip, quality: self.quality });
        let mut work = run::work(op, answer::PUBLISHED);
        Box::pin(async move {
            if let Some(shown) = self.shown {
                while let Some(making) = work.progress(answer::MAKING).await {
                    shown(making);
                }
            }
            work.await
        })
    }
}

/// What public links to the clip play, before one is made: `account` is that of the [`Signed`] place.
/// The app reads the clip's file for it, so ask in a menu and not on every card.
pub fn plays(clip: ClipId, account: &str) -> Plays {
    match run::ask(Question::Plays { clip, account: account.to_owned() }) {
        Answer::Plays(Some(plays)) => *plays,
        _ => Plays::default(),
    }
}

/// Gives up the files of a link that did not come to be.
pub fn discard(published: &Published) {
    run::order(Op::Storage(StorageOp::Discard(published.files())));
}

/// Files may have been deleted at a [`Signed`] place, as when a plan ended: takes the copies that
/// lie there no more out of the clips, also while the storage is closed. A list that fails decides
/// nothing.
pub async fn recheck() -> Result {
    run::work_only(Op::Storage(StorageOp::Recheck)).await
}

/// How many clips of this library have their video nowhere else.
pub async fn only_there() -> Result<u32> {
    run::work(Op::Storage(StorageOp::OnlyThere), answer::COUNT).await
}

/// The clips of this library whose copies these files at the place are.
pub async fn clips_of(files: Vec<String>) -> Result<Vec<(String, ClipId)>> {
    run::work(Op::Storage(StorageOp::ClipsOf(files)), answer::CLIPS_OF).await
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
    /// What lies there now, without reading it: a service may count every address it gives out as
    /// a reading.
    async fn look(&self, object: String) -> Result<Stored>;
    /// Where a file is read from.
    async fn read(&self, object: String) -> Result<ReadAddress>;
    /// Where many small files are read from; those the service does not give out so are left out.
    async fn reads(&self, objects: Vec<String>) -> Result<Vec<ObjectAddress>>;
    async fn list(&self) -> Result<Vec<Stored>>;
    async fn delete(&self, object: String) -> Result;
    /// The user deletes the clip's copy, whose video is `object`: every public link of the clip ends
    /// first, whatever file it plays. An error keeps the copy, for nobody could stop the link later.
    async fn unshare(&self, clip: ClipId, object: String) -> Result;
}
