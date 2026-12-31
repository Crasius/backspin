//! What the copies are called in every sentence about them ([`Words`]), and in what else the kinds of
//! place differ for the loop ([`Kind`]).
//!
//! A sentence that fits every place has a gap for it (`clip.moved_back`: "gone from {place}"). In a
//! language with cases the place stands in one: in German [`Words::place`] follows "von" or "bei"
//! ("von der Netzwerkfreigabe") and [`Words::place_first`] is the subject. A bucket has sentences of
//! its own (`storage.bucket`), because its place reads differently in each of them ("im
//! Cloud-Speicher gelöscht", "aus dem Cloud-Speicher abgespielt").

use bsp_cloud::gate::WaitReason;
use bsp_cloud::source::Ended;
use bsp_i18n::{Kept, Text, kept, t, text};
use bsp_model::time::TimeSpan;

/// What kind of place it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A folder in the network.
    Folder,
    /// A bucket of the user's own.
    Bucket,
    /// A service that signs each address and has a name of its own.
    Service,
}

impl Kind {
    /// How long the library is taken for unchanged without any other reason (our own).
    pub(crate) const fn reads_again(self) -> TimeSpan {
        match self {
            Self::Folder | Self::Service => TimeSpan::from_secs(5 * 60),
            Self::Bucket => TimeSpan::from_secs(15 * 60),
        }
    }

    /// How often what unfinished copies left at the place is swept; `None` for once a run. A bucket
    /// bills the user for it.
    pub(crate) const fn sweeps_again(self) -> Option<TimeSpan> {
        match self {
            Self::Folder | Self::Service => None,
            Self::Bucket => Some(TimeSpan::from_secs(24 * 3600)),
        }
    }

    /// It says when it has room again. A folder does not, so what did not fit in one goes again by itself.
    pub(crate) const fn tells_room(self) -> bool {
        matches!(self, Self::Service)
    }

    /// The clip's picture is made before its video goes there.
    pub(crate) const fn makes_pictures(self) -> bool {
        matches!(self, Self::Bucket)
    }

    /// The card of a clip that waits says what holds it to the figure (`super::wait`).
    pub(crate) const fn tells_waits(self) -> bool {
        matches!(self, Self::Bucket)
    }
}

/// The words of one place (module doc).
#[derive(Clone, Debug)]
pub struct Words {
    kind: Kind,
    /// What a [`Kind::Service`] is called.
    name: String,
}

