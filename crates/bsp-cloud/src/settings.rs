//! The add-on `cloud-s3`'s own settings (`docs/architecture.md`, Cloud,
//! Credentials and settings): which clips upload and when, the targets, the network limits and
//! the cache of clips read from the bucket. They live in the add-on's own settings file
//! ([`crate::files`]), never in the base's: the base stores only the add-on's switch
//! (`bsp_model::addon`), which the recorder reads to start the uploader beside it.
//!
//! **Defaults.** Every field has a default, so a file without a field reads as before. With the
//! add-on's switch off the add-on connects nowhere, whatever this file holds; the
//! targets' keys stay in the Credential Manager.
//!
//! **No keys here.** A target holds where it is, never how to sign in: the keys live in Windows'
//! Credential Manager under `Backspin/cloud/<target id>`.
//!
//! **Ranges** ([`CloudSettings::normalized`], our own numbers): the upload age 1 to 3650 days,
//! 520 weeks or 120 months; the rate limit and the line's speed 1 Mbit/s to 4000 Mbit/s or
//! none; the cache 512 MiB to 512 GiB; at most
//! [`MAX_TIME_WINDOWS`] time windows. A target whose id is not one [`TargetId::new`] takes
//! leaves, and of two targets with one id the first stays.
//!
//! **A target's id** ([`TargetId`]) names its entry here, each sidecar copy of it (the copy's
//! `target`) and its credential, so renaming a target keeps all three together.
//!
//! **Measured or set by hand** ([`NetworkLimits`]). The uploader measures the line
//! ([`LineMeasurement`]; `docs/architecture.md`, Cloud, Measuring the line), on as many connections
//! as the uploads use (one connection carried 121 Mbit/s on a line ten times as fast). The
//! measurement is what the bucket took, so still a floor of the line's speed:
//! - **The rate limit** is the user's alone; a limit not set by hand ([`HandSet`]) is none,
//!   and `normalized` clears one an earlier version derived.
//! - **Busy**: uploads go only while at least 80 % of the line's upload speed is free, so the line
//!   is busy while this PC's other traffic reaches [`NetworkLimits::BUSY_SHARE_PERCENT`] of it
//!   ([`NetworkLimits::capacity`]: the speed the user typed, else the speed test's, else
//!   [`NetworkLimits::LINE_UNKNOWN`]). [`NetworkLimits::quiet_line`] holds that level for the
//!   quiet-line gate, which watches the other traffic live; `normalized` and `measure::apply` set
//!   it, so every stored value of an older rule is replaced when the settings are read.
//!
//! A file from before the measurement reads as not measured and nothing set by hand.

use std::collections::BTreeSet;
use std::fmt;

use bsp_i18n::t;
use bsp_model::clip::ClipKind;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::{Bitrate, ByteSize};
use serde::{Deserialize, Serialize};

use crate::target::{Guard, Proof};

/// Characters a [`TargetId`] keeps at most (our own bound: it is part of a credential's name,
/// `Backspin/cloud/<target id>`).
pub const MAX_TARGET_ID_CHARS: usize = 64;

/// The stable id of a configured target (module doc, A target's id). The app makes it when the
/// user adds a target; it holds only `a-z`, `0-9`, `-` and `_`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TargetId(String);

impl TargetId {
    /// The id spelt as given, or `None` when it is empty, too long or holds another character
    /// than `a-z`, `0-9`, `-` and `_`.
    pub fn new(id: &str) -> Option<Self> {
        let usable = !id.is_empty()
            && id.chars().count() <= MAX_TARGET_ID_CHARS
            && id
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || "-_".contains(ch));
        usable.then(|| Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the id is one [`TargetId::new`] accepts: a hand-edited file may hold any text.
    pub fn is_valid(&self) -> bool {
        Self::new(&self.0).is_some()
    }
}

impl fmt::Display for TargetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Time windows the uploads may run in, at most (our own bound).
pub const MAX_TIME_WINDOWS: usize = 8;
/// Minutes of a day; a window's start and end lie below it.
pub const MINUTES_PER_DAY: u16 = 24 * 60;
/// A month of the upload age, in days (our own: the age is a span, not a calendar date).
pub const DAYS_PER_MONTH: i64 = 30;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudSettings {
    /// A clip uploads once it is older than this, by its `created` time.
    pub upload_after: UploadAge,
    /// The kinds of clips that upload.
    pub kinds: UploadKinds,
    /// The configured targets; the Cloud page offers one at first.
    pub targets: Vec<CloudTarget>,
    pub network: NetworkLimits,
    pub playback: CloudPlayback,
}

impl CloudSettings {
    /// The settings with every value in its range (module doc, Ranges).
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.upload_after = self.upload_after.normalized();
        let mut seen = BTreeSet::new();
        self.targets.retain(|target| target.id.is_valid() && seen.insert(target.id.clone()));
        for target in &mut self.targets {
            target.normalize();
        }
        self.network = std::mem::take(&mut self.network).normalized();
        self.playback = self.playback.normalized();
        self
    }

