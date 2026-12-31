//! The shared vocabulary of Backspin. Every other crate speaks in these types, so the
//! recorder, the app and the tests agree on time, units and the shape of clips and events.
//!
//! - [`time`]: one clock for everything (PL-04). A [`time::Timestamp`] is a point on the
//!   QPC timeline in 100 ns units, the unit Windows.Graphics.Capture (`SystemRelativeTime`) and
//!   WASAPI (`u64QPCPosition`) already report, so no stage converts on the hot path.
//! - [`units`]: frame rates, bitrates, byte sizes and container time bases as newtypes (RS-DO-04).
//! - [`event`], [`clip`], [`game`]: what happened, what was saved, which game it was.
//! - [`collection`]: the user's collections of clips, their filters and what each shows.
//! - [`detect`]: colour classes, HUD regions and the bit masks the detectors share (DT-04).
//! - [`settings`]: the user's settings schema and its defaults.
//! - [`stats`]: the recorder's state and health counters, shown in the tray and the app.
//! - [`control`]: the [`control::Pipeline`] trait between the recorder process and `bsp-engine`,
//!   its commands and events, and the device lists the settings offer.
//! - [`exe`]: the file names the base's programs ship under and the prefix of every add-on's.
//! - [`profile`]: which Backspin on this PC this process belongs to, and its names.
//! - [`addon`]: an add-on's id and its switch, the only thing the base stores about one.
//!   A clip's copies on an add-on's targets are in [`clip::copy`].
//! - [`media_job`]: what is made from clips for an add-on, as the export worker's job.
//! - [`unfinished`]: a file that is written goes with its program until it is whole.
//! - `scratch` (feature `test-support`): a test's folder, and a test process's word that its files
//!   are scratch, which the writers that flush to the disk read.
//!
//! The crate is platform-neutral except the QPC clock and [`unfinished`] with their calls in
//! `platform/`, so its logic tests run anywhere without a GPU or a display.

pub mod addon;
pub mod clip;
pub mod collection;
pub mod control;
pub mod detect;
pub mod event;
pub mod exe;
pub mod game;
pub mod ids;
pub mod kept;
pub mod media_job;
#[cfg_attr(not(windows), path = "platform/portable.rs")]
mod platform;
pub mod profile;
#[cfg(any(test, feature = "test-support"))]
pub mod scratch;
pub mod settings;
pub mod stats;
pub mod time;
#[cfg(windows)]
pub mod unfinished;
pub mod units;

bsp_i18n::catalog!("en", "de", "es");