impl Words {
    pub fn new(kind: Kind, name: impl Into<String>) -> Self {
        Self { kind, name: name.into() }
    }

    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The add-on at the start of a sentence ("The network share add-on").
    pub(crate) fn addon(&self) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.addon"),
            Kind::Bucket => kept!("storage.bucket.addon"),
            Kind::Service => kept!("storage.service.addon", name = &self.name),
        }
    }

    /// The place within a sentence ("the network share").
    pub(crate) fn place(&self) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.place"),
            Kind::Bucket => kept!("storage.bucket.place"),
            Kind::Service => self.name.clone().into(),
        }
    }

    /// The place at the start of a sentence ("The network share").
    pub(crate) fn place_first(&self) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.place_first"),
            Kind::Bucket => kept!("storage.bucket.place_first"),
            Kind::Service => self.name.clone().into(),
        }
    }

    /// Where a copy lies ("on the network share").
    fn at(&self) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.at"),
            Kind::Bucket => kept!("storage.bucket.at"),
            Kind::Service => kept!("storage.service.at", name = &self.name),
        }
    }

    /// The menu's entry that sends a clip to the place of this label ("Move to NAS").
    pub(crate) fn send(&self, place: &str) -> String {
        match self.kind {
            Kind::Folder => t!("storage.folder.send", place),
            Kind::Bucket => t!("storage.bucket.send", place),
            Kind::Service => t!("storage.service.send", place),
        }
    }

    /// The menu's entry that stops a clip on its way ("Stop copy").
    pub(crate) fn stop(&self) -> &'static str {
        match self.kind {
            Kind::Folder => t!("storage.folder.stop"),
            Kind::Bucket | Kind::Service => t!("storage.stop_upload"),
        }
    }

    /// A clip on its way to the place of this label, on its card ("Copying to NAS").
    pub(crate) fn going(&self, place: &str) -> String {
        let place = named(place);
        match self.kind {
            Kind::Folder => t!("storage.folder.going", place),
            Kind::Bucket => t!("storage.bucket.going", place),
            Kind::Service => t!("storage.service.going", place),
        }
    }

    /// A clip that went to the place of this label, on its card ("Moved to NAS").
    pub(crate) fn went(&self, place: &str) -> String {
        let place = named(place);
        match self.kind {
            Kind::Folder => t!("storage.folder.went", place),
            Kind::Bucket => t!("storage.bucket.went", place),
            Kind::Service => t!("storage.service.went", place),
        }
    }

    /// A clip that waits for its turn, on its card.
    pub(crate) fn queued(place: &str) -> String {
        t!("card.queued", name = named(place))
    }

    /// The menu's entry that deletes the copy.
    pub(crate) fn delete(&self) -> String {
        match self.kind {
            Kind::Bucket => t!("storage.bucket.delete").to_owned(),
            Kind::Folder | Kind::Service => t!("clip.delete", at = self.at()),
        }
    }

    /// Why nothing there can be deleted.
    pub(crate) fn no_delete(&self) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.no_delete"),
            Kind::Bucket => kept!("storage.bucket.no_delete"),
            Kind::Service => kept!("storage.service.no_delete", name = &self.name),
        }
    }

    pub(crate) fn nothing_deleted(&self) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.nothing_deleted"),
            Kind::Folder | Kind::Service => kept!("clip.nothing_deleted", why = self.no_delete()),
        }
    }

    pub(crate) fn not_deleted(&self, error: Kept) -> Kept {
        kept!("clip.not_deleted", place = self.place_first(), error)
    }

    pub(crate) fn deleted(&self) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.deleted"),
            Kind::Folder | Kind::Service => kept!("clip.deleted", at = self.at()),
        }
    }

    /// What lies where the copy was is another file.
    pub(crate) fn other_there(&self) -> Kept {
        kept!("clip.other_there", at = self.at())
    }

    /// A file beside the deleted video stays, for nobody can tell whose it is.
    pub(crate) fn rest_unknown(&self) -> Kept {
        kept!("clip.rest_unknown", at = self.at())
    }

    /// The place did not delete a file beside the deleted video; whether the copy can be deleted again.
    pub(crate) fn rest_left(&self, error: Kept, is_again: bool) -> Kept {
        if is_again {
            return kept!("clip.rest_again", at = self.at(), error);
        }
        kept!("clip.rest_left", at = self.at(), error)
    }

    pub(crate) fn deleted_still_named(&self, error: String) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.deleted_still_named", error),
            Kind::Folder | Kind::Service => {
                kept!("clip.deleted_still_named", at = self.at(), error)
            }
        }
    }

    pub(crate) fn no_copy(&self) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.no_copy"),
            Kind::Folder | Kind::Service => kept!("clip.no_copy", at = self.at()),
        }
    }

    /// Why a clip does not play from the place.
    pub(crate) fn no_copy_to_play(&self) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.no_copy"),
            Kind::Folder | Kind::Service => kept!("stream.no_copy", at = self.at()),
        }
    }

    pub(crate) fn not_checked(&self) -> String {
        match self.kind {
            Kind::Bucket => t!("storage.bucket.not_checked").to_owned(),
            Kind::Folder | Kind::Service => t!("clip.not_checked", at = self.at()),
        }
    }

    pub(crate) fn moved_back(&self) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.moved_back"),
            Kind::Folder | Kind::Service => kept!("clip.moved_back", place = self.place()),
        }
    }

    pub(crate) fn moved_back_still_named(&self, error: String) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.moved_back_still_named", error),
            Kind::Folder | Kind::Service => {
                kept!("clip.moved_back_still_named", place = self.place(), error)
            }
        }
    }

    pub(crate) fn back_copy_stays(&self, why: Kept) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.back_copy_stays", why),
            Kind::Folder | Kind::Service => kept!("clip.back_copy_stays", at = self.at(), why),
        }
    }

    /// Why the copy stays: nothing there may be deleted.
    pub(crate) fn stays_no_delete(&self) -> Text {
        match self.kind {
            Kind::Bucket => text!("storage.bucket.stays_no_delete"),
            Kind::Folder | Kind::Service => text!("stays.no_delete"),
        }
    }

    /// Why the copy stays: the place did not delete it.
    pub(crate) fn stays_refused(&self, error: Kept) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.stays_refused", error),
            Kind::Folder | Kind::Service => kept!("stays.refused", place = self.place(), error),
        }
    }

    pub(crate) fn video_left(&self) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.video_left"),
            Kind::Folder | Kind::Service => kept!("clip.video_left", place = self.place()),
        }
    }

    pub(crate) fn no_answer(&self, error: Kept) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.no_answer", error),
            Kind::Folder | Kind::Service => {
                kept!("stream.no_answer", place = self.place_first(), error)
            }
        }
    }

    pub(crate) fn no_journal(&self, error: String) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.no_journal", error),
            Kind::Folder | Kind::Service => kept!("work.no_journal", error),
        }
    }

    /// Why a stream of a copy ended, for the app.
    pub(crate) fn ended(&self, why: Ended) -> Kept {
        if self.kind != Kind::Service {
            return why.sentence().into();
        }
        let name = &self.name;
        match why {
            Ended::Lost => kept!("storage.service.lost", name),
            Ended::Replaced => kept!("storage.service.replaced", name),
            Ended::Gone => kept!("storage.service.gone", name),
            Ended::Refused => kept!("storage.service.refused", name),
            Ended::Unusable => kept!("storage.service.unusable", name),
            Ended::CacheFailed => kept!("storage.service.cache_failed"),
        }
    }

    /// Why no clip goes at all, as the loop's gate names it.
    pub(crate) fn waits(&self, reason: WaitReason) -> Kept {
        match (self.kind, reason) {
            (Kind::Folder, WaitReason::NoTarget) => kept!("storage.folder.waits_no_place"),
            (Kind::Folder, WaitReason::KeysMissing) => kept!("storage.folder.waits_no_password"),
            (Kind::Folder, WaitReason::NotTested) => kept!("storage.folder.waits_not_tested"),
            (Kind::Folder, WaitReason::Paused) => kept!("storage.folder.waits_paused"),
            (Kind::Folder | Kind::Service, WaitReason::NoRecorder) => kept!("storage.no_recorder"),
            (_, reason) => reason.message().into(),
        }
    }

    /// Why nothing is reached: the user set no place up any more.
    pub(crate) fn no_place(&self) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.gone"),
            Kind::Bucket => kept!("storage.bucket.no_place"),
            Kind::Service => kept!("storage.no_place"),
        }
    }

    /// Why a copy is not reached: it is not at the place that is set up now.
    pub(crate) fn another_place(&self) -> Kept {
        let name = &self.name;
        match self.kind {
            Kind::Service => kept!("storage.service.other_account", name),
            Kind::Bucket | Kind::Folder => kept!("storage.another_place", name),
        }
    }

    /// Why nothing is reached: the secret of the place of this label is not there.
    pub(crate) fn no_secret(&self, label: &str) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.no_password"),
            Kind::Bucket => kept!("storage.bucket.no_keys", name = label),
            Kind::Service => kept!("storage.no_secret"),
        }
    }

    /// Why nothing is reached: it cannot be used as the user set it up.
    pub(crate) fn unusable(&self, label: &str, error: Kept) -> Kept {
        match self.kind {
            Kind::Bucket => kept!("storage.bucket.unusable", name = label, error),
            Kind::Folder | Kind::Service => error,
        }
    }

    /// Why nothing is reached: Windows did not give the secret.
    pub(crate) fn not_returned(&self, label: &str, error: String) -> Kept {
        match self.kind {
            Kind::Folder => kept!("storage.folder.not_returned", error),
            Kind::Bucket | Kind::Service => {
                kept!("storage.bucket.not_returned", name = label, error)
            }
        }
    }
}

/// `place`, or what a place without a name is called on a card.
fn named(place: &str) -> &str {
    if place.is_empty() { t!("storage.bucket.no_name") } else { place }
}
