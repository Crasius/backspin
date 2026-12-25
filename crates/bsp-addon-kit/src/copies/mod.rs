//! The program of an add-on that keeps copies of the user's clips in **one place**: a network
//! share, a storage service. What such an add-on does is the same whatever the place: it moves
//! old clips there one at a time under the game gate, plays them from there, runs the user's
//! actions on a clip's copy and says what it does. That loop lives here once; an add-on brings
//! what is its own:
//!
//! - **[`Desk`]**, on the control thread: the settings, the gates of the place (is it set up, may
//!   clips go), the work of its own (a test, an account's read) and the page's asks.
//! - **[`Place`]**, shared by the threads that serve the app: the way to a copy, whether copies
//!   may be deleted, and the add-on's [`Words`].
//! - **The page** ([`Pages`]): what draws the settings view.
//!
//! The add-on `share` and the add-on `backspin-cloud` run on it ([`run::serve`]). The add-on
//! `cloud-s3` keeps a loop of its own: it sends several clips at once and measures the line,
//! which this one does not.
//!
//! | Module | What it is |
//! |---|---|
//! | [`run`] | the process around the control thread |
//! | [`control`] | the control thread: the gates, the plan, one job at a time |
//! | `work` | a job on its worker: one clip's copy, or the sweep |
//! | `status` | what the apps see of it: the status, the cards' slots |
//! | [`mailbox`] | everything that wakes the control thread |
//! | `recorder` | the recorder's word on games |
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
//! - **Worker** (`bsp-copy`), one at a time, in background processing mode, and the part threads
//!   of its transfer (`bsp_cloud::transfer`).
//! - **Pipe threads** (`bsp-ipc`) and the reader of the recorder's pipe.
//! - **Clip threads** (`front`): one per stream's open, clip menu and action on a copy, below
//!   normal priority; four Bring backs at once (`places`).

pub mod asked;
pub mod control;
pub mod front;
pub mod mailbox;
pub mod own;
pub mod run;

mod clip;
mod places;
mod recorder;
mod sends;
mod status;
mod work;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_addon::message::status::Space;
use bsp_addon::message::{Links, Status};
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::AfterUpload;
use bsp_cloud::source::StreamState;
use bsp_cloud::target::{Target, TargetError};
use bsp_cloud::{CloudCopy, CloudSettings, TargetId};
use bsp_i18n::{Kept, Text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;

use self::control::Moves;
use crate::view::Draw;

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

/// The place as the control thread runs it (module doc).
pub trait Desk {
    /// What this add-on posts to its control thread: the page's asks, the ends of its own work.
    type Mail: Send + 'static;

    /// What the sweep at the start does.
    const SWEEP: Sweep;

    /// The place stores the CRC64NVME of a whole object.
    const CHECKSUM: bool;

    /// The rules of the plan: the age and the kinds.
    fn rules(&self) -> CloudSettings;

    /// The id the next copies are recorded under.
    fn target_id(&self) -> TargetId;

    /// The place's name in the library and on the cards; `None` before it is set up.
    fn label(&self) -> Option<String>;

    fn after_upload(&self) -> AfterUpload;

    /// Why no clip may go at all, by the place's own state; the first closed gate.
    fn closed(&self) -> Option<WaitReason>;

    /// Why no clip may go now over this PC's connection; asked only while one is due or on its
    /// way.
    fn line_closed(&self) -> Option<WaitReason> {
        None
    }

    /// A gate in this add-on's words.
    fn waits_text(&self, reason: WaitReason) -> Text;

    /// A gate on the card of a clip that waits for it.
    fn badge(&self, reason: WaitReason) -> &'static str {
        reason.badge()
    }

    /// The way to the place for a new copy; why not, in the user's words.
    fn target(&self) -> Result<Arc<dyn Target>, Kept>;

    /// The settings file may have changed: read it again.
    fn reload(&mut self);

    /// One of the add-on's own messages.
    fn on(&mut self, mail: Self::Mail, moves: &mut Moves<Self::Mail>);

    /// Once a round, before anything starts: `in_game` while the game gate is closed. A place
    /// with work of its own on another thread ends here what it started by itself.
    fn round(&mut self, _in_game: bool, _moves: &mut Moves<Self::Mail>) {}

    /// Work of the place's own waits for a time without a game.
    fn is_due(&self) -> bool;

    /// Work of the place's own runs, and no copy starts beside it.
    fn is_busy(&self) -> bool;

    /// No game runs and no copy is on its way: starts the work that [`Self::is_due`].
    fn start_due(&mut self, moves: &mut Moves<Self::Mail>);

    /// When to look at [`Self::is_due`] again without any mail; `None` for never.
    fn next_look(&self) -> Option<TimeSpan> {
        None
    }

    /// A clip's copy ended, well or not.
    fn copy_ended(&mut self, _moves: &mut Moves<Self::Mail>) {}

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

    /// Once a round: what the page shows from now on.
    fn show(&mut self, status: &Status, paused: bool);
}

/// Makes the draw of the settings view, one per open.
pub type Pages = Box<dyn Fn() -> Draw + Send + Sync>;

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
