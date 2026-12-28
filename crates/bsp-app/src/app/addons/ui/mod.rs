//! The add-ons in the app's own surfaces:
//!
//! - [`HostCopies`]: the library's [`ui_library::Copies`] from the host: what runs on a clip,
//!   whether a clip only on a copy can be reached, and the entries an add-on offers, in the
//!   library's plain words. An entry that opens a sheet opens it over the app (`sheet`); one
//!   that copies text puts it on the clipboard (`super::super::actions`); an upload or a Bring
//!   back that runs at once is an entry for the selection (`ui_library::Offer::for_selection`;
//!   `bsp_addon::message::action`, A selection); one that opens the
//!   add-on's own window is shown disabled with its reason, since this build hosts no add-on
//!   window. While a job of the app's runs on the clip (Bring back, say), the menu leads with
//!   the host's own entry that stops it ([`STOP`], "Stop bringing back"), sent to the add-on as
//!   `Cancel`. An add-on's own upload is stopped by the add-on's own entry
//!   (`bsp_addon::message::action::STOP_UPLOAD`).
//! - [`bringing_back`]: a Bring back that runs on a clip, on its card and in the Viewer's line
//!   (with its progress): "Bringing back 42 %" and the bar from the frame the user picked it, as
//!   the trim's fetch shows its own (`super::trim`). It goes with the job; what the job did is the
//!   toast's sentence and the clip the library reads again.
//! - A link that is being made for a clip (`bsp_addon::message::action::SHARE_LINK`) names the step
//!   it is at, each with an icon, a percent and a piece of the bar of its own: "Re-encoding 42 %",
//!   "Uploading 42 %", "Creating link" ([`linking`]). A clip that has a link carries the link mark
//!   for good ([`ui_library::Copies::link`]).
//! - The entries of a link stand at the top of the menu, so they must not come in late and move
//!   what is under the pointer, and a click never waits: until the add-on answered for the clip,
//!   the app's own entries stand in their places ([`awaited`]) and run at once. The add-on then
//!   shares in the quality of its settings, and a job it cannot do ends with its reason.
//! - `list`: the settings' Add-ons page, `details` what it shows of the add-on the user opened, and
//!   `uninstall` its question and what a yes does.
//! - `page`: an add-on's page in the settings, hosted in the section's place.
//! - `places`: the storage add-ons as the places Storage's "Where clips go" lists, and its picks.
//! - `storage`: what the clips use on a storage add-on's targets, at the top of its page.
//! - `sheet`: an add-on's sheet in a modal of the app's over the library or the Viewer.
//! - [`copy_line`]: the Viewer's line of what the open clip's copies do, in the card's words.

mod details;
pub mod list;
pub mod page;
pub mod places;
pub mod sheet;
mod standing;
pub mod storage;
pub mod uninstall;

use std::collections::HashMap;

use super::stream::PipeState;
use super::stream::open::Streamed;
use bsp_i18n::{Text, language, t, text};
use bsp_model::time::TimeSpan;
use ui_editor::{Buffered, CopyLine, Fare, FeedKill, RemoteStream};
use ui_widgets::controls::filmstrip::feed::{Fighter, Kill};

use bsp_addon::manifest::{PagePlace, ViewKind};
use bsp_addon::message::Doing;
use bsp_addon::message::action::{
    Action, BRING_BACK, COPY_LINK, Choice, DELETE_REMOTE, Does, FETCH_VIDEO, REMOVE_FROM_PC,
    SHARE_LINK, STOP_SHARING, UPLOAD_NOW, is_about_a_link,
};
use bsp_addon::message::slot::{Phase, Tone};
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use ui_library::{Answer, Confirm, Live, Offer, SharedClip, Upload, Variant};
use ui_theme::theme::icons;

use super::Addons;
use super::deletes::Deletes;
use super::trim::Trims;

