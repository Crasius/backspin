//! Valve's Game State Integration for every game that speaks it (rule `anticheat`, AC-04;
//! `bsp_model::game::GameSource::LocalApiPush`): one loopback listener all of them post to
//! and the tracker of each game. The games' payload types and trackers live in their integration
//! crates (`bsp_integration::GsiDef`); the config files that tell the games where to post
//! are [`crate::gsi_config`].
//!
//! - **One listener.** [`GsiListener`] binds one port on `127.0.0.1` for all push games (rule
//!   `desktop`, Network: listeners stay on loopback), checks our token and routes each body by its
//!   `provider.appid` to its game, which parses it (module `payload`, Envelope). A game we did not
//!   configure is refused.
//! - **One tracker per game.** [`GsiTrackers`] makes each push game's tracker from its
//!   integration and feeds it its game's payloads; [`MatchGate`] applies the user's mode
//!   choices.
//! - **Adding a game** that speaks GSI: its crate's `GsiDef` (folders, components, tracker). No
//!   code here names a game.
//!
//! The engine wires them: [`GsiListener::start`] with the push games and a sink that stamps each
//! payload with the clock and hands it to a bounded queue, a [`GsiTrackers`] on the control thread
//! feeding the [`bsp_policy::TriggerPolicy`] with events, and each payload's round state
//! (`GsiPayload::round_state`) before them.

mod http;
mod listener;
mod payload;
mod trackers;

pub use listener::{GsiError, GsiListener, GsiListenerStats};
pub use payload::GsiAuth;
pub use trackers::{GsiTrackers, MatchGate};
