//! A clip only on its copy, for the app's player: the storage writes what it fetches into files, and
//! the player reads those (`bsp_media::held`).
//!
//! - [`open`]: opens the clip at its storage, and the sources over its files.
//! - [`strip`]: the clip's strip from the same stream.
//!
//! What crosses the storage's pipe is small (`bsp_ipc::storage::message::stream`): where the player
//! reads and what it waits for goes out from the player's own thread, and the maps of what came
//! arrive on the link's (`super::link`), which hands them to the sources without the app's frame.

pub mod open;
pub mod strip;