/// What the shell keeps for its add-on surfaces between frames.
#[derive(Default)]
pub struct Kept {
    /// The settings' revision the add-ons last followed.
    pub follow: Option<u64>,
    /// The add-on page whose view is open (`page`).
    pub page: Option<page::Held>,
    /// The question before an add-on is uninstalled, while it stands (`uninstall`).
    pub uninstalling: Option<uninstall::Asking>,
    /// The add-on sheet that is open over the app (`sheet`).
    pub sheet: Option<sheet::Held>,
    /// What the clips use on each add-on target, built when the library changed (`storage`).
    pub storage: storage::Figures,
    /// The library's deletes that wait for an add-on to delete the clip's copy first.
    pub deletes: Deletes,
    /// The jobs the user stopped ([`STOP`]): their end is what they asked for, said as information
    /// and never as an error.
    pub stopped: Vec<u64>,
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
            Some(PipeState::Ready) => Fare::Ready,
            Some(PipeState::Buffering) => Fare::Buffering,
            // The add-on's own sentence (the storage refused, cannot be reached, the clip
            // is gone there); ours only when it went without a word.
            Some(PipeState::Lost) | None => Fare::Lost(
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

/// Why an entry that opens an add-on's own window is disabled (module doc).
const NO_WINDOWS: Text = text!("copies.no_windows");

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
        let stop = self.addons.job_on(&clip).map(|(addon, _, action)| Offer {
            addon,
            action: STOP.to_owned(),
            label: stop_label(&action).to_owned(),
            is_sharing: action == SHARE_LINK,
            ..Offer::default()
        });
        let is_making = stop.as_ref().is_some_and(|stop| stop.is_sharing);
        let awaited = self.addons.sharing(&clip).filter(|_| !is_making).map(awaited);
        let offers = self.addons.offers(&clip).into_iter();
        let offers = offers.map(|(addon, action)| offer_of(addon, action));
        stop.into_iter().chain(awaited.into_iter().flatten()).chain(offers).collect()
    }

    fn link(&self, clip: ClipId) -> Option<SharedClip> {
        shared(self.addons, &clip.to_string())
    }

    fn answered(&self, addon: &str, clip: ClipId) -> bool {
        self.addons.answered(addon, &clip.to_string())
    }

    fn groups(&self) -> HashMap<ClipId, ui_library::Group> {
        self.addons.groups()
    }

    fn history(&self) -> Vec<ui_library::Played> {
        self.addons.history()
    }

    fn groups_key(&self) -> u64 {
        self.addons.groups_key()
    }
}

/// The public link of `clip`, in the library's words.
fn shared(addons: &Addons, clip: &str) -> Option<SharedClip> {
    addons.link_on(clip).map(|is_blocked| SharedClip { is_blocked })
}

/// The app's own entries about a link (module doc) in the menu of a clip its add-on
/// `(id, can_share, has_link)` has not answered for.
fn awaited((addon, can_share, has_link): (String, bool, bool)) -> Vec<Offer> {
    let entry = |action: &str, label: &str| Offer {
        addon: addon.clone(),
        action: action.to_owned(),
        label: label.to_owned(),
        is_sharing: true,
        ..Offer::default()
    };
    if !has_link {
        return vec![entry(SHARE_LINK, t!("copies.share"))];
    }
    let copy = can_share.then(|| entry(COPY_LINK, t!("copies.copy_link")));
    copy.into_iter().chain([entry(STOP_SHARING, t!("copies.stop_sharing"))]).collect()
}

/// What runs on `clip` in the library's words: a Bring back of the app's first
/// ([`bringing_back`]), then a link that is being made ([`linking`]), else what its add-on reports
/// ([`live_of`]).
fn live_on(addons: &Addons, clip: &str) -> Option<Live> {
    let reported = || addons.live(clip).map(live_of);
    bringing_back(addons, clip).or_else(|| linking(addons, clip, reported())).or_else(reported)
}

/// The Bring back that runs on `clip` (module doc): a pill with how far the download is, once
/// the add-on says, and the bar.
pub fn bringing_back(addons: &Addons, clip: &str) -> Option<Live> {
    let (addon, job) = addons.job_of(clip).filter(|(_, job)| job.action == BRING_BACK)?;
    let progress = job.progress.map(|progress| (progress.done, progress.total));
    let work = (icons::ARROW_DOWN, t!("copies.back_short"), t!("copies.back_long"));
    Some(job_live(addon, progress, work))
}

