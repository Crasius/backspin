//! What a storage does is the same whatever its place, a network share or a storage service: it
//! moves old clips there under the game gate, plays them from there, runs the user's actions on a
//! clip's copy and says what it does. That loop lives here once; a place brings what is its own:
//!
//! - **[`Desk`]**, on the control thread: the gates of the place (is it set up, may clips go), the
//!   work of its own (a test, a look for clips) and what the storage asks.
//! - **[`Place`]**, shared by the threads that serve the app: the way to a copy, whether copies
//!   may be deleted, and the place's [`Words`].
//! - **What shows it** ([`Shows`]): the state the host tells the storage.
//!
//! **Over the user's line** ([`Network`]). A place in the internet names the
//! user's limits: then several clips go up at once under the rate limit, the hours, the quiet line
//! and the word on metered connections hold, and the speed test runs. One without them, a folder in the network,
//! moves one clip at a time and asks no gate of the line.
//!
//! | Module | What it is |
//! |---|---|
//! | [`run`] | what runs around the control thread |
//! | [`control`] | the control thread: the gates and what starts next |
//! | `moves` | what it knows of the copies: what is due, the jobs, what became of them |
//! | `due` | the library as it was last read, the plan over it, the asks and what failed |
//! | `work` | a job on its worker: one clip's copy, its changed files, the sweep, a speed test |
//! | `status` | what the apps see of it: the status, the cards' slots |
//! | `wait` | why a clip waits, to the figure, and the log of it |
//! | `words` | what the copies are called, and what else differs between the kinds of place |
//! | [`mailbox`] | everything that wakes the control thread |
//! | [`front`] | the app's messages, each to where it is served |
//! | `clip` | one clip the app names: its menu, its actions, its stream |
//! | `places` | the Bring backs that run at once and those that wait |
//! | [`asked`] | the actions `Invoke` runs |
//! | [`hands`] | what a job of the storage's own works with (a public link's files) |
//! | `sends` | the clips such a job waits for |
//!
//! # Threads
//! - **Control thread**, the caller of [`run::serve`]. Its file I/O is the settings files and the
//!   library's scan.
//! - **Workers** (`bsp-copy`), one per job, in background processing mode, and the part threads
//!   of their transfers (`bsp_cloud::transfer`).
//! - **Resolver** (`bsp-resolve`), for the length of one name lookup (`crate::uploads::line`).
//! - **Pipe threads** (`bsp-ipc`) and the reader of the recorder's pipe.
//! - **Clip threads** (`front`): one per stream's open, clip menu and action on a copy, below
//!   normal priority; four Bring backs at once (`places`).

pub mod control;
pub mod front;
pub mod hands;
pub mod mailbox;
pub mod run;

pub(crate) mod clip;
mod due;
mod moves;
pub(crate) mod sends;
mod status;
mod wait;
mod words;
mod work;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use backspin_contract::storage::Speed;
use bsp_cloud::gate::{Connection, WaitReason};
use bsp_cloud::settings::{AfterUpload, CloudPlayback, LineMeasurement, NetworkLimits};
use bsp_cloud::target::{Target, TargetError};
use bsp_cloud::{CloudCopy, CloudSettings, TargetId};
use bsp_i18n::{Kept, Text};
use bsp_ipc::storage::message::status::Space;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;

use self::clip::Site;
use self::control::Moves;
pub use self::front::asked;
pub use self::words::{Kind, Words};
pub(crate) use self::work::forget_journal_of;
use crate::beside::StaysInUse;
use crate::uploads::line::Address;
use crate::uploads::overview::Overview;

/// The place as the threads that serve the app reach it (module doc). Each call says what holds
/// now, so a setting the user just saved is the one used.
pub trait Place: Send + Sync + 'static {
    fn addon(&self) -> AddonId;

    fn words(&self) -> &Words;

    /// How much of the clips that play from there may stay on this PC.
    fn playback(&self) -> CloudPlayback;

    /// The place's label while a clip can be sent there; `None` before it is set up.
    fn takes_clips(&self) -> Option<String>;

    /// Whether files there can be deleted.
    fn may_delete(&self) -> bool;

    /// The copy of `entry` this storage made, when it has one.
    fn copy_of(&self, entry: &ClipEntry) -> Option<CloudCopy>;

    /// The copy of `entry` on the place as it is set up now, by its target and account: where the
    /// next copy would go. Why that is not known (signed out, not set up), in the user's words.
    fn current_copy(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept>;

    /// The way to `copy`; building it touches nothing. Why not, in the user's words.
    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept>;

    /// Why the copy of `entry` stays at the place when the clip comes back to this PC.
    fn keeps(&self, entry: &ClipEntry) -> Option<Text>;

    /// Ends the public links of `clip`, whose copy is `copy`, before that is deleted. Why one may
    /// still work, in the user's words: then nothing is deleted.
    fn unshare(&self, clip: ClipId, copy: &CloudCopy) -> Result<(), Kept>;
}

