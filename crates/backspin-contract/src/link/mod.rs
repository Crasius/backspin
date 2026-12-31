//! What the app and the host say to each other over their pipe.
//!
//! The app never touches an add-on: it names a view it wants shown and gets its content, now and
//! whenever it changes. Clips go by their id; the host has the library and fills them in.
//!
//! **The recorder** is on the same pipe. It hears the games itself (their logs, their local
//! interfaces), so nothing is lost when the host is late, and asks the game's add-on what it
//! heard means ([`ToHost::Heard`]). Whatever the add-on said in that step and its answer come back as
//! one message ([`FromHost::Step`]). What an add-on wants recorded is an order with a name of its own
//! ([`FromHost::Order`]); every later word about it names it, and nothing toggles.
//!
//! **What the pipe learned later.** The contract's number is the add-ons'; it stays when only the
//! two ends of this pipe learn a word. Such a word has a number of its own ([`SPEAKS`]): a client
//! says how far it speaks, and the host tells one that lags, as an author's older tool, the same in
//! the words it knows.

mod updates;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clip::{ClipId, Span};
use crate::message::{GameRun, ViewId};
use crate::moving::{MoveAsk, MovePage, MoveState};
use crate::op::{Fault, Op, RecorderOp};
use crate::package::{Opening, Package, Permission, Rests, Wish};
use crate::place::WallFilter;
use crate::view::Value;
use crate::{Blob, is_default};

pub use updates::{Looks, NewVersion, Step, UPDATES, Updates};

/// How far this Backspin speaks on the pipe (module doc).
pub const SPEAKS: u32 = UPDATES;
/// Whoever speaks so far knows [`FromHost::Stand`].
pub const STAND: u32 = 1;
/// Whoever speaks so far knows [`FromHost::WantsMore`].
pub const WANTS_MORE: u32 = 2;
/// Whoever speaks so far knows [`FromHost::Moves`] and [`ToHost::Move`].
pub const MOVES: u32 = 3;

/// Who caused a [`ToHost::Act`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    /// The user did it. A click stands behind what the add-on does then.
    User,
    /// The user came to the view ([`On::Arrive`](crate::view::On::Arrive)). What they opened may open
    /// something else as a click may, but they did nothing in it yet.
    Arrival,
    /// The page by itself: the pointer came over something, a drag goes on. The user decided nothing,
    /// and no click stands behind what the add-on does then.
    Page,
}

/// The interface a game's add-on provides for [`ToHost::Heard`]: its method [`GAME_ASK`] takes an
/// encoded `bsp_integration::GameAsk` and gives an encoded `GameAnswer`, at once. The host calls it
/// at the add-on that is on and whose package brings the game, before everything else that waits for it.
pub const GAME_INTERFACE: &str = "backspin.game/1";
pub const GAME_ASK: &str = "ask";

/// What a view is about, with clips as ids ([`crate::place::Subject`] is the same with the clips themselves).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum About {
    #[default]
    None,
    /// Only whether it is there now, about this ([`crate::place::Subject::Whether`]).
    Whether(Box<Self>),
    Game(String),
    Clip(ClipId),
    Clips(Vec<ClipId>),
    /// What the wall shows, by the add-on's own key.
    Shown(String),
    /// The wall as the app told of it last ([`ToHost::Wall`]). A change of it is the same subject,
    /// so a view of it goes on.
    Wall,
    /// A game with all its clips.
    Library(String),
    Frames {
        clip: ClipId,
        from: Span,
        step_us: u32,
        count: u32,
        /// Which place of the app it is for: each has one view of its own for the frame it is at.
        surface: u8,
        /// An encoded [`crate::layer::Drawn`]: how, and how large.
        drawn: Blob,
    },
    Own(Blob),
}

impl About {
    /// What it is about, where only whether it is there is asked too.
    pub fn itself(&self) -> &Self {
        if let Self::Whether(about) = self { about.itself() } else { self }
    }
}

/// What the wall shows ([`crate::place::Wall`]), as the app tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShownWall {
    /// Its [`WallFilter::shown`] is the key of `shown_by` alone.
    pub filter: WallFilter,
    /// The add-on whose own list narrows the wall.
    pub shown_by: Option<String>,
    /// Its clips in its order.
    pub clips: Vec<ClipId>,
    pub all: u32,
}

