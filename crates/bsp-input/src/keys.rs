//! The keys as a board shows them: where each one stands ([`layout`]) and what it reads
//! (`label`).

mod label;
pub mod layout;

pub use label::{KeyNames, label};
pub use layout::{Layout, arrange, every_key};