/// Removes what earlier runs left at the place, given the folder of the journals and the time;
/// how many unfinished copies went.
pub type Sweep = fn(&dyn Target, &Path, WallTime) -> Result<u32, TargetError>;

/// How the uploads use the user's line (module doc, Over the user's line).
pub struct Network<'a> {
    pub limits: &'a NetworkLimits,
    /// Where the place is, for the route the quiet line watches.
    pub address: Address,
    /// Asks Windows for the connection to the internet (`bsp_cloud::connection`).
    pub connection: fn() -> io::Result<Connection>,
}

/// What a round ends with ([`Desk::show`]).
pub struct Shown {
    pub overview: Overview,
    pub is_paused: bool,
    /// The speed test's life, without what it found; at rest without a [`Network`].
    pub speed: Speed,
}

/// The place as the control thread runs it (module doc).
pub trait Desk {
    /// What the place posts to its control thread: the storage's asks, the ends of its own work.
    type Mail: Send + 'static;

    /// What the sweep at the start does.
    fn sweep(&self) -> Sweep;

    /// The place stores the CRC64NVME of a whole object.
    fn checksum(&self) -> bool;

    /// The rules of the plan: the age and the kinds.
    fn rules(&self) -> CloudSettings;

    /// The id the next copies are recorded under.
    fn target_id(&self) -> TargetId;

    /// The place's name in the library and on the cards; `None` before it is set up.
    fn label(&self) -> Option<String>;

    fn after_upload(&self) -> AfterUpload;

    /// Why no clip may go at all, by the place's own state; the first closed gate.
    fn closed(&self) -> Option<WaitReason>;

    /// How the uploads use the user's line; the same answer from the start to the end whether there
    /// is one, `None` for a place of the user's own.
    fn network(&self) -> Option<Network<'_>> {
        None
    }

    /// The speed test found this: into the settings, whose limits the next round asks for.
    fn measured(&mut self, _found: LineMeasurement, _moves: &mut Moves<Self::Mail>) {}

    /// A gate in the place's words.
    fn waits_text(&self, reason: WaitReason) -> Kept;

    /// A gate on the card of a clip that waits for it.
    fn badge(&self, reason: WaitReason) -> String {
        reason.badge().to_owned()
    }

    /// The way to the place for a new copy; why not, in the user's words.
    fn target(&self) -> Result<Arc<dyn Target>, Kept>;

    /// The loop is about to start; `site` is what the threads that serve the app share.
    fn begin(&mut self, _site: &Arc<Site>) {}

    /// One of the place's own messages.
    fn on(&mut self, mail: Self::Mail, moves: &mut Moves<Self::Mail>);

    /// Once a round, before anything starts.
    fn round(&mut self, _moves: &mut Moves<Self::Mail>) {}

    /// Work of the place's own waits for its start.
    fn is_due(&self) -> bool;

    /// Work of the place's own runs, and no copy starts beside it.
    fn is_busy(&self) -> bool;

    /// No job is on its way: starts the work that [`Self::is_due`].
    fn start_due(&mut self, moves: &mut Moves<Self::Mail>);

    /// When to look at [`Self::is_due`] again without any mail; `None` for never.
    fn next_look(&self) -> Option<TimeSpan> {
        None
    }

    /// A clip's copy ended, well or not.
    fn copy_ended(&mut self, _moves: &mut Moves<Self::Mail>) {}

    /// Whether an object that a newer one replaced stays, because work of the storage's own uses it
    /// (`crate::beside`); called on a worker's thread. None does, as most.
    fn stays_in_use(&self) -> Arc<StaysInUse> {
        Arc::new(|_object| false)
    }

    /// The space the place gives, for one that sets a limit.
    fn space(&self) -> Option<Space> {
        None
    }

    /// Whether copies at the place may be deleted; `None` while that is not known.
    fn can_delete(&self) -> Option<bool>;

    /// Once a round: how it goes from now on; whether that is another thing than before.
    fn show(&mut self, shown: Shown) -> bool;
}

/// What shows the state of the copies beside the app's own cards and menus. It is called from the
/// app's pipe and from the control thread.
pub trait Shows: Send + Sync {
    /// [`Desk::show`] had something new, or the language is another.
    fn draw_again(&self);

    /// The sidecar of the clip `clip` changed; the apps at the pipe hear it anyway.
    fn clip_changed(&self, clip: &str);
}

/// The storage's data folder, which only it writes: `uploads\<clip id>.json`, the journals of the
/// running copies, `downloads\<clip id>.json`, the maps of the Bring backs, and `cache\<clip id>\`, the blocks read of clips that play from the place.
#[derive(Clone, Debug)]
pub struct Files {
    dir: PathBuf,
}

impl Files {
    pub fn new(paths: &AppPaths, addon: &AddonId) -> Self {
        Self { dir: paths.addon_dir(addon) }
    }

    /// The journals, one per clip.
    pub fn journals_dir(&self) -> PathBuf {
        self.dir.join("uploads")
    }