/// Something of an add-on as the user read it, for whoever carries out a pick of it later: a line
/// of a menu that was open meanwhile, a button in a bar, an entry of the tray. It names all that was
/// read, so either exactly that is still there or nothing is done.
///
/// The package says where it stands: a contribution has one place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Whose {
    pub addon: String,
    /// The package it is of ([`AddonState::stamp`]); zero for a tool that does not know.
    #[serde(skip_serializing_if = "is_default")]
    pub stamp: u64,
    /// Its contribution, or the action of a storage.
    pub contribution: String,
    /// What it is about; clips are those it was offered for.
    pub about: About,
    /// The work it is about, for one that stops that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<u64>,
}

/// What the user let an add-on do beyond the version before, and to which package they said yes: to
/// the one [`FromHost::WantsMore`] named, and to no other that lies there by then.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    pub addon: String,
    pub version: String,
    pub sum: String,
    pub permissions: Vec<Permission>,
    pub opens: Vec<Opening>,
}

/// Who opened the pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Who {
    App,
    Recorder,
    /// `backspin dev` and tests.
    Tool,
}

/// From the app (or a tool) to the host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToHost {
    /// First, once.
    Hello {
        who: Who,
        contract: u32,
        /// How far the client speaks ([`SPEAKS`]).
        #[serde(default)]
        speaks: u32,
    },
    Show {
        view: ViewId,
        addon: String,
        contribution: String,
        about: About,
    },
    Hide(ViewId),
    Act {
        view: ViewId,
        revision: u64,
        action: u32,
        value: Value,
        cause: Cause,
    },
    /// The user picked something that runs. Where it is gone by now, or another one, nothing runs
    /// and whoever sent this hears so.
    Run(Whose),
    /// The answer to a [`FromHost::Ask`].
    Answer {
        ask: u64,
        result: Result<Blob, Fault>,
    },
    /// How far the work of a [`FromHost::Ask`] is.
    Progress {
        ask: u64,
        data: Blob,
    },
    /// These clips changed; an empty list means anything may have.
    ClipsChanged(Vec<ClipId>),
    /// What the wall shows by now, for whoever is asked about it ([`About::Wall`]). It comes when
    /// it changed and somebody is asked.
    Wall(Box<ShownWall>),
    Switch {
        addon: String,
        is_on: bool,
    },
    /// The user takes a permission back, or gives it again.
    Allow {
        addon: String,
        permission: crate::package::Permission,
        is_allowed: bool,
    },
    /// The user does not want to see a piece of the add-on, or does again: a contribution by its id,
    /// or its look (`:look`). It stands nowhere then.
    HidePiece {
        addon: String,
        piece: String,
        is_hidden: bool,
    },
    /// The user put the add-ons in this order, by their ids. Those it does not name come after them.
    OrderAddons(Vec<String>),
    /// Changed values of the add-on's settings, as an encoded map from key to value; a null takes
    /// one back. They are for all or for a game.
    SaveSettings {
        addon: String,
        game: Option<String>,
        values: Blob,
    },
    /// The secrets the user typed, by their names; an empty one removes it. What belongs together,
    /// as both halves of a key, comes together: the add-on hears of it once.
    SetSecrets {
        addon: String,
        values: Vec<(String, String)>,
    },
    CancelJob(u64),
    /// What the user asks of the move of clips between storages.
    Move(MoveAsk),
    /// Puts a package into the user's add-ons: a folder, or a `.bspaddon` file of ours.
    Install {
        path: String,
        /// The user's yes to a [`FromHost::WantsMore`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agreed: Option<Agreed>,
    },
    /// The user looks for newer versions of our add-ons. Answered with [`FromHost::Updates`].
    LookForUpdates,
    /// The user wants the newest version of this add-on of ours, in the place of the one that is
    /// here or as the first. How far it is says [`FromHost::Updates`]; it is installed as one from a
    /// disk is ([`ToHost::Install`]).
    Update {
        addon: String,
    },
    /// Takes the update of an add-on out: the version that came with Backspin counts again.
    GoBack {
        addon: String,
    },
    /// Takes an add-on out; what it knows about clips stays.
    Remove {
        addon: String,
    },
    /// Loads an add-on again from its folder: `backspin dev` built it anew, or the user starts
    /// one again that stopped or is paused.
    Reload {
        addon: String,
    },
    /// The user's language, `en`.
    Language(String),
    /// A new day began where the user is.
    Day,
    /// From the recorder, whenever it changes: every game that runs, the one in front first; one the
    /// user only switched away from stays in it. A game that was closed stays with its
    /// [`GameRun::ended`] set until its last clips are told of ([`ToHost::Saved`]) or have failed. So
    /// a run is over, and its clips are written, when it leaves the list.
    Running(Vec<GameRun>),
    /// From the recorder: something a source of `game` brought, for the add-on that reads it (an
    /// encoded `bsp_integration::GameAsk`). Answered with [`FromHost::Step`].
    Heard {
        ask: u64,
        game: String,
        data: Blob,
    },
    /// From the recorder: it wrote a clip or a recording. `video` is its path then; the user may
    /// have given the clip another name since, and the name to another clip. Answered with
    /// [`FromHost::Took`]; one that hears of no answer says it again to the next host.
    Saved {
        clip: ClipId,
        video: String,
    },
    /// From the recorder: the recording of this order runs.
    Began(String),
    /// From the recorder: this order is done, or its recording ended by itself.
    Ended {
        order: String,
        result: Result<Blob, Fault>,
    },
}

