//! What the settings know of the library's clips.

use std::path::PathBuf;

use bsp_model::game::GameId;
use bsp_model::time::WallTime;

/// A clip of the library, for the still of its game (`crate::ui::art`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryClip {
    pub game: GameId,
    pub created: WallTime,
    /// The video file; its picture lies beside it (`bsp_store::library::picture::picture_path`).
    pub video: PathBuf,
}