    /// The journal of the running copy of `clip`.
    pub fn journal_file(&self, clip: ClipId) -> PathBuf {
        self.journals_dir().join(format!("{clip}.json"))
    }

    /// What a Bring back that ended has of its clips so far, one map per clip
    /// (`bsp_cloud::transfer::download`).
    pub fn downloads_dir(&self) -> PathBuf {
        self.dir.join("downloads")
    }

    /// The map of the Bring back of `clip`.
    pub fn download_file(&self, clip: ClipId) -> PathBuf {
        self.downloads_dir().join(format!("{clip}.json"))
    }

    /// Names the speed test's upload while there is one (`crate::storage`).
    pub fn speed_test(&self) -> PathBuf {
        self.dir.join("speed-test.json")
    }

    /// The blocks of clips that play from the place.
    pub fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }
}

/// A place that is nowhere, and the work on a library against a bucket, for tests.
#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::LazyLock;

    use bsp_cloud::transfer::Lanes;
    use bsp_cloud::wait::Timing;
    use bsp_model::time::{ManualClock, Timestamp};
    use bsp_store::library;
    use bsp_store::library::catalogue::Catalogue;

    use super::work::{Bench, Job, Outcome};
    use super::*;
    use crate::beside::Behind;
    use crate::uploads::jobs::{Places, Row};

    /// The work on the library of `paths` against the bucket at `target`.
    pub(crate) struct Uploader<'a> {
        pub(crate) paths: &'a AppPaths,
        pub(crate) addon: AddonId,
        pub(crate) target_id: TargetId,
        pub(crate) target: Arc<dyn Target>,
        pub(crate) now: WallTime,
    }

    impl Uploader<'_> {
        fn run(&self, job: Job) -> Result<(), String> {
            let bench = Bench {
                paths: self.paths.clone(),
                library: Catalogue::of(self.paths),
                files: Files::new(self.paths, &self.addon),
                clock: Arc::new(ManualClock::new(Timestamp::from_hns(1), self.now)),
                target: Arc::clone(&self.target),
                addon: self.addon.clone(),
                target_id: self.target_id.clone(),
                label: "Test".to_owned(),
                after_upload: AfterUpload::Keep,
                checksum: false,
                stays_in_use: Arc::new(|_object| false),
                words: Words::new(Kind::Bucket, "Test"),
                claims: Arc::default(),
                seat: Row::new(Places::One, Lanes::default()).seat(Timing::Speed(1), false),
            };
            let went = match work::run(job, &bench) {
                Outcome::Clip { result, .. } => result.map(|stored| assert!(stored.verified)),
                Outcome::Beside { result, .. } => result,
                _ => Ok(()),
            };
            went.map_err(|why| format!("{why:?}"))
        }

        pub(crate) fn send(&self, video: &Path) {
            self.try_to_send(video).unwrap();
        }

        pub(crate) fn try_to_send(&self, video: &Path) -> Result<(), String> {
            let entry = library::read_entry(video).map_err(|error| error.to_string())?;
            self.run(Job::Clip(Box::new(entry)))
        }

        /// Sends what changed beside the clips that are up; how many clips that were.
        pub(crate) fn follow(&self) -> usize {
            let went = self.try_to_follow();
            assert!(went.iter().all(Result::is_ok), "{went:?}");
            went.len()
        }

        /// The same with what became of each clip.
        pub(crate) fn try_to_follow(&self) -> Vec<Result<(), String>> {
            let scan = library::scan(&Catalogue::of(self.paths));
            let mut behind = Behind::default();
            let of_us = (&self.addon, &self.target_id);
            behind.read((&scan.entries, &scan.remote_only), of_us, self.now, |_| false);
            let clips = behind.clips().iter();
            clips.map(|own| self.run(Job::Beside(own.clip, own.video.clone()))).collect()
        }
    }

    /// The id of the test's add-on and of its place.
    pub(super) const SHELF: &str = "shelf";

    /// A folder in the network says them.
    pub(super) fn words() -> Words {
        Words::new(Kind::Folder, "")
    }

    pub(super) struct Shelf;

    impl Place for Shelf {
        fn playback(&self) -> CloudPlayback {
            CloudPlayback::default()
        }

        fn addon(&self) -> AddonId {
            AddonId::new(SHELF).unwrap()
        }

        fn words(&self) -> &Words {
            static OWN: LazyLock<Words> = LazyLock::new(words);
            &OWN
        }

        fn takes_clips(&self) -> Option<String> {
            None
        }

        fn may_delete(&self) -> bool {
            false
        }

        fn copy_of(&self, _entry: &ClipEntry) -> Option<CloudCopy> {
            None
        }

        fn keeps(&self, _entry: &ClipEntry) -> Option<Text> {
            None
        }

        fn unshare(&self, _clip: ClipId, _copy: &CloudCopy) -> Result<(), Kept> {
            Ok(())
        }

        fn current_copy(&self, _entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept> {
            Ok(None)
        }

        fn reach(&self, _copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept> {
            Err("nowhere".into())
        }
    }
}