/// From the host to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromHost {
    Welcome {
        contract: u32,
        addons: Vec<AddonState>,
    },
    /// The add-ons as they are now, the whole list: some came or went, or are said in another
    /// language.
    Addons(Vec<AddonState>),
    /// How these add-ons stand now, each whole but for its package, which holds the id alone and is
    /// as the last list had it ([`AddonState::stands`]). The others are as they were.
    Stand(Vec<AddonState>),
    /// What a view shows: an encoded [`crate::place::Content`], in order and never put together.
    /// An empty one means: as before, with this revision for its actions.
    Shown {
        view: ViewId,
        revision: u64,
        content: Blob,
    },
    /// The add-on is done with something the user did in this view ([`ToHost::Act`]), whether it
    /// shows it anew or not. What goes on, as a drag does, is told no faster.
    Done(ViewId),
    /// The add-on behind a view stopped; its last content may stay until it is back.
    Resting(ViewId),
    /// Something only the app can do for an add-on: ask the user, open a page or a sheet, tell.
    Ask {
        ask: u64,
        addon: String,
        op: Op,
    },
    /// May clips leave this PC? Asked once for an add-on and a destination. An answer without a
    /// fault is a yes, which holds until the destination or the secret in it changes; a no is
    /// [`crate::op::FaultKind::Declined`].
    AskToSend {
        ask: u64,
        addon: String,
        clips: Vec<ClipId>,
        bytes: u64,
        to: String,
        /// Whether it heard the user's sound or saw their keys by now, and so may send some of
        /// that; to be allowed to is not yet to know.
        #[serde(default)]
        knows_user: bool,
    },
    /// Draws what add-ons show over the clip into `file`, as the app's own exports have it: a video
    /// of the clip is made outside the app. The answer is an encoded `bool`, whether anything is
    /// drawn; only then the file is there, and it is the host's.
    Draw {
        ask: u64,
        clip: ClipId,
        file: String,
    },
    CancelAsk(u64),
    /// These clips were changed, made or deleted for an add-on; an empty list means any may have.
    /// The app reads them again.
    ClipsChanged(Vec<ClipId>),
    /// An add-on kept a picture anew under this name, or dropped it
    /// ([`crate::view::Picture::Kept`]). The view that names it stays as it is, so nothing else
    /// says so.
    PictureKept {
        addon: String,
        name: String,
    },
    Jobs(Vec<JobState>),
    /// How the move of clips stands, whenever that changes and right after the welcome; none while there
    /// is no move.
    Moves(Option<Box<MoveState>>),
    /// The clips a window asked for with [`MoveAsk::Tell`].
    MovePage(MovePage),
    /// Something the user started in an add-on did not work.
    Failed {
        addon: String,
        what: String,
        text: String,
        /// Everything that led to it, for `backspin dev`; empty when there is no more to say.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        detail: String,
    },
    /// A package that was to be installed ([`ToHost::Install`]) would be on and wants to do this too,
    /// beyond what the one before may. Nothing was changed; it is installed when the same comes again
    /// with a yes to these ([`Agreed`]).
    WantsMore {
        path: String,
        addon: String,
        name: String,
        version: String,
        /// What tells this package from every other one of its version.
        sum: String,
        wishes: Vec<Wish>,
        /// What Backspin would open for its games.
        opens: Vec<Opening>,
    },
    /// What there is of our add-ons beyond what is here, whole and whenever something of it
    /// changes, from the first [`ToHost::LookForUpdates`] on.
    Updates(Updates),
    /// A line an add-on wrote, for `backspin dev`.
    Log {
        addon: String,
        level: crate::message::Level,
        text: String,
    },
    /// To the recorder: what one step of an add-on said, in its order, and its answer when the step
    /// was a [`ToHost::Heard`]. It is applied as one. Every question gets exactly one; when nobody
    /// answers, it says nothing but the fault.
    Step {
        addon: String,
        ops: Vec<RecorderOp>,
        answer: Option<Answered>,
    },
    /// To the recorder: save a clip, or record until the [`FromHost::Release`] of this order. The
    /// recorder answers with [`ToHost::Ended`], a recording that runs with [`ToHost::Began`] first.
    Order {
        order: String,
        addon: String,
        op: RecorderOp,
    },
    /// To the recorder: nobody wants this order any more. It ends the recording of exactly this
    /// order and no other.
    Release(String),
    /// To the recorder: this add-on stopped, and nothing it said holds any more.
    Silent(String),
    /// To the recorder: everybody who listens has heard of this clip ([`ToHost::Saved`]) and is done
    /// with that, or there is no such clip any more.
    Took(ClipId),
    /// To the recorder: what the add-on called `from` says about its entry of the tray menu that the
    /// user picked ([`ToHost::Run`]), while no window is open to show it.
    Say {
        from: String,
        text: String,
        /// Something did not work.
        is_warning: bool,
    },
}

