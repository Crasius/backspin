//! Clips from the replay ring (`docs/product.md`, Clips and Automatic clips): which window and
//! markers a clip gets ([`window`]), the facts of its game session it is filed under
//! ([`facets`]), the common pts timeline of a file ([`timeline`]), the
//! sidecar ([`sidecar`]), the input track beside the file ([`input`]), the daily auto-clip
//! budget ([`budget`]), the disk thread that writes them ([`disk`]) at background priority
//! ([`platform`]) and the check of each written file ([`check`]).
//!
//! A clip is cut on the control thread: the ring's snapshot of the window, which holds the
//! packets' blocks, so the ring keeps recording and evicting while the disk thread writes it.
//! A manual clip waits for nothing; an auto clip is due once the policy says so (its group is
//! final and its last post-roll has passed). The disk thread builds the tracks on the snapshot's
//! timeline, writes the MP4 to `bsp_store::library::new_clip_path_or_fallback` (the game's folder,
//! the clip's local date; the fallback folder while the clips folder cannot be made), reads it
//! back ([`check`]), then writes the input track the control thread copied for it ([`input`])
//! and the sidecar through `library::write_new`, and reports;
//! the control thread emits `ClipSaved`, or `CommandFailed` for a clip that failed its check, whose
//! file stays without a sidecar. A clip in the fallback folder raises `ClipsFolderUnavailable`
//! until a clip lands in the clips folder again (`crate::health`, Clips folder).
//!
//! The markers are made once, from the snapshot's window, before the file is named: the name
//! (`bsp_model::clip::clip_file_stem`, the clip's events) and the sidecar read the same list.

pub(crate) mod budget;
pub(crate) mod check;
pub(crate) mod disk;
pub(crate) mod facets;
pub(crate) mod input;
pub(crate) mod known;
pub(crate) mod platform;
#[cfg(test)]
pub(crate) mod save_measure_tests;
pub(crate) mod sidecar;
pub(crate) mod timeline;
pub(crate) mod window;