    /// The target with `id`.
    pub fn target(&self, id: &TargetId) -> Option<&CloudTarget> {
        self.targets.iter().find(|target| &target.id == id)
    }
}

/// How old a clip is before it uploads: a count of days, weeks or months.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadAge {
    pub count: u32,
    pub unit: AgeUnit,
}

impl Default for UploadAge {
    /// A month: our own choice; the user sets it.
    fn default() -> Self {
        Self { count: 1, unit: AgeUnit::Months }
    }
}

impl UploadAge {
    /// The age as a span; a month is [`DAYS_PER_MONTH`] days.
    pub fn span(self) -> TimeSpan {
        let days = match self.unit {
            AgeUnit::Days => 1,
            AgeUnit::Weeks => 7,
            AgeUnit::Months => DAYS_PER_MONTH,
        };
        TimeSpan::from_secs(i64::from(self.count).saturating_mul(days).saturating_mul(86_400))
    }

    /// Whether a clip created at `created` is old enough at `now`.
    pub fn reached(self, created: WallTime, now: WallTime) -> bool {
        let age_ms = now.as_unix_millis().saturating_sub(created.as_unix_millis());
        age_ms >= self.span().as_millis()
    }

    fn normalized(mut self) -> Self {
        let top = match self.unit {
            AgeUnit::Days => 3650,
            AgeUnit::Weeks => 520,
            AgeUnit::Months => 120,
        };
        self.count = self.count.clamp(1, top);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgeUnit {
    Days,
    Weeks,
    Months,
}

impl AgeUnit {
    pub const ALL: [Self; 3] = [Self::Days, Self::Weeks, Self::Months];

    pub fn label(self) -> &'static str {
        match self {
            Self::Days => t!("age.days"),
            Self::Weeks => t!("age.weeks"),
            Self::Months => t!("age.months"),
        }
    }
}

/// The kinds of clips that upload. An edit the editor exported goes with the manual clips: both
/// are the user's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UploadKinds {
    pub auto_clips: bool,
    pub manual_clips: bool,
    /// Off by default: a long recording is many gigabytes (our own choice).
    pub recordings: bool,
}

impl Default for UploadKinds {
    fn default() -> Self {
        Self { auto_clips: true, manual_clips: true, recordings: false }
    }
}

impl UploadKinds {
    /// Whether clips of `kind` upload.
    pub const fn includes(self, kind: ClipKind) -> bool {
        match kind {
            ClipKind::Auto => self.auto_clips,
            ClipKind::Manual | ClipKind::Export => self.manual_clips,
            ClipKind::Recording => self.recordings,
        }
    }
}

/// One place clips upload to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudTarget {
    pub id: TargetId,
    /// The user's name for it, on the Cloud page.
    pub name: String,
    pub kind: TargetKind,
    /// What happens to the local video after a verified upload.
    #[serde(default)]
    pub after_upload: AfterUpload,
    /// The last connection test that passed; `None` until one did. The app clears it when the
    /// test fails or the target's place changes; the uploader's Module gate needs it.
    #[serde(default)]
    pub last_check: Option<TargetCheck>,
}

impl CloudTarget {
    fn normalize(&mut self) {
        let TargetKind::S3(s3) = &mut self.kind;
        s3.endpoint = crate::target::s3::endpoint::with_scheme(&s3.endpoint);
        s3.region = s3.region.trim().to_owned();
        s3.bucket = s3.bucket.trim().to_owned();
        s3.prefix = s3.prefix.trim().trim_matches('/').to_owned();
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() {
            s3.provider.label().clone_into(&mut self.name);
        }
    }
}

/// The kind of a target and where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum TargetKind {
    S3(S3Target),
}

/// An S3-compatible bucket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct S3Target {
    /// The preset that filled the fields; the fields decide.
    pub provider: S3Provider,
    /// `https://<host>`, without a trailing slash; one typed without a scheme gets `https://`
    /// (`crate::target::s3::endpoint::with_scheme`).
    pub endpoint: String,
    /// The region signed for; empty takes the one the endpoint names, else `us-east-1`.
    pub region: String,
    pub bucket: String,
    /// The folder in the bucket the objects go under, without slashes at its ends; empty is
    /// the bucket's root.
    pub prefix: String,
    pub addressing: Addressing,
}

