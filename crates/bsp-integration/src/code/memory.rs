//! What a game's code has to know the next time it is asked ([`Memory`]): the numbers of the last
//! payload, the match it follows. The code gives it with its answer, the recorder keeps it and gives
//! it back with the next question (`crate::code`, It holds nothing between two asks).
//!
//! It is the game's own type as text. One that does not read, since the game's add-on was replaced
//! meanwhile, is none, and the next payload a baseline. It may hold the player's account, so it
//! prints nothing.

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The memory of one tracker (module doc). The default is that of one that has seen nothing.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Memory(String);

impl Memory {
    /// What `tracker` knows.
    pub fn keep<T: Serialize>(tracker: &T) -> Self {
        Self(serde_json::to_string(tracker).unwrap_or_default())
    }

    /// The tracker that knows this.
    pub fn recall<T: Default + DeserializeOwned>(&self) -> T {
        serde_json::from_str(&self.0).unwrap_or_default()
    }
}

impl fmt::Debug for Memory {
    /// Names no content (module doc).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Memory").finish_non_exhaustive()
    }
}
