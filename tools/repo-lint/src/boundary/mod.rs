//! The product's boundaries as checks: what code may never call to stay safe under every
//! anti-cheat (RL016, `anticheat`), what the two base binaries link and load (RL018 and RL019,
//! `base`, on the graph of `links`), and that no program links or asks Windows for a video
//! decoder on the CPU (RL020, `decoders`).

pub mod anticheat;
pub mod base;
pub mod decoders;
pub mod links;