impl Default for S3Target {
    fn default() -> Self {
        Self {
            provider: S3Provider::Other,
            endpoint: String::new(),
            region: String::new(),
            bucket: String::new(),
            prefix: "backspin".to_owned(),
            addressing: Addressing::Path,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum S3Provider {
    AmazonS3,
    BackblazeB2,
    CloudflareR2,
    MinIo,
    #[default]
    Other,
}

impl S3Provider {
    pub const ALL: [Self; 5] =
        [Self::AmazonS3, Self::BackblazeB2, Self::CloudflareR2, Self::MinIo, Self::Other];

    pub const fn label(self) -> &'static str {
        match self {
            Self::AmazonS3 => "Amazon S3",
            Self::BackblazeB2 => "Backblaze B2",
            Self::CloudflareR2 => "Cloudflare R2",
            Self::MinIo => "MinIO",
            Self::Other => "S3-compatible",
        }
    }
}

/// How a request names the bucket.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Addressing {
    /// `https://<endpoint>/<bucket>/<key>`.
    #[default]
    Path,
    /// `https://<bucket>.<endpoint>/<key>`.
    VirtualHost,
}

/// What happens to the local video after a verified upload (kept by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterUpload {
    #[default]
    Keep,
    /// The video is deleted from this PC for good, not recycled (the point is
    /// the disk space); the sidecar and the picture stay, and the clip plays
    /// from the bucket. Offered only for a target that proves an unchanged copy and reads ranges.
    Remove,
}

/// What the last passing connection test found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetCheck {
    pub at: WallTime,
    /// The key may delete objects; without it the app offers only the local delete.
    pub can_delete: bool,
    /// The target stores a full-object CRC64NVME, so an upload sends it and checks it.
    pub stores_crc64nvme: bool,
    /// What proves an upload in parts; the test of an earlier build did not look.
    #[serde(default)]
    pub proof: Proof,
    /// What keeps an upload from the place of another object; the test of an earlier build did not
    /// look.
    #[serde(default)]
    pub guard: Guard,
}

/// When the uploads may use the line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkLimits {
    /// The upload's rate; `None` is no limit. Only the user sets one (module doc).
    pub rate_limit: Option<Bitrate>,
    /// This PC's other traffic stays under this, sent and received, before an upload starts:
    /// [`Self::busy_level`], kept here for the gate and set by `normalized` and
    /// `measure::apply` (module doc, Busy).
    pub quiet_line: Bitrate,
    /// The upload speed of the user's line as the user typed it; `None` takes the measured
    /// one (module doc, Busy).
    pub line: Option<Bitrate>,
    /// Upload over a metered connection.
    pub metered: bool,
    /// The windows the uploads run in, in local time; none is always.
    pub hours: Vec<TimeWindow>,
    /// The last measurement of the line; `None` until the uploader measured once.
    pub measured: Option<LineMeasurement>,
    /// Which of the values above the user set by hand (module doc).
    pub by_hand: HandSet,
}

impl Default for NetworkLimits {
    fn default() -> Self {
        Self {
            rate_limit: None,
            quiet_line: Self::busy_of(Self::LINE_UNKNOWN),
            line: None,
            metered: false,
            hours: Vec::new(),
            measured: None,
            by_hand: HandSet::default(),
        }
    }
}

/// The values of [`NetworkLimits`] the user set by hand; a measurement leaves them alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandSet {
    /// [`NetworkLimits::rate_limit`], also when the user chose no limit.
    pub rate_limit: bool,
}

/// What the uploader measured of the line to the target (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineMeasurement {
    pub at: WallTime,
    /// The network interface that routed to the target (its LUID); another one routing there
    /// later makes the uploader measure again.
    pub interface: u64,
    /// The rate the target took an upload at.
    pub upload: Bitrate,
}

