//! Valve's Game State Integration for every game that speaks it (rule `anticheat`, AC-04;
//! `bsp_model::game::GameSource::LocalApiPush`): one loopback listener all of them post to.
//! What a payload means its game's code says (`bsp_integration::GameAsk::Push`); the config files
//! that tell the games where to post are [`crate::gsi_config`].
//!
//! - **One listener.** [`GsiListener`] binds one port on `127.0.0.1` for all push games (rule
//!   `desktop`, Network: listeners stay on loopback), checks our token and routes each body by its
//!   `provider.appid` to its game (module `payload`, Envelope). A game we did not configure is
//!   refused.
//! - **Adding a game** that speaks GSI: its crate's `GsiDef` (folders, components) and its tracker
//!   (`bsp_integration::Code::push`). No code here names a game.
//!
//! The engine wires them: [`GsiListener::start`] with the push games and a sink that stamps each
//! body with the clock, asks the game's code and hands what it said to a bounded queue.

mod http;
mod listener;
mod payload;

pub use listener::{GsiError, GsiListener, GsiListenerStats};
pub use payload::GsiAuth;
