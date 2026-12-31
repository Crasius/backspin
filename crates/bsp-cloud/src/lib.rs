//! The cloud module (`docs/architecture.md`, Cloud): clips go to a storage target the user
//! configured and come back from it. The host runs it, through `bsp-storage`, for every add-on
//! that keeps clips elsewhere; neither the app nor the recorder links it (repo-lint RL005).
//!
//! - [`http`]: the one client setup every target and add-on shares: no redirect, no proxy,
//!   `https` unless loopback, our own timeouts and failure words.
//! - [`settings`]: the add-on's settings ([`CloudSettings`]) and a target's id ([`TargetId`]).
//! - [`copy`]: a clip's copy on a target, the typed view of a sidecar's generic copy.
//! - [`beside`]: the files that belong to a clip beside its video, and which of them changed since
//!   they were sent.
//! - [`files`]: the add-on's data folder: its settings file, the journals and the cache.
//! - [`target`]: the contract a target fulfils ([`Target`]) and [`target::s3`], the S3 target
//!   for any S3-compatible service. The transfers, the journal and the checks know only the
//!   contract.
//! - [`transfer`]: the upload of one file and of one clip (video, picture, input track,
//!   sidecar) and of what changed beside a video that is up, safe
//!   against a crash through the [`journal`]; the download of a clip back to this PC; the retry
//!   rule; the sweep of unfinished uploads no journal names; taking a video off this PC.
//! - [`journal`]: the state of a running upload on disk, one file per clip.
//! - [`limit`]: the user's limits on the line, one for all uploads and one for all downloads.
//! - [`pace`]: what a transfer waits with, and how far it is.
//! - [`verify`]: what was sent against what the target holds: size, `ETag`, CRC64NVME.
//! - [`wait`]: how a transfer waits and learns that it must stop.
//! - [`secret`]: a target's keys in memory; `platform` keeps them in Windows' Credential
//!   Manager ([`KeyStore`]).
//! - [`plan`]: which clips are due, pure, from the library, the settings and the wall time.
//! - [`gate`]: whether an upload may run now, pure, with each reason to wait in words; the
//!   facts about the line and the connection come from Windows ([`LineCounters`],
//!   [`connection`]).
//! - [`measure`]: the line measures itself: this PC's other traffic, the upload and download
//!   rates, and the limits that start from them.
//! - [`source`]: a clip only in the cloud as a byte source for the player: ranged reads in
//!   blocks with a read-ahead, the block cache on the disk, a recording's layout object.
//!
//! # What may connect
//! A request goes only to the endpoint of the target it was built for, over `https`; plain
//! `http` only to a loopback address, which is the test server (rule `desktop`, Network). No
//! redirect is followed and no proxy is used, so no other host is ever dialled.
//!
//! # Secrets
//! Keys live in [`secret::Secret`], which has no `Debug` and clears itself on drop. No error
//! text, log line or `Debug` output of this crate holds a key, a signature or a signed URL: the
//! S3 target builds every message from its own words and the target's error code, and scrubs
//! the keys out of what a server echoed (`target::s3`, module doc).
//!
//! # Words
//! A failure is told again long after it came, so it holds its cause as a message
//! ([`bsp_i18n::Kept`]): the user hears it in the language in use, `Display` writes it in
//! English for the log. A service's own text and Windows' stay as they came.
//!
//! # Nothing deletes in a bucket by itself
//! [`Target::delete`] exists for the user's own delete in the app and for a move the user told to
//! clear the old place, behind a proven copy at the new one (`bsp-storage`, `carry`). No transfer
//! calls it; the connection test removes only its own probe object.

pub mod beside;
pub mod copy;
pub mod files;
pub mod gate;
pub mod http;
pub mod journal;
pub mod limit;
pub mod measure;
pub mod pace;
mod pages;
pub mod plan;
mod platform;
pub mod secret;
pub mod settings;
pub mod source;
mod sums;
pub mod target;
pub mod transfer;
pub mod verify;
pub mod wait;

bsp_i18n::catalog!("en", "de", "es");

pub use copy::{CloudCopy, Objects};
pub use platform::KeyStore;
#[cfg(any(test, feature = "test-support"))]
pub use platform::damage;
pub use platform::{LineCounters, connection};
pub use settings::{CloudSettings, TargetId};
pub use target::{Target, TargetError};

// The streaming tests share the harness of `tests/server/`, which names this crate from outside.
#[cfg(test)]
extern crate self as bsp_cloud;