impl NetworkLimits {
    /// The rate limit's range (module doc, Ranges).
    pub const RATE_LIMIT: (Bitrate, Bitrate) = (Bitrate::from_mbps(1), Bitrate::from_mbps(4000));
    /// The line's speed the user may type (module doc, Ranges).
    pub const LINE: (Bitrate, Bitrate) = (Bitrate::from_mbps(1), Bitrate::from_mbps(4000));
    /// The share of the line's upload speed other traffic reaches when the line is busy: the
    /// user's 80 % headroom (module doc, Busy), so a steady tenth of the line leaves an upload
    /// its room and a third of it holds the upload back.
    pub const BUSY_SHARE_PERCENT: u64 = 20;
    /// The line's speed before it was tested or typed (our own number). The uploader tests the
    /// speed before its first upload, so this rarely decides anything.
    pub const LINE_UNKNOWN: Bitrate = Bitrate::from_mbps(100);

    /// The line's upload speed: the user's, else the speed test's (a floor: what the bucket
    /// took), else [`Self::LINE_UNKNOWN`].
    pub fn capacity(&self) -> Bitrate {
        self.line.or(self.measured.map(|found| found.upload)).unwrap_or(Self::LINE_UNKNOWN)
    }

    /// The level of other traffic at which the line is busy (module doc, Busy).
    pub fn busy_level(&self) -> Bitrate {
        Self::busy_of(self.capacity())
    }

    fn busy_of(capacity: Bitrate) -> Bitrate {
        let bps = u64::from(capacity.as_bps()) * Self::BUSY_SHARE_PERCENT / 100;
        // A share of the capacity, which a u32 holds.
        Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX))
    }

    fn normalized(mut self) -> Self {
        let (low, high) = Self::RATE_LIMIT;
        // A limit only the user sets (module doc, Measured or set by hand).
        self.rate_limit =
            self.rate_limit.filter(|_| self.by_hand.rate_limit).map(|rate| rate.clamp(low, high));
        let (low, high) = Self::LINE;
        self.line = self.line.map(|line| line.clamp(low, high));
        self.quiet_line = self.busy_level();
        for window in &mut self.hours {
            *window = window.normalized();
        }
        self.hours.retain(|window| window.days != Weekdays::NONE);
        self.hours.truncate(MAX_TIME_WINDOWS);
        self
    }

    /// Whether the hours allow an upload on `weekday` (0 is Monday) at `minute` of the local day.
    pub fn open_at(&self, weekday: u8, minute: u16) -> bool {
        self.hours.is_empty() || self.hours.iter().any(|window| window.contains(weekday, minute))
    }
}

/// Days of the week as bits, Monday the lowest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Weekdays(u8);

impl Weekdays {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(0x7f);
    pub const WORKDAYS: Self = Self(0x1f);

    /// The days with these indices, 0 is Monday; indices past Sunday are ignored.
    pub fn of(days: &[u8]) -> Self {
        Self(days.iter().filter(|&&day| day < 7).fold(0, |bits, &day| bits | (1 << day)))
    }

    pub const fn contains(self, weekday: u8) -> bool {
        weekday < 7 && self.0 & (1 << weekday) != 0
    }
}

/// Uploads may run on `days` from `start` to `end`, in minutes of the local day. An `end`
/// before `start` runs past midnight into the next day; `start == end` is the whole day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeWindow {
    pub days: Weekdays,
    pub start: u16,
    pub end: u16,
}

impl TimeWindow {
    fn normalized(self) -> Self {
        Self {
            days: Weekdays(self.days.0 & Weekdays::ALL.0),
            start: self.start.min(MINUTES_PER_DAY - 1),
            end: self.end.min(MINUTES_PER_DAY - 1),
        }
    }

    /// Whether `minute` of `weekday` (0 is Monday) lies in the window.
    pub fn contains(self, weekday: u8, minute: u16) -> bool {
        if weekday >= 7 {
            return false;
        }
        let yesterday = (weekday + 6) % 7;
        match self.start.cmp(&self.end) {
            std::cmp::Ordering::Equal => self.days.contains(weekday),
            std::cmp::Ordering::Less => {
                self.days.contains(weekday) && (self.start..self.end).contains(&minute)
            }
            std::cmp::Ordering::Greater => {
                (self.days.contains(weekday) && minute >= self.start)
                    || (self.days.contains(yesterday) && minute < self.end)
            }
        }
    }
}

/// Clips read from the bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudPlayback {
    /// The disk the fetched blocks may take; the clip viewed longest ago goes first.
    pub cache_budget: ByteSize,
}

impl Default for CloudPlayback {
    fn default() -> Self {
        Self { cache_budget: ByteSize::from_gib(4) }
    }
}

impl CloudPlayback {
    /// Within what a cache can hold.
    #[must_use]
    pub fn normalized(self) -> Self {
        Self {
            cache_budget: self.cache_budget.clamp(ByteSize::from_mib(512), ByteSize::from_gib(512)),
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
