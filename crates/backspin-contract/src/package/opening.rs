//! What Backspin opens for the games an add-on brings.

use serde::{Deserialize, Serialize};

/// One thing Backspin opens for a game because its description says so ([`super::Setup::games`]).
///
/// No permission asks for it, for it is the recorder or the app that opens it and never the add-on.
/// The user is told of it all the same, and a new version that opens more is asked about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    /// The id of the game.
    pub game: String,
    pub what: Opens,
}

/// What is opened. A place on the disk is written as the user finds it, without the folder of Windows
/// or of Steam it lies in: `AppData\Local\..`, `steamapps\..`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Opens {
    /// A host on the internet, by its name.
    Host(String),
    /// A port of this PC, where the game or its client answers; `None` for one that is known only
    /// while they run.
    Port(Option<u16>),
    /// A file that is read, or a folder whose files are.
    Reads(String),
    /// A folder Backspin puts a file of its own into.
    Writes(String),
}
