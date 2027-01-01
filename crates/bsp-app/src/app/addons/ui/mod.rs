//! The storages in the app's own surfaces:
//!
//! - [`HostCopies`]: the library's [`ui_library::Copies`]: what runs on a clip, whether a clip only
//!   on a copy can be reached, and the entries a storage offers, in the library's plain words. An
//!   upload or a Bring back that runs at once is an entry for the selection
//!   (`ui_library::Offer::for_selection`; `bsp_ipc::storage::message::action`, A selection). While
//!   a job of the app's runs on the clip (Bring back, say), the menu leads with the app's own entry
//!   that stops it ([`STOP`], "Stop bringing back"), sent to the storage as `Cancel`. A storage's
//!   own upload is stopped by the storage's own entry
//!   (`bsp_ipc::storage::message::action::STOP_UPLOAD`).
//! - [`bringing_back`]: a Bring back that runs on a clip, on its card and in the Viewer's line
//!   (with its progress): "Bringing back 42 %" and the bar from the frame the user picked it, as
//!   the trim's fetch shows its own (`super::trim`). It goes with the job; what the job did is the
//!   toast's sentence and the clip the library reads again.
//! - `places`: the storages as the places Storage's "Where clips go" lists, and its picks.
//! - `storage`: what the clips use on a storage's targets; `move_card` shows it at the top of the
//!   storage's page, or the move of its clips with the clips on their way (`move_pictures`);
//!   `move_window` is where a move starts, `move_list` has the clips there is something to say of, and
//!   `move_rows` the rows of the card and the first window.
//! - [`copy_line`]: the Viewer's line of what the open clip's copies do, in the card's words.

pub mod move_card;
pub mod move_list;
pub mod move_pictures;
mod move_rows;
pub mod move_window;
pub mod places;
pub mod storage;

use super::stream::open::Streamed;
use bsp_i18n::{Text, t, text};
use ui_editor::{Buffered, CopyLine, Fare, RemoteStream};

use bsp_ipc::storage::message::action::{
    Action, BRING_BACK, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_ipc::storage::message::slot::{Phase, Tone};
use bsp_media::held::HeldState;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use bsp_store::packages::Missing;
use ui_library::{Live, Offer, Upload};
use ui_theme::theme::icons;

use super::Addons;
use super::deletes::Deletes;
use super::transfers::Transfers;
use super::trim::Trims;
use crate::app::nav::Page;

/// What the shell keeps for its storage surfaces between frames.
#[derive(Default)]
pub struct Kept {
    /// What the clips use on each storage's targets, built when the library changed (`storage`).
    pub storage: storage::Figures,
    /// The library's deletes that wait for a storage to delete the clip's copy first.
    pub deletes: Deletes,
    /// The uploads and downloads the user asked for.
    pub transfers: Transfers,
    /// The jobs the user stopped ([`STOP`]): their end is what they asked for, said as information
    /// and never as an error.
    pub stopped: Vec<u64>,
    /// The picked place whose page opens once the host knows it, while the page the user picked it
    /// on stands (`places`).
    pub opens: Option<(AddonId, Page)>,
    /// The add-ons that were on and not installed as the app started (`places`).
    pub missing: Vec<Missing>,
}

/// What a lost stream says when its add-on gave no reason (it stopped or did not answer).
pub const LOST: Text = text!("copies.lost");

/// The editor's handle on a copy's stream (`ui_editor::RemoteStream`).
pub struct Streaming(Option<Streamed>);

impl Streaming {
    pub fn new(stream: Streamed) -> Self {
        Self(Some(stream))
    }
}

impl RemoteStream for Streaming {
    fn fare(&self) -> Fare {
        match self.0.as_ref().map(Streamed::state) {
            Some(HeldState::Ready) => Fare::Ready,
            Some(HeldState::Buffering) => Fare::Buffering,
            // The add-on's own sentence (the storage refused, cannot be reached, the clip
            // is gone there); ours only when it went without a word.
            Some(HeldState::Lost) | None => Fare::Lost(
                self.0
                    .as_ref()
                    .and_then(Streamed::why_lost)
                    .map_or_else(|| LOST.into(), bsp_i18n::Kept::from),
            ),
        }
    }

    fn buffered(&self) -> Option<Buffered> {
        let (version, spans) = self.0.as_ref()?.held()?;
        Some(Buffered { version, spans })
    }

    fn close(mut self: Box<Self>) {
        if let Some(stream) = self.0.take() {
            stream.close();
        }
    }
}

/// The library's view of the add-ons (module doc).
pub struct HostCopies<'a> {
    pub addons: &'a Addons,
    /// The app's trims of clips on a copy: what one does before its upload is the card's badge.
    pub trims: &'a Trims,
    pub deletes: &'a Deletes,
}