/// The link that is being made for `clip` (module doc), with what its add-on has `reported` of the
/// clip: the clip's own upload is the add-on's to run, so its progress is the step's, and an
/// upload that is held or failed says so itself.
fn linking(addons: &Addons, clip: &str, reported: Option<Live>) -> Option<Live> {
    let (addon, job) = addons.job_of(clip).filter(|(_, job)| job.action == SHARE_LINK)?;
    let of_job = job.progress.map(|progress| (progress.done, progress.total));
    let Some(step) = job.step else {
        let work = (icons::LINK_SIMPLE, t!("copies.link_short"), t!("copies.link_long"));
        return Some(job_live(addon, of_job, work));
    };
    let mut progress = of_job;
    if step.does == Doing::Uploading
        && let Some(live) = reported
    {
        match live.upload {
            Some(Upload::Queued | Upload::Waiting | Upload::Failed) => return Some(live),
            Some(Upload::Going) => progress = live.progress,
            Some(Upload::Done) | None => {}
        }
    }
    let (at, of) = (usize::from(step.at), usize::from(step.of));
    let (icon, short, long) = match step.does {
        Doing::Downloading => {
            (icons::ARROW_DOWN, t!("share.download"), t!("share.download_long", at, of))
        }
        Doing::Preparing => {
            (icons::FILM_STRIP, t!("share.prepare"), t!("share.prepare_long", at, of))
        }
        Doing::Encoding => (icons::FILM_STRIP, t!("share.encode"), t!("share.encode_long", at, of)),
        Doing::Uploading => (icons::ARROW_UP, t!("share.upload"), t!("share.upload_long", at, of)),
        Doing::Linking => (icons::LINK_SIMPLE, t!("share.link"), t!("share.link_long", at, of)),
    };
    let live = job_live(addon, progress, (icon, short, &long));
    Some(Live { step: Some((step.at, step.of)), ..live })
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
        portrait: slot.portrait.map(|portrait| (portrait.file, portrait.words)),
        icon: None,
        step: None,
    }
}

/// The kills behind `clip`'s markers for the Viewer's strip, with the pictures that are on the disk
/// by now. A kill that names nobody in the add-on's list is left out.
pub fn feed(ctx: &egui::Context, addons: &Addons, clip: ClipId) -> Vec<FeedKill> {
    let Some(feed) = addons.feed(&clip.to_string()) else { return Vec::new() };
    let someone = |place: &u8| {
        let person = feed.people.get(usize::from(*place))?;
        let picture = person.file.is_file().then(|| ui_library::portrait(ctx, &person.file));
        Some(Fighter { picture: picture.flatten(), name: person.words.clone() })
    };
    let kill = |told: &bsp_addon::message::slot::FeedKill| {
        let killer = match &told.killer {
            Some(place) => Some(someone(place)?),
            None => None,
        };
        let assists = told.assists.iter().filter_map(someone).collect();
        let kill = Kill { killer, victim: someone(&told.victim)?, assists };
        let (at, run) = (TimeSpan::from_hns(told.at), usize::from(told.run));
        Some(FeedKill { kind: told.marker.clone(), at, run, kill })
    };
    feed.kills.iter().filter_map(kill).collect()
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
    let shared = shared(addons, &clip);
    let words = shared.as_ref().map(|shared| shared.words().to_owned());
    let of_link = shared.as_ref().map(|shared| shared.sentence().to_owned());
    let said = [said, of_link].into_iter().flatten().collect::<Vec<_>>().join(". ");
    Some(match shown.or_else(|| shared.as_ref().map(|_| Shown::Quiet))? {
        Shown::Quiet => CopyLine {
            icon: if shared.is_some() { icons::LINK_SIMPLE } else { icons::CLOUD },
            words,
            long: None,
            said,
            is_warning: shared.is_some_and(|shared| shared.is_blocked),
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
                said,
                is_warning: failed || upload.is_none(),
                retry: failed,
            }
        }
    })
}

/// The action of the host's own entry that stops the app's job on a clip (module doc); it never
/// goes to an add-on as an action (`Addons::stop_job`).
pub const STOP: &str = "bsp-app.stop-job";

/// The Stop entry's words for a job running `action`: the verb of what it stops.
fn stop_label(action: &str) -> &'static str {
    match action {
        BRING_BACK => t!("copies.stop_back"),
        FETCH_VIDEO => t!("copies.stop_fetch"),
        UPLOAD_NOW => t!("copies.stop_upload"),
        REMOVE_FROM_PC => t!("copies.stop_remove"),
        DELETE_REMOTE => t!("copies.stop_delete"),
        SHARE_LINK => t!("copies.stop_link"),
        _ => t!("copies.stop"),
    }
}

