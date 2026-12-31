//! What the host keeps about an add-on's storage, beside what the add-on says each time: the last
//! test of the place, the speed of the line, and a pause. It lies in `storage.json` of the data
//! folder the copies' journals lie in ([`crate::copies::Files`]).
//!
//! A test holds for the place it was made at ([`fingerprint`]): with another bucket, folder or
//! account the next clip waits for a new one.
//!
//! **A bucket keeps the id its first copies were recorded under** ([`Memory::name`]), whichever
//! folder in it the user picks later: the folder is where new clips go, and a copy is read by its
//! whole name, so the clips of the folder before play and come back as ever.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::path::PathBuf;

use backspin_contract::encode;
use backspin_contract::storage::{self as said, Hours, Line, Rules, Storage, Target};
use bsp_cloud::gate::WaitReason;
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

use super::place::words_of;

/// What is kept (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct File {
    /// The fingerprint of the place `check` was made at.
    place: String,
    check: Option<TargetCheck>,
    measured: Option<LineMeasurement>,
    is_paused: bool,
    /// The ids the copies in the user's buckets are recorded under, by [`bucket_key`].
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
        let name = bucket_key(target).zip(self.name);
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
        let mut memory = Self { path, own };
        memory.name(target);
        memory
    }

    /// Writes down what the copies in a bucket are recorded under, once (module doc).
    fn name(&mut self, target: &Target) {
        let Some(key) = bucket_key(target).filter(|key| !self.own.names.contains_key(key)) else {
            return;
        };
        let first = target_id(target);
        self.keep(|own| {
            // One that was kept by the bucket and its folder together.
            let name = own.names.remove(first.as_str()).unwrap_or(first);
            own.names.insert(key, name);
        });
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
    short_digest(target)
}

fn short_digest(own: &impl Serialize) -> String {
    let digest = digest::digest(&digest::SHA256, &encode(own));
    let mut text = String::new();
    for byte in digest.as_ref().iter().take(8) {
        let _infallible = write!(text, "{byte:02x}");
    }
    text
}

/// What a bucket is known by, whatever folder in it the clips go to; none for another place.
fn bucket_key(target: &Target) -> Option<String> {
    let Target::S3(own) = target else { return None };
    Some(format!("bucket-{}", short_digest(&(&own.endpoint, &own.bucket))))
}

