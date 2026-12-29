//! The program of an add-on that keeps copies of the user's clips in **one place**: a network
//! share, a storage service. What such an add-on does is the same whatever the place: it moves
//! old clips there under the game gate, plays them from there, runs the user's
//! actions on a clip's copy and says what it does. That loop lives here once; an add-on brings
//! what is its own:
//!
//! - **[`Desk`]**, on the control thread: the settings, the gates of the place (is it set up, may
//!   clips go), the work of its own (a test, an account's read) and the page's asks.
//! - **[`Place`]**, shared by the threads that serve the app: the way to a copy, whether copies
//!   may be deleted, and the add-on's [`Words`].
//! - **What shows it** ([`Shows`]): the page of a program, or the state the host tells an add-on.
//!
//! The add-on `share` and the add-on `backspin-cloud` run on it ([`run::serve`]). The add-on
//! `cloud-s3` keeps a loop of its own: it is older and knows more
//! targets than one; both run on the same parts (`crate::uploads`).
//!
//! **Over the user's line** ([`Network`]). An add-on whose place lies in the internet names the
//! user's limits: then several clips go up at once under the rate limit, the hours, the quiet line
//! and the word on metered connections hold, and the speed test runs. One without them, as `share`,
//! moves one clip at a time and asks no gate of the line.
//!
//! | Module | What it is |
//! |---|---|
//! | [`run`] | the process around the control thread |
//! | [`control`] | the control thread: the gates and what starts next |
//! | `moves` | what it knows of the copies: the plan, the asks, the jobs |
//! | `work` | a job on its worker: one clip's copy, its changed files, the sweep, a speed test |
//! | `status` | what the apps see of it: the status, the cards' slots |
//! | [`mailbox`] | everything that wakes the control thread |
//! | [`front`] | the app's messages, each to where it is served |
//! | `clip` | one clip the app names: its menu, its actions, its stream |
//! | `places` | the Bring backs that run at once and those that wait |
//! | [`asked`] | the actions `Invoke` runs |
//! | [`own`] | what an add-on adds to a clip's menu, and what its jobs work with |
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

pub mod asked;
pub mod control;
pub mod front;
pub mod mailbox;
pub mod own;
pub mod run;

pub(crate) mod clip;
mod moves;
mod places;
pub(crate) mod sends;
mod status;
mod work;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_addon::message::Links;
use bsp_addon::message::status::Space;
use bsp_cloud::gate::{Connection, WaitReason};
use bsp_cloud::settings::{AfterUpload, LineMeasurement, NetworkLimits};
use bsp_cloud::source::StreamState;
use bsp_cloud::target::{Target, TargetError};
use bsp_cloud::{CloudCopy, CloudSettings, TargetId};
use bsp_i18n::{Kept, Text};
use bsp_ipc::ClientId;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;

use self::clip::Site;
use self::control::Moves;
use crate::beside::StaysInUse;
use crate::uploads::line::Address;
use crate::uploads::measure::{PlaceWords, Speed};
use crate::uploads::overview::Overview;

/// What an add-on says about its place, in the sentences this module makes (module doc).
///
/// The first four go into sentences of `locales/`. In a language with cases each stands in one:
/// in German `addon` and `place_first` are the subject and `place` follows "von" or "bei" ("von
/// der Netzwerkfreigabe").
#[derive(Clone, Copy, Debug)]
pub struct Words {
    /// The add-on at the start of a sentence ("The network share add-on").
    pub addon: Text,
    /// The place within a sentence ("the network share").
    pub place: Text,
    /// The place at the start of a sentence ("The network share").
    pub place_first: Text,
    /// Where a copy lies ("on the network share").
    pub at: Text,
    /// The menu's entry that sends a clip to the place of this label ("Move to NAS").
    pub send: fn(&str) -> String,
    /// The icon of that entry, a name of the app's set.
    pub icon: &'static str,
    /// The menu's entry that stops a clip on its way ("Stop copy").
    pub stop: Text,
    /// A clip on its way to the place of this label, on its card ("Copying to NAS").
    pub going: fn(&str) -> String,
    /// A clip that went to the place of this label, on its card ("Moved to NAS").
    pub went: fn(&str) -> String,
    /// Why nothing there can be deleted.
    pub no_delete: Text,
}

/// The place as the threads that serve the app reach it (module doc). Each call says what holds
/// now, so a setting the user just saved is the one used.
pub trait Place: Send + Sync + 'static {
    fn addon(&self) -> AddonId;

    fn words(&self) -> &'static Words;

    /// The place's label while a clip can be sent there; `None` before it is set up.
    fn takes_clips(&self) -> Option<String>;

    /// Whether files there can be deleted.
    fn may_delete(&self) -> bool;

    /// The copy of `entry` this add-on made, when it has one.
    fn copy_of(&self, entry: &ClipEntry) -> Option<CloudCopy>;

    /// The copy of `entry` on the place as it is set up now, by its target and account: where the
    /// next copy would go. Why that is not known (signed out, not set up), in the user's words.
    fn current_copy(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept>;

    /// The way to `copy`; building it touches nothing. Why not, in the user's words.
    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept>;

    /// Why the copy of `entry` stays at the place when the clip comes back to this PC.
    fn keeps(&self, entry: &ClipEntry) -> Option<Text> {
        self.own().and_then(|own| own.keeps(entry))
    }

    /// What the add-on adds to a clip's menu ([`own`]); nothing, as most.
    fn own(&self) -> Option<&dyn own::Own> {
        None
    }

    /// Why a stream of a copy ended, for the app; `None` for a state that ends none.
    fn ended(&self, state: StreamState) -> Option<Text> {
        state.sentence().filter(|_| state.is_ended())
    }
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
    /// The place in the words of the speed test.
    pub words: &'static PlaceWords,
}

