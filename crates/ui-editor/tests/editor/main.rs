//! The clip stage end to end on bsp-media's fixtures, as the app shell holds it: a real player on a
//! fake clock without sound and with a recording surface, the app's background workers, real trims
//! and sidecar writes in a temp folder (no GPU, no audio device, no window on the user's screen).
//!
//! - [`viewer`]: the Viewer's parts, the pager with Left and Right, Next at once and playing on, J,
//!   L and Shift with the arrows, the whole clip played to its end, F, E, F2, Delete, Ctrl+C and
//!   Escape, the Name field, the tags, the header's file buttons, full screen, and its keys kept
//!   off while a field has the keyboard.
//! - [`trim`]: I and O on exact frames, "Trim this clip" with its question, the cut file and a cut
//!   that fails, "Save as new clip" with the kept tracks, Cancel, Enter on a focused button,
//!   unsaved points kept on leaving, an older sidecar's trim, the steppers, Loop.
//! - [`strip`]: the filmstrip's seek and scrub, its popup after the dwell, Trim's handles with
//!   their popup, Escape and "Snap to moments", the focused strip's keys, the strip key.
//! - [`sound`]: the listening volume and mute, the speeds and the angle keys, a focused speed's
//!   arrows, each track's switch and volume, Space with a switch focused.
//! - [`stage`]: the grid at three sizes with toasts in the picture's room, idle and playing
//!   repaints, a clip that does not play, what closing lets go of.
//! - [`full`]: the full-screen player: the chrome on entering, its rest while playing and what
//!   holds it, a key's pill instead of the chrome, the Moments popup and Escape's order, the keys
//!   sheet, Trim in full screen, the end card's countdown, idle frames, merged plates.
//! - [`moments`]: a kill's count is no moment of its own: the Viewer's list, the plates, J and L,
//!   the full-screen popup and pill on a streak clip, its sidecar untouched.
//! - [`overlay`]: the input overlay on a clip with an input track: the lane and the section only
//!   with input data, T and the switches, the pad's drag, corner and keys, a click on it that
//!   plays, the look through a reopen, both saves carrying the track, idle frames; its dark shots,
//!   and on request (`--ignored`) the light and the large ones.
//! - [`export`]: the Export list: X then a digit in Trim with the kept part and tracks, the
//!   Viewer's whole clip with its sound, "Edit presets…", a typed "x" in the Name field.
//! - [`overlay_export`]: "Save with overlay": the greyed button and its reason, the bar with
//!   the worker's progress, the new clip in the library, Cancel, a failure's toast.
//! - [`overlay_keys`]: the keyboard part: its row and switch, presets and layouts, inside the keys,
//!   moving and sizing it apart from the pad, the press depth at a seek, the caps' fixed boxes,
//!   the typing guard, "Look of" and its resets, "Remove input data", the section's height.
//! - [`overlays`]: the two add-ons that draw it, behind the stage.
//! - [`remote`]: a clip only on a copy: connecting, playing, buffering, a lost stream and a
//!   failed open with "Try again", and Trim's "Bring back to this PC".
//! - [`language`]: a switch to German and back rewrites every word the stage keeps.
//! - [`added`]: what add-ons add: names, details and moments on the strip, lanes, a panel.
//! - [`added_player`]: the page's player in the views of add-ons beside it, with whose the keys are.
//! - [`areas`]: add-ons around, beside and instead of the player's parts; on request
//!   ([`areas_measure`]) what that costs a frame.
//! - [`organise`]: the add-on for collections and tags itself, for the Viewer's tags and collections.
//! - [`audit`]: Save as the one primary button after Cancel and "Save as new clip", and the clip
//!   audit over the stage's states.
//! - [`shots`]: the Viewer and Trim with their popups, their rects pinned.
//! - [`full_shots`]: the full-screen player in each of its states, a few of the chrome's rects
//!   pinned; on request (`--ignored`) Trim and the ambient fill on a wide screen.
//!
//! Each module is `#[cfg(test)]` so the test exemptions in `clippy.toml` cover its helpers too.
//! ui-base's counting allocator is the binary's allocator.

#[cfg(test)]
mod added;
mod added_player;
#[cfg(test)]
mod areas;
#[cfg(test)]
mod areas_measure;
#[cfg(test)]
mod arranged;
#[cfg(test)]
mod audit;
#[cfg(test)]
mod details_keys;
#[cfg(test)]
mod export;
#[cfg(test)]
#[path = "../../../ui-library/tests/walkthrough/collections/file.rs"]
#[expect(dead_code, reason = "the library's helpers; these walkthroughs only write the file")]
mod file;
#[cfg(test)]
mod films;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod full;
#[cfg(test)]
mod full_shots;
#[cfg(test)]
mod language;
#[cfg(test)]
mod moments;
#[cfg(test)]
mod organise;
#[cfg(test)]
mod overlay;
#[cfg(test)]
mod overlay_export;
#[cfg(test)]
mod overlay_keys;
#[cfg(test)]
mod overlays;
#[cfg(test)]
mod pages;
#[cfg(test)]
mod remote;
#[cfg(test)]
mod rig;
#[cfg(test)]
mod shots;
#[cfg(test)]
mod sound;
#[cfg(test)]
mod stage;
#[cfg(test)]
mod strip;
#[cfg(test)]
mod trim;
#[cfg(test)]
mod viewer;