/// The id the copies at `target` are recorded under, for a bucket when it is first used
/// ([`Memory::name`]). A folder has one name whatever it is, as its first add-on wrote it: a NAS
/// that got another address keeps its copies.
fn target_id(target: &Target) -> TargetId {
    let id = match target {
        Target::S3(own) => {
            format!("s3-{}", short_digest(&(&own.endpoint, &own.bucket, &own.folder)))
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
        let before = self.place();
        self.said = said;
        let is_moved = self.place() != before;
        if is_moved {
            self.memory.keep(|own| own.check = None);
            self.memory.name(&self.said.target);
        }
        is_moved
    }

    /// The place as it is set up now ([`fingerprint`]).
    pub(super) fn place(&self) -> String {
        fingerprint(&self.said.target)
    }

    /// The place passed its test.
    pub(super) fn passed(&mut self, check: TargetCheck) {
        let place = self.place();
        self.memory.keep(|own| (own.place, own.check) = (place, Some(check)));
    }

    pub(super) fn measured(&mut self, found: LineMeasurement) {
        self.memory.keep(|own| own.measured = Some(found));
    }

    pub(super) fn pause(&mut self, is_paused: bool) {
        self.memory.keep(|own| own.is_paused = is_paused);
    }

    pub(super) fn target_id(&self) -> TargetId {
        let name = bucket_key(&self.said.target).and_then(|key| self.memory.own.names.get(&key));
        name.cloned().unwrap_or_else(|| target_id(&self.said.target))
    }

    /// Whether the user said where the place is.
    pub(super) fn is_set_up(&self) -> bool {
        match &self.said.target {
            Target::S3(own) => !own.endpoint.is_empty() && !own.bucket.is_empty(),
            Target::Folder(own) => !own.path.is_empty(),
            Target::Signed(own) => !own.account.is_empty(),
        }
    }

    /// The first thing that is missing before a clip can go there.
    pub(super) fn missing(&self) -> Option<WaitReason> {
        match () {
            () if self.said.closed.is_some() => Some(WaitReason::ModuleOff),
            () if !self.is_set_up() => Some(WaitReason::NoTarget),
            () if !self.has_secrets => Some(WaitReason::KeysMissing),
            () => self.is_untested().then_some(WaitReason::NotTested),
        }
    }

    /// Its test did not pass yet. A place that signs its addresses needs none: whether the user is
    /// signed in is all there is to find out, and the add-on says it.
    pub(super) fn is_untested(&self) -> bool {
        !self.is_signed() && self.memory.check().is_none()
    }

    /// Whether the test is to run by itself: before the first clip goes there, and once more for a bucket that
    /// an earlier build tested, which did not look for the faster way to prove an upload. Clips go there
    /// meanwhile.
    pub(super) fn is_test_due(&self) -> bool {
        let is_old = |check: TargetCheck| !check.knows_proof;
        let is_bucket = matches!(self.said.target, Target::S3(_));
        self.is_untested() || (is_bucket && self.memory.check().is_some_and(is_old))
    }

    /// Whether files can be deleted there; `None` before the test found out. A service that signs
    /// addresses deletes too.
    pub(super) fn can_delete(&self) -> Option<bool> {
        self.is_signed().then_some(true).or_else(|| Some(self.memory.check()?.can_delete))
    }

    pub(super) fn is_signed(&self) -> bool {
        matches!(self.said.target, Target::Signed(_))
    }

    /// The place's name once the user can move clips there: it is set up, and the add-on has it open.
    pub(super) fn label(&self) -> Option<String> {
        let is_ready = self.is_set_up() && self.said.closed.is_none();
        is_ready.then(|| self.said.name.clone())
    }

    /// The place's name while a clip can go there.
    pub(super) fn open(&self) -> Option<String> {
        self.missing().is_none().then(|| self.said.name.clone())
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
            hours: line.hours.iter().copied().filter_map(window).take(Line::HOURS).collect(),
            measured: self.memory.own.measured,
            by_hand: HandSet { rate_limit: line.most.is_some() },
            ..NetworkLimits::default()
        };
        limits.quiet_line = limits.busy_level();
        limits
    }

    /// Why no clip can go there at the moment ([`Self::missing`]).
    pub(super) fn takes_none(&self) -> Option<Kept> {
        match self.missing()? {
            WaitReason::ModuleOff => self.said.closed.clone().map(Into::into),
            WaitReason::NotTested => Some(text!("storage.testing").into()),
            _ => self.why_not(),
        }
    }

    /// Why nothing is reached at the moment.
    pub(super) fn why_not(&self) -> Option<Kept> {
        let words = words_of(&self.said);
        if let Some(away) = self.said.away.clone() {
            return Some(away.into());
        }
        if !self.is_set_up() {
            return Some(words.no_place());
        }
        (!self.has_secrets).then(|| words.no_secret(&self.said.name))
    }
}