/// The answer to a [`ToHost::Heard`]: an encoded `bsp_integration::GameAnswer`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answered {
    pub ask: u64,
    pub result: Result<Blob, Fault>,
}

/// An add-on as the user knows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddonState {
    pub package: Package,
    /// What tells this package from every other one of its id that was here before or comes after.
    #[serde(skip_serializing_if = "is_default")]
    pub stamp: u64,
    /// Its folder.
    pub folder: String,
    pub is_on: bool,
    pub condition: Condition,
    /// What it lacks of other add-ons, while it is on and rests for that. Its condition is
    /// [`Condition::Cannot`] then and says the same in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rests: Option<Rests>,
    /// The permissions the user took back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<Permission>,
    /// The pieces the user does not want to see ([`ToHost::HidePiece`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// Its settings now, an encoded map from key to value.
    pub settings: Blob,
    /// What the user set for a game alone, by game, each an encoded map as well.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<String, Blob>,
    /// The secrets that are set, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// Where the addresses in its settings and secrets lead that the user entered.
    #[serde(skip_serializing_if = "crate::is_default")]
    pub entered: crate::package::Entered,
    /// The memory it holds right now; zero while it rests.
    #[serde(skip_serializing_if = "is_default")]
    pub memory: u64,
    /// The processor time it used since the host started.
    #[serde(skip_serializing_if = "is_default")]
    pub cpu_ms: u64,
    /// Whether it is ours: it came with Backspin or carries our signature.
    #[serde(skip_serializing_if = "is_default")]
    pub is_ours: bool,
    /// Whether it is ours and here because the user loaded it ([`ToHost::Update`]): nothing of it
    /// came with Backspin, so it can be uninstalled.
    #[serde(skip_serializing_if = "is_default")]
    pub is_loaded: bool,
    /// The version that came with Backspin, while this is an update of it ([`ToHost::GoBack`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub came_with: Option<String>,
    /// While it is a storage with a place: the name clips know their copies there by, and the app
    /// the pipe it plays them from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage: Option<String>,
}

impl AddonState {
    /// How it stands by now, as [`FromHost::Stand`] says it.
    pub fn stands(&mut self, now: Self) {
        let package = std::mem::take(&mut self.package);
        *self = Self { package, ..now };
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Condition {
    /// Nobody needs it at the moment.
    #[default]
    Resting,
    Working,
    /// It stopped by itself, and why; it is started again when it is needed.
    Stopped(String),
    /// It stopped too often and waits for the user.
    Paused(String),
    /// It cannot run: another add-on is missing, or it was built for another Backspin.
    Cannot(String),
}

/// Work of an add-on the user can watch.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobState {
    pub id: u64,
    pub addon: String,
    pub title: String,
    /// How far, 0 to 1.
    pub part: Option<f32>,
    pub text: String,
}
