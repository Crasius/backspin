//! The clip stage: the Viewer for watching a clip and Trim over the same session and player,
//! switched with E, the Viewer's Trim button and Trim's back button.
//!
//! Both pages are one grid from the window's top: a 56 px header, the picture panel and the side
//! panel side by side, and the bottom panel with the 16-frame filmstrip and the control row. The
//! Viewer's side panel holds the Name, the Tags, the Moments, the Sound per track and the Details;
//! Trim's holds the Start and End steppers, the keep switches of the tracks, "Snap to moments" and
//! the new clip's size. Trim's Save keeps the start and end in the clip's sidecar and the Viewer
//! plays that part from then on; "Save as new clip" writes the kept part to a new file, losslessly
//! and frame-exact.
//!
//! # Model and view
//!
//! [`logic`] is the model as pure functions, tested without a `Context`: the frame grid
//! ([`logic::frames`]), the start and end points ([`logic::trim`]), the moments
//! ([`logic::moments`]), the key maps ([`logic::keys`]), the pages' times ([`logic::timecode`]),
//! the headers' and side panels' words ([`logic::words`]), what a new clip writes
//! ([`logic::export`]). [`Editor`] owns one open clip's session and draws the page from it: every
//! widget reports what the user did as an intent, and the editor applies the intents after the
//! frame's widgets, so keys and buttons take one path. What the app shell carries out (go back,
//! open the previous or next clip, show the new clip, follow a rename or a delete, copy the file)
//! leaves as [`EditorAction`]s. The stage does not know the library's order: the app hands in the
//! clips around the open one ([`OpenClip`], [`Neighbour`]).
//!
//! # Threads
//!
//! The UI thread never opens, reads or writes a file (RS-DONT-06).
//! - **The player** ([`ui_player::Player`]) decodes on its own thread; the stage drives it (play,
//!   pause, seek, scrub, step, volumes) and reads its state each frame.
//! - **The app's background workers** (`ui_base::runtime::Background`, below normal priority) run
//!   the stage's jobs and send each result on the stage's channel before they end, so the frame the
//!   worker wakes finds it (UR-05): the frame count of the open clip (`bsp_media::probe`), one
//!   filmstrip per clip ([`strips`]), the new clip of "Save as new clip" (`bsp_media::trim`, then
//!   the new sidecar) and the writes to a clip's own files (rename, the tags, the kept start and
//!   end, labels, the delete), one at a time in the order the user made them. Saves and writes are
//!   kept jobs: an app that exits right after waits for them.
//!
//! # Caches
//!
//! | Cache | Holds | Revisit | Miss costs | Budget (our own) | Goes when |
//! |---|---|---|---|---|---|
//! | strip textures ([`strips::Strips`], holder `timeline strips`) | 16 cell textures per clip at the popup's pixel height: the open clip and its neighbours (US-02); the strip and its preview popup draw from them | every frame a page shows | a cold read, else a keyframe decode per cell | [`strips::HOT_BUDGET`] 24 MiB | the neighbours change, unseen for `UNSEEN_TEXTURE_SECONDS`, the stage closes |
//! | first frames (`firsts`, holder `first frames`) | the first keyframe of the open clip's neighbours, at most 1280 wide | every Previous or Next | the open and first decode, shown as a skeleton | `firsts::HOT_BUDGET` 16 MiB | the neighbours change, unseen for `UNSEEN_TEXTURE_SECONDS`, the stage closes |
//! | strip pixels (the app's `ColdTier`, key `strip/v1/..`) | the same cells as raw RGBA | reopening a clip, after a restart | the decode | the tier's shared budget | the tier's least recently used rule |
//! | the player's frames (`ui_player`) | the shown frame, a ten-frame step ring while paused | every frame | a decode from the keyframe before | the player's own | the clip closes |
//!
//! Strip keys name the clip's own content (US-09): its id, the video's size and modified time,
//! and the strip's cell count and pixel height. A rename reloads nothing; a rewritten file makes
//! new ones.
//!
//! # Closing
//!
//! [`Editor::close`] keeps the user's unsaved start and end in the clip's sidecar (UW-07), closes
//! the player (its decode thread ends and drops the file, the decoders and the sound) and lets go
//! of every strip texture; the player's GL objects go at the next [`Editor::show`] or
//! [`Editor::poll`] (UM-02). Opening another clip does the same for the clip it replaces.
#![forbid(unsafe_code)]

bsp_i18n::catalog!("en", "de", "es");

mod firsts;
mod input;
pub mod logic;
pub mod overlay_export;
mod stage;
pub mod strips;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use logic::export::Labels;
pub use logic::moments::FeedKill;
pub use stage::layout::{self, Places};
pub use stage::{
    Buffered, ClipFiles, CopyJob, CopyLine, CopySave, DiskFiles, Editor, EditorAction, EditorEnv,
    Fare, JobState, Mode, Neighbour, OpenClip, Opened, Opener, OverlayShown, Playback, RemoteClip,
    RemoteStream, Shown, Shows, TrackLevel, TrackShown, open_on_thread, play_disc_id,
};