impl ui_library::Copies for HostCopies<'_> {
    fn live(&self, clip: ClipId) -> Option<Live> {
        let own = self.deletes.live(clip).or_else(|| self.trims.live(self.addons, clip));
        own.or_else(|| live_on(self.addons, &clip.to_string()))
    }

    fn unreachable(&self, entry: &ClipEntry) -> Option<String> {
        self.addons.serves(entry).err().map(|why| why.said())
    }

    fn offers(&self, clip: ClipId) -> Vec<Offer> {
        let clip = clip.to_string();
        let stop = self.addons.job_on(&clip).map(|(addon, job, action)| Offer {
            addon,
            action: STOP.to_owned(),
            label: stop_label(&action).to_owned(),
            job: Some(job),
            ..Offer::default()
        });
        let offers = self.addons.offers(&clip).into_iter();
        let offers = offers.map(|(addon, action)| offer_of(addon, action));
        stop.into_iter().chain(offers).collect()
    }

    fn answered(&self, addon: &str, clip: ClipId) -> bool {
        self.addons.answered(addon, &clip.to_string())
    }

    fn storages(&self) -> Vec<ui_library::Storage> {
        let is_on = |own: &&super::Storage| own.standing == super::Standing::On;
        let storage = |own: &super::Storage| ui_library::Storage {
            id: own.id.to_string(),
            addon: own.addon.clone(),
            name: own.title.clone(),
        };
        self.addons.storages().iter().filter(is_on).map(storage).collect()
    }
}

/// What runs on `clip` in the library's words: a Bring back of the app's first
/// ([`bringing_back`]), else what its storage reports ([`live_of`]).
fn live_on(addons: &Addons, clip: &str) -> Option<Live> {
    bringing_back(addons, clip).or_else(|| addons.live(clip).map(live_of))
}

/// The Bring back that runs on `clip` (module doc): a pill with how far the download is, once
/// the add-on says, and the bar.
pub fn bringing_back(addons: &Addons, clip: &str) -> Option<Live> {
    let (addon, job) = addons.job_of(clip).filter(|(_, job)| job.action == BRING_BACK)?;
    let progress = job.progress.map(|progress| (progress.done, progress.total));
    let work = (icons::ARROW_DOWN, t!("copies.back_short"), t!("copies.back_long"));
    Some(job_live(addon, progress, work))
}

/// A job of the app's as a pill with `icon` that says `short`, and `long` where there is room.
pub(super) fn job_live(
    addon: String,
    progress: Option<(u64, u64)>,
    (icon, short, long): (icons::Icon, &str, &str),
) -> Live {
    // Queued is the phase whose pill reads the badge (`ui_library::logic::upload::pill`).
    let upload = Some(Upload::Queued);
    let mut live = Live { addon, upload, progress, icon: Some(icon), ..Live::default() };
    let part = live.fraction().map(ui_library::logic::upload::percent);
    let said = |words: &str, joint: &str| match &part {
        Some(part) => format!("{words}{joint}{part}"),
        None => words.to_owned(),
    };
    live.badge = Some(said(short, " "));
    live.words = Some(said(long, ": "));
    live
}

