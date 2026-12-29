//! Tags for other add-ons: the interface `backspin.tags/1`, which the add-on `organise` provides.
//!
//! ```ignore
//! use kit_tags::Tags;
//!
//! Tags.add(vec![clip.id], vec!["ace".into()]).await?;
//! ```
//!
//! Any add-on may put a word on a clip itself (`clip.tag("ace")`). Asking here keeps the user's
//! own spelling and the most a clip holds, and brings the words they already use.

use backspin::prelude::*;

/// The user's tags on their clips.
#[interface("backspin.tags/1")]
pub trait Tags {
    /// Puts tags on clips, in the one spelling of a tag: `Ace Attempt` becomes `ace-attempt`.
    async fn add(&self, clips: Vec<ClipId>, tags: Vec<String>) -> Result;
    /// Takes tags off clips, in any spelling.
    async fn remove(&self, clips: Vec<ClipId>, tags: Vec<String>) -> Result;
    /// Every tag in use, the most used first.
    async fn in_use(&self) -> Result<Vec<String>>;
}
