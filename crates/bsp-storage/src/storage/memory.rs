//! What the host keeps about an add-on's storage, beside what the add-on says each time: the last
//! test of the place, the speed of the line, and a pause. It lies in `storage.json` of the data
//! folder the copies' journals lie in ([`crate::copies::Files`]).
//!
//! A test holds for the place it was made at ([`fingerprint`]): with another bucket, folder or
//! account the next clip waits for a new one.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::path::PathBuf;

use backspin_contract::encode;
use backspin_contract::storage::{self as said, Hours, Line, Rules, Storage, Target};
use bsp_cloud::settings::{
    AfterUpload, AgeUnit, HandSet, LineMeasurement, NetworkLimits, TargetCheck, TimeWindow,
    UploadAge, UploadKinds, Weekdays,
};
use bsp_cloud::{CloudSettings, TargetId};
use bsp_i18n::{Kept, text};
use bsp_model::addon::AddonId;
use bsp_model::units::Bitrate;
use bsp_store::AppPaths;
use bsp_store::json_file::{load_json, save_json};
use ring::digest;
use serde::{Deserialize, Serialize};

/// What is kept (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct File {
    /// The fingerprint of the place `check` was made at.
    place: String,
    check: Option<TargetCheck>,
    measured: Option<LineMeasurement>,
    is_paused: bool,
    /// Places whose copies are recorded under another id than theirs ([`Before::name`]), by theirs.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    names: BTreeMap<String, TargetId>,
}

/// What was known of a place before the storages were add-ons of the host.
#[derive(Default)]
pub struct Before {
    /// The id its copies are recorded under.
    pub name: Option<TargetId>,
    pub check: Option<TargetCheck>,
    pub measured: Option<LineMeasurement>,
}

impl Before {
    /// Writes it down for `target`, the place of the add-on `addon`.
    pub fn keep(self, paths: &AppPaths, addon: &AddonId, target: &Target) -> io::Result<()> {
        let name = self.name.map(|name| (target_id(target).as_str().to_owned(), name));
        let own = File {
            place: fingerprint(target),
            check: self.check,
            measured: self.measured,
            is_paused: false,
            names: name.into_iter().collect(),
        };
        save_json(&file_of(paths, addon), &own)
    }
}

fn file_of(paths: &AppPaths, addon: &AddonId) -> PathBuf {
    paths.addon_dir(addon).join("storage.json")
}

/// The file and what stands in it (module doc).
pub(super) struct Memory {
    path: PathBuf,
    own: File,
}

impl Memory {
    pub(super) fn load(paths: &AppPaths, addon: &AddonId, target: &Target) -> Self {
        let path = file_of(paths, addon);
        let loaded = load_json::<File>(&path);
        if let Some(note) = &loaded.note {
            tracing::warn!("What was known of the storage {addon} starts over: {note:?}");
        }
        let mut own = loaded.value;
        if own.place != fingerprint(target) {
            own.check = None;
        }
        Self { path, own }
    }

    pub(super) fn check(&self) -> Option<TargetCheck> {
        self.own.check
    }

    pub(super) fn is_paused(&self) -> bool {
        self.own.is_paused
    }

    /// Changes something and writes it down.
    fn keep(&mut self, change: impl FnOnce(&mut File)) {
        let before = self.own.clone();
        change(&mut self.own);
        if self.own != before
            && let Err(error) = save_json(&self.path, &self.own)
        {
            tracing::error!("What was found out about a storage was not kept: {error}");
        }
    }
}

/// A place by its own fields, never by a secret; the secrets are only named in it.
pub(super) fn fingerprint(target: &Target) -> String {
    let digest = digest::digest(&digest::SHA256, &encode(target));
    let mut text = String::new();
    for byte in digest.as_ref().iter().take(8) {
        let _infallible = write!(text, "{byte:02x}");
    }
    text
}

/// The id the copies at `target` are recorded under. A folder has one name whatever it is, as its
/// first add-on wrote it: a NAS that got another address keeps its copies.
pub(super) fn target_id(target: &Target) -> TargetId {
    let id = match target {
        Target::S3(own) => {
            let place = (&own.endpoint, &own.bucket, &own.folder);
            let digest = digest::digest(&digest::SHA256, &encode(&place));
            let hex = digest.as_ref().iter().take(8).map(|byte| format!("{byte:02x}"));
            format!("s3-{}", hex.collect::<String>())
        }
        Target::Folder(_) => "share".to_owned(),
        Target::Signed(own) => own.account.clone(),
    };
    // An add-on that says no account yet, or one that is no id, has no copies.
    TargetId::new(&id).or_else(|| TargetId::new("none")).expect("`none` is an id")
}

/// What stands at the moment: what the add-on said, and what is known of it.
pub(super) struct Standing {
    pub(super) said: Storage,
    pub(super) memory: Memory,
    /// Whether every secret the place needs is there.
    pub(super) has_secrets: bool,
}

impl Standing {
    pub(super) fn new(said: Storage, memory: Memory) -> Self {
        Self { said, memory, has_secrets: false }
    }

    /// The add-on says something new; whether the place is another one.
    pub(super) fn declare(&mut self, said: Storage) -> bool {
        let is_moved = fingerprint(&said.target) != fingerprint(&self.said.target);
        self.said = said;
        if is_moved {
            self.memory.keep(|own| own.check = None);
        }
        is_moved
    }

    /// The place passed its test.
    pub(super) fn passed(&mut self, check: TargetCheck) {
        let place = fingerprint(&self.said.target);
        self.memory.keep(|own| (own.place, own.check) = (place, Some(check)));
    }

    pub(super) fn measured(&mut self, found: LineMeasurement) {
        self.memory.keep(|own| own.measured = Some(found));
    }

