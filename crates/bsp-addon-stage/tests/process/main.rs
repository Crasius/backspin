//! Backspin Cloud at work from end to end: the real add-on in the real host with the engine of the
//! storages, the app's two pipes, a recorder the test speaks for, a browser and a service of the
//! test's own on this PC (`service`). What `rig` drives is what a player does: a click on the page
//! or in a clip's menu.

#![expect(clippy::unwrap_used, clippy::panic, reason = "tests fail loudly")]

mod moves;
mod network;
mod overview;
mod page;
mod restore;
mod rig;
mod service;
mod sharing;
mod sign_in;
mod space;
mod uploads;
mod whole_clip;