/// Hours as the gates read them; none without a day.
fn window(own: Hours) -> Option<TimeWindow> {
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
    use bsp_cloud::target::Proof;
    use bsp_model::time::WallTime;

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

    #[test]
    fn the_s3_module_gate_names_what_is_missing_first() {
        let set_up = S3 { endpoint: "https://e".into(), bucket: "b".into(), ..S3::default() };
        let gate = |closed: bool, target: &S3, has_secrets: bool, is_tested: bool| {
            let mut said = Storage::new("Private Cloud", target.clone());
            said.closed = closed.then(|| "Off".to_owned());
            let own = File {
                check: is_tested.then_some(TargetCheck {
                    at: WallTime::from_unix_millis(1),
                    can_delete: true,
                    stores_crc64nvme: false,
                    proof: Proof::Ahead,
                    knows_proof: true,
                }),
                ..File::default()
            };
            let memory = Memory { path: PathBuf::new(), own };
            Standing { has_secrets, ..Standing::new(said, memory) }.missing()
        };
        assert_eq!(gate(false, &set_up, true, true), None);
        assert_eq!(gate(true, &S3::default(), false, false), Some(WaitReason::ModuleOff));
        assert_eq!(gate(false, &S3::default(), false, false), Some(WaitReason::NoTarget));
        assert_eq!(gate(false, &set_up, false, false), Some(WaitReason::KeysMissing));
        assert_eq!(gate(false, &set_up, true, false), Some(WaitReason::NotTested));
    }

    /// Regression (uploads to a bucket that 0.7.3 had tested stayed slow until the user tested it again):
    /// what that test wrote down lets clips go and asks for a new one.
    #[test]
    fn a_bucket_an_earlier_build_tested_is_tested_once_more_while_clips_go_there() {
        let old = r#"{"at": 1, "can_delete": true, "stores_crc64nvme": true, "proof": "ahead"}"#;
        let old: TargetCheck = serde_json::from_str(old).unwrap();
        let bucket = S3 { endpoint: "https://e".into(), bucket: "b".into(), ..S3::default() };
        let folder = Folder { path: r"\\nas\clips".into(), ..Folder::default() };
        let due = |target: Target, check: TargetCheck| {
            let own = File { check: Some(check), ..File::default() };
            let memory = Memory { path: PathBuf::new(), own };
            let standing = Standing::new(Storage::new("Place", target), memory);
            (standing.is_test_due(), standing.is_untested())
        };
        assert_eq!(due(bucket.clone().into(), old), (true, false));
        assert_eq!(due(bucket.into(), TargetCheck { knows_proof: true, ..old }), (false, false));
        assert_eq!(due(folder.into(), old), (false, false), "a folder is read back");
    }

    /// Regression (clips in the folder before could not be played or brought back): another folder of
    /// the bucket is the same place for the clips that lie there, also after a restart and for a
    /// bucket that got its id from the program before the add-on; its test does not count for it.
    #[test]
    fn a_bucket_keeps_its_id_when_the_user_picks_another_folder() {
        let dir = std::env::temp_dir().join(format!("bsp-bucket-id-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let addon = AddonId::cloud_s3();
        let of = |bucket: &str, folder: &str| {
            let (bucket, folder) = (bucket.to_owned(), folder.to_owned());
            Target::from(S3 { endpoint: "https://e".into(), bucket, folder, ..S3::default() })
        };
        let load = |target: &Target| {
            let memory = Memory::load(&paths, &addon, target);
            Standing::new(Storage::new("Bucket", target.clone()), memory)
        };
        let mut standing = load(&of("clips", "backspin"));
        let first = standing.target_id();
        assert_eq!(first, target_id(&of("clips", "backspin")), "what its copies name already");
        let check = TargetCheck {
            at: WallTime::from_unix_millis(1),
            can_delete: true,
            stores_crc64nvme: false,
            proof: Proof::Ahead,
            knows_proof: true,
        };
        standing.passed(check);
        assert!(standing.declare(Storage::new("Bucket", of("clips", "games"))));
        assert_eq!((standing.target_id(), standing.is_untested()), (first.clone(), true));
        assert_eq!(load(&of("clips", "elsewhere")).target_id(), first);
        assert_ne!(load(&of("films", "backspin")).target_id(), first, "another bucket is another");
        assert_eq!(load(&of("clips", "")).target_id(), first);

        let old = Before { name: TargetId::new("main"), ..Before::default() };
        old.keep(&paths, &addon, &of("clips", "backspin")).unwrap();
        assert_eq!(load(&of("clips", "games")).target_id().as_str(), "main");
        // As the first builds with add-ons kept it.
        let id = target_id(&of("clips", "backspin")).as_str().to_owned();
        let names = BTreeMap::from([(id, TargetId::new("main").unwrap())]);
        save_json(&file_of(&paths, &addon), &File { names, ..File::default() }).unwrap();
        assert_eq!(load(&of("clips", "backspin")).target_id().as_str(), "main");
        assert_eq!(load(&of("clips", "games")).target_id().as_str(), "main");
        let _removed = std::fs::remove_dir_all(&dir);
    }

    /// Regression (Move clips called an account without a plan ready): a place the add-on has closed
    /// is none clips can be moved to, whatever lies there.
    #[test]
    fn a_closed_place_is_none_to_move_clips_to() {
        let label = |account: &str, closed: Option<&str>| {
            let mut said = Storage::new("Cloud", Signed { account: account.to_owned() });
            said.closed = closed.map(str::to_owned);
            Standing::new(said, Memory { path: PathBuf::new(), own: File::default() }).label()
        };
        assert_eq!(label("ada", None).as_deref(), Some("Cloud"));
        assert_eq!(label("ada", Some("Choose a plan to upload.")), None);
        assert_eq!(label("", None), None);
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