/// What runs on a clip in the library's words: the slot's phase as the upload, its line as the
/// add-on's words (a plain slot's badge before its line).
pub fn live_of(on: super::OnClip) -> Live {
    let super::OnClip { addon, slot, done_at } = on;
    let line = slot.line.as_ref();
    let is_warning = line.is_some_and(|line| matches!(line.tone, Tone::Warning | Tone::Bad));
    let upload = slot.phase.map(|phase| match phase {
        Phase::Queued => Upload::Queued,
        Phase::Going => Upload::Going,
        Phase::Waiting => Upload::Waiting,
        Phase::Failed => Upload::Failed,
        Phase::Done => Upload::Done,
    });
    let words = match upload {
        Some(_) => line.map(|line| line.text.clone()),
        None => slot.badge.clone().or_else(|| line.map(|line| line.text.clone())),
    };
    let badge = slot.badge.clone().filter(|_| upload.is_some());
    Live {
        addon,
        upload,
        words,
        badge,
        progress: slot.progress.map(|progress| (progress.done, progress.total)),
        rate: slot.rate,
        is_warning,
        done_at,
        icon: None,
    }
}

/// The Viewer's copy line for `entry` (module doc), at the frame's time: what the card shows,
/// with the same words. The "Uploaded" moment asks for the frame that ends it.
pub fn copy_line(
    ctx: &egui::Context,
    addons: &Addons,
    entry: &ClipEntry,
    is_here: bool,
) -> Option<CopyLine> {
    use ui_library::logic::upload::{self, Shown};
    let now = ctx.input(|input| input.time);
    let clip = entry.id.to_string();
    let live = live_on(addons, &clip);
    if let Some(left) = live.as_ref().and_then(|live| live.moment_left(now)) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.0)));
    }
    let place = bsp_model::clip::ClipPlace::of(is_here, &entry.sidecar.copies);
    let place = place.as_ref().and_then(ui_library::logic::place::mark);
    let (shown, said) = upload::shown(live.as_ref(), place, now);
    Some(match shown? {
        Shown::Quiet => CopyLine {
            icon: icons::CLOUD,
            words: None,
            long: None,
            said: said.unwrap_or_default(),
            is_warning: false,
            retry: false,
        },
        Shown::Pill { upload, words } => {
            let failed = upload == Some(Upload::Failed);
            // A wait reads whole in the header where it fits: why and what ends it.
            let held = matches!(upload, Some(Upload::Waiting | Upload::Queued));
            let icon = live.as_ref().and_then(|live| live.icon);
            let long = live.filter(|live| held && live.badge.is_some()).and_then(|live| live.words);
            CopyLine {
                icon: icon.unwrap_or_else(|| ui_library::upload_icon(upload)),
                words: Some(words),
                long,
                said: said.unwrap_or_default(),
                is_warning: failed || upload.is_none(),
                retry: failed,
            }
        }
    })
}

/// The action of the host's own entry that stops the app's job on a clip (module doc); it never
/// goes to an add-on as an action (`Addons::stop_job`). It is about the job that ran as the menu
/// opened, and stops no other.
pub const STOP: &str = "bsp-app.stop-job";

/// The Stop entry's words for a job running `action`: the verb of what it stops.
fn stop_label(action: &str) -> &'static str {
    match action {
        BRING_BACK => t!("copies.stop_back"),
        FETCH_VIDEO => t!("copies.stop_fetch"),
        UPLOAD_NOW => t!("copies.stop_upload"),
        REMOVE_FROM_PC => t!("copies.stop_remove"),
        DELETE_REMOTE => t!("copies.stop_delete"),
        _ => t!("copies.stop"),
    }
}

/// A storage's entry in the library's words (module doc).
fn offer_of(addon: String, action: Action) -> Offer {
    let for_selection = action.acts_on_selection();
    let Action { id, label, disabled } = action;
    Offer { addon, action: id, label, disabled, for_selection, job: None }
}