    pub(super) fn pause(&mut self, is_paused: bool) {
        self.memory.keep(|own| own.is_paused = is_paused);
    }

    pub(super) fn target_id(&self) -> TargetId {
        let id = target_id(&self.said.target);
        self.memory.own.names.get(id.as_str()).cloned().unwrap_or(id)
    }

    /// Whether the user said where the place is.
    pub(super) fn is_set_up(&self) -> bool {
        match &self.said.target {
            Target::S3(own) => !own.endpoint.is_empty() && !own.bucket.is_empty(),
            Target::Folder(own) => !own.path.is_empty(),
            Target::Signed(own) => !own.account.is_empty(),
        }
    }

    /// The place's name while a clip can go there.
    pub(super) fn open(&self) -> Option<String> {
        let is_open = self.is_set_up()
            && self.has_secrets
            && self.said.closed.is_none()
            && self.memory.check().is_some();
        is_open.then(|| self.said.name.clone())
    }

    pub(super) fn after_upload(&self) -> AfterUpload {
        if self.said.rules.frees_space { AfterUpload::Remove } else { AfterUpload::Keep }
    }

    /// The user's limits on the line as the gates read them, with what the test found.
    pub(super) fn limits(&self) -> NetworkLimits {
        let line = self.said.line.clone().unwrap_or_default();
        let (low, high) = Line::SPEED;
        let rate =
            |bps: u64| Bitrate::from_bps(u32::try_from(bps.clamp(low, high)).unwrap_or(u32::MAX));
        let mut limits = NetworkLimits {
            rate_limit: line.most.map(rate),
            line: line.speed.map(rate),
            metered: line.metered,
            hours: line.hours.iter().filter_map(window).take(Line::HOURS).collect(),
            measured: self.memory.own.measured,
            by_hand: HandSet { rate_limit: line.most.is_some() },
            ..NetworkLimits::default()
        };
        limits.quiet_line = limits.busy_level();
        limits
    }

    /// Why nothing is reached at the moment.
    pub(super) fn why_not(&self) -> Option<Kept> {
        if !self.is_set_up() {
            return Some(text!("storage.no_place").into());
        }
        (!self.has_secrets).then(|| text!("storage.no_secret").into())
    }
}

/// Hours as the gates read them; none without a day.
fn window(own: &Hours) -> Option<TimeWindow> {
    let days: Vec<u8> = (0..7).filter(|day| own.days.has(*day)).collect();
    let last = 24 * 60 - 1;
    let (start, end) = (own.from.min(last), own.to.min(last));
    (!days.is_empty()).then(|| TimeWindow { days: Weekdays::of(&days), start, end })
}

/// The rules as the plan reads them (`bsp_cloud::plan`).
pub(super) fn rules(own: &Rules) -> CloudSettings {
    let unit = match own.after.unit {
        said::AgeUnit::Days => AgeUnit::Days,
        said::AgeUnit::Weeks => AgeUnit::Weeks,
        said::AgeUnit::Months => AgeUnit::Months,
    };
    CloudSettings {
        upload_after: UploadAge { count: own.after.count.min(own.after.unit.most()), unit },
        kinds: UploadKinds {
            auto_clips: own.auto_clips,
            manual_clips: own.own_clips,
            recordings: own.recordings,
        },
        ..CloudSettings::default()
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::storage::{Age, Days, Folder, S3, Signed};

    use super::*;

    /// The gates and the plan hold what the user set to the bit and the minute.
    #[test]
    fn the_line_and_the_rules_are_the_users_own() {
        let hours = vec![
            Hours { days: Days::WEEKDAYS, from: 22 * 60 + 30, to: 7 * 60 },
            Hours { days: Days::of([]), from: 60, to: 120 },
            Hours { days: Days::WEEKENDS, from: 0, to: 0 },
        ];
        let line = Line { most: Some(12_340_000), speed: Some(9), hours, ..Line::default() };
        let said = Storage { line: Some(line), ..Storage::new("NAS", Folder::default()) };
        let memory = Memory { path: PathBuf::new(), own: File::default() };
        let limits = Standing::new(said, memory).limits();
        assert_eq!(limits.rate_limit, Some(Bitrate::from_bps(12_340_000)));
        assert_eq!(limits.line, Some(Bitrate::from_mbps(1)), "no line is slower");
        let own = [
            TimeWindow { days: Weekdays::WORKDAYS, start: 22 * 60 + 30, end: 7 * 60 },
            TimeWindow { days: Weekdays::of(&[5, 6]), start: 0, end: 0 },
        ];
        assert_eq!(limits.hours, own);
        let after = Age { count: 2, unit: said::AgeUnit::Weeks };
        let plan = rules(&Rules { after, ..Rules::default() });
        assert_eq!(plan.upload_after, UploadAge { count: 2, unit: AgeUnit::Weeks });
    }

    /// What a sidecar says stays true: another password or another way to write the address is the
    /// same place, another bucket is another one.
    #[test]
    fn a_copy_is_known_by_its_place_alone() {
        let bucket = S3 {
            endpoint: "https://s3.example.com".into(),
            bucket: "clips".into(),
            key: "key".into(),
            ..S3::default()
        };
        let id = target_id(&bucket.clone().into());
        assert_eq!(id, target_id(&S3 { key: "other".into(), ..bucket.clone() }.into()));
        assert_ne!(id, target_id(&S3 { bucket: "films".into(), ..bucket }.into()));
        assert_eq!(target_id(&Folder::default().into()).as_str(), "share");
        let signed = Signed { account: "not an id!".into() };
        assert_eq!(target_id(&signed.into()).as_str(), "none");
    }
}