/// An add-on's entry in the library's words (module doc).
fn offer_of(addon: String, action: Action) -> Offer {
    let (for_selection, is_sharing) = (action.acts_on_selection(), is_about_a_link(&action.id));
    let (mut variants, mut below) = (Vec::new(), None);
    let (disabled, confirm) = match action.does {
        Does::Picks { choices, note } => {
            let variant = |choice: Choice| Variant {
                id: choice.id,
                label: choice.label,
                detail: choice.detail.unwrap_or_default(),
                is_default: choice.suggested,
            };
            variants = choices.into_iter().map(variant).collect();
            below = note;
            (action.disabled, None)
        }
        Does::Confirms { title, text, choices } => {
            let answers = choices
                .into_iter()
                .map(|choice| Answer {
                    id: choice.id,
                    label: choice.label,
                    destructive: choice.destructive,
                })
                .collect();
            (action.disabled, Some(Confirm { title, text, answers }))
        }
        Does::Runs | Does::OpensSheet { .. } | Does::CopiesText { .. } => (action.disabled, None),
        Does::OpensOwnWindow => {
            (action.disabled.or_else(|| Some(NO_WINDOWS.get().to_owned())), None)
        }
    };
    Offer {
        addon,
        action: action.id,
        label: action.label,
        disabled,
        confirm,
        variants,
        note: below,
        for_selection,
        is_sharing,
    }
}

/// The icon of the set that the page at `at` of the host's list names in its manifest
/// (`bsp_addon::manifest::ViewKind::Page`), if the set holds it.
pub fn page_icon(addons: &Addons, at: usize) -> Option<icons::Icon> {
    let manifest = addons.listed().get(at)?.manifest.as_ref().ok()?;
    manifest.views.iter().find_map(|view| match &view.kind {
        ViewKind::Page { icon, place: PagePlace::Settings, .. } => icons::Icon::named(icon),
        _ => None,
    })
}

/// The pages the add-ons that run bring into the settings: each one's place in the host's list,
/// its view's id and its title.
pub fn settings_pages(addons: &Addons) -> Vec<(usize, String, String)> {
    addons
        .listed()
        .iter()
        .enumerate()
        .filter(|(_, found)| found.id().is_some_and(|id| addons.link(id).is_some()))
        .filter_map(|(at, found)| {
            let manifest = found.manifest.as_ref().ok()?;
            manifest.views.iter().find_map(|view| match &view.kind {
                ViewKind::Page { place: PagePlace::Settings, .. } => {
                    let title = manifest.title_in(&view.id, language().tag)?;
                    Some((at, view.id.clone(), title.to_owned()))
                }
                _ => None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use bsp_addon::message::action::{Action, Choice, Does};

    use super::{NO_WINDOWS, offer_of};

    fn action(does: Does) -> Action {
        Action { id: "x".to_owned(), label: "Do it".to_owned(), icon: None, disabled: None, does }
    }

    #[test]
    fn an_entry_reads_in_the_librarys_words_and_only_an_own_window_rests() {
        let runs = offer_of("cloud-s3".to_owned(), action(Does::Runs));
        assert_eq!((runs.disabled, runs.confirm), (None, None));
        let asks = action(Does::Confirms {
            title: "Sure?".to_owned(),
            text: "It goes for good.".to_owned(),
            choices: vec![Choice {
                id: "yes".to_owned(),
                label: "Delete".to_owned(),
                destructive: true,
                suggested: false,
                detail: None,
            }],
        });
        let asks = offer_of("cloud-s3".to_owned(), asks);
        let confirm = asks.confirm.unwrap();
        assert_eq!((confirm.title.as_str(), confirm.answers[0].destructive), ("Sure?", true));
        let window = offer_of("cloud-s3".to_owned(), action(Does::OpensOwnWindow));
        assert_eq!(window.disabled.as_deref(), Some(NO_WINDOWS.get()));
        let sheet = offer_of("share".to_owned(), action(Does::OpensSheet { view: "u".into() }));
        assert_eq!((sheet.disabled, sheet.confirm), (None, None));
        let text = Does::CopiesText { text: "https://example.invalid".to_owned(), sentence: None };
        assert_eq!(offer_of("share".to_owned(), action(text)).disabled, None);
    }
}