/// What a round ends with, for the page ([`Desk::show`]).
pub struct Shown {
    pub overview: Overview,
    pub is_paused: bool,
    /// The speed test's life; at rest without a [`Network`].
    pub speed: Speed,
}

/// The place as the control thread runs it (module doc).
pub trait Desk {
    /// What this add-on posts to its control thread: the page's asks, the ends of its own work.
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

    /// A gate in this add-on's words.
    fn waits_text(&self, reason: WaitReason) -> Kept;

    /// A gate on the card of a clip that waits for it.
    fn badge(&self, reason: WaitReason) -> &'static str {
        reason.badge()
    }

    /// The way to the place for a new copy; why not, in the user's words.
    fn target(&self) -> Result<Arc<dyn Target>, Kept>;

    /// The loop is about to start; `site` is what the threads that serve the app share.
    fn begin(&mut self, _site: &Arc<Site>) {}

    /// The settings file may have changed: read it again.
    fn reload(&mut self);

    /// One of the add-on's own messages.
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

    /// Whether an object that a newer one replaced stays, because work of the add-on's own uses it
    /// (`crate::beside`); called on a worker's thread. None does, as most.
    fn stays_in_use(&self) -> Arc<StaysInUse> {
        Arc::new(|_object| false)
    }

    /// The space the place gives, for one that sets a limit.
    fn space(&self) -> Option<Space> {
        None
    }

    /// The public links to the clips, asked after [`Self::show`]; none, as most.
    fn links(&self) -> Links {
        Links::default()
    }

    /// Whether copies at the place may be deleted; `None` while that is not known.
    fn can_delete(&self) -> Option<bool>;

    /// Once a round: what the page shows from now on; whether that is another thing than before.
    /// An open page is drawn anew then, without waiting for input.
    fn show(&mut self, shown: Shown) -> bool;
}

/// What shows the state of the copies beside the app's own cards and menus. It is called from the
/// app's pipe and from the control thread.
pub trait Shows: Send + Sync {
    /// The app opens the settings view in `section`, under its own number.
    fn open(&self, by: (ClientId, u32), section: &str) -> io::Result<()>;

    fn close(&self, by: (ClientId, u32));

    /// The app `client` left; what it had open ends.
    fn gone(&self, client: ClientId);

    /// [`Desk::show`] had something new, or the language is another.
    fn draw_again(&self);

    /// The sidecar of the clip `clip` changed; the apps at the pipe hear it anyway.
    fn clip_changed(&self, _clip: &str) {}

    /// Closes everything; the copies end next.
    fn close_all(&self);
}

/// The add-on's data folder, which only it writes: `uploads\<clip id>.json`, the journals of the
/// running copies, and `cache\<clip id>\`, the blocks read of clips that play from the place.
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

    /// The blocks of clips that play from the place.
    pub fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }
}

/// A place that is nowhere, for the tests of this module.
#[cfg(test)]
mod test_support {
    use bsp_i18n::Catalog;

    use super::*;

    /// The id of the test's add-on and of its place.
    pub(super) const SHELF: &str = "shelf";

    /// The shelf's own words in both languages, as an add-on brings its own.
    static SHELF_WORDS: Catalog = Catalog::new(&[
        (
            "en",
            r#"{ "addon": "The test add-on", "place": "the shelf", "place_first": "The shelf",
                 "at": "on the shelf", "stop": "Stop copy",
                 "no_delete": "Nothing on the shelf can be deleted." }"#,
        ),
        (
            "de",
            r#"{ "addon": "Das Test-Add-on", "place": "dem Regal", "place_first": "Das Regal",
                 "at": "auf dem Regal", "stop": "Kopieren stoppen",
                 "no_delete": "Auf dem Regal lässt sich nichts löschen." }"#,
        ),
    ]);

    const fn shelf(key: &'static str) -> Text {
        Text::new(&SHELF_WORDS, key)
    }

    pub(super) const WORDS: Words = Words {
        addon: shelf("addon"),
        place: shelf("place"),
        place_first: shelf("place_first"),
        at: shelf("at"),
        send: |label| format!("Move to {label}"),
        icon: "hard_drives",
        stop: shelf("stop"),
        going: |label| format!("Copying to {label}"),
        went: |label| format!("Moved to {label}"),
        no_delete: shelf("no_delete"),
    };

    pub(super) struct Shelf;

    impl Place for Shelf {
        fn addon(&self) -> AddonId {
            AddonId::new(SHELF).unwrap()
        }

        fn words(&self) -> &'static Words {
            &WORDS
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

        fn current_copy(&self, _entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept> {
            Ok(None)
        }

        fn reach(&self, _copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept> {
            Err("nowhere".into())
        }
    }
}
