//! The Clips page's walkthroughs (rule `testing`, Walkthroughs): kittest drives the real page on
//! the sheet of the app's frame, over a temp library of synthetic clips, and asserts state and
//! geometry, never pixels. Each frame also runs `ui_theme`'s accessibility check.
//!
//! - [`collections`]: the rail (Ctrl+B, picking, create, rename, reorder and reparent by drag and
//!   by keyboard, a refused cycle, clips dropped on a row), the quick add of C, the rule line and
//!   its popover, the filter's Collection field and Save as collection, the delete question, the
//!   empty collection, the idle frame and the collections' shots.
//! - [`grid`]: the column rule at four widths, the day groups with their counts, the day's best
//!   clip 2x2 and its switch, a lit tile's plates and the overlay without a moved rect, the
//!   skeleton's rects, the scroll anchor and the idle frame.
//! - [`interaction`]: play by click and Enter with the ring of the clip opened last, the rest
//!   against a fly-over, the clip menu at the pointer and every item, the tile's keys and its
//!   menu by keyboard and by the More plate.
//! - [`export`]: the clip menu's Export on one clip and on a selection, X and a digit,
//!   "Edit presets…", and a typed "x" in the Rename field that exports nothing.
//! - [`filters`]: the head's search and filter button, the popover's fields and values, the
//!   chips, the empty wall's ways back, the kept filter, the keyboard alone, and the wheel over
//!   the hover overlay.
//! - [`wall`]: the date rail and Back to today, the blurred stand-in, the overlay's switch, and
//!   the details panel with its reflow, name, tags, favourite and steps.
//! - [`edits`]: the optimistic favourite, rename and delete, their revert, Retry and the stale
//!   refresh.
//! - [`select`]: the multi-selection by Ctrl and Shift click in a filtered grid and by keyboard,
//!   the selection bar and its actions, a delete of three clips with one that stays, and the
//!   selection through a refresh and a page change.
//! - [`places`]: where a clip is (only here, also on a copy, only there) on its card and as a
//!   filter, what an add-on reports running, a clip whose add-on is not there, the add-ons'
//!   entries in the clip menu and the delete dialog's "also there".
//! - [`history`]: the match history in the wall's place, and the plays of the game in the rail.
//! - [`states`]: the empty library, no favourites and no match with their ways on, the card of a
//!   clip that cannot play, and the layout checks.
//!
//! Each module is `#[cfg(test)]` so the test exemptions in `clippy.toml` cover its helpers too.

#[cfg(test)]
mod collections;
#[cfg(test)]
mod edits;
#[cfg(test)]
mod export;
#[cfg(test)]
mod filters;
#[cfg(test)]
mod grid;
#[cfg(test)]
mod held;
#[cfg(test)]
mod history;
#[cfg(test)]
mod interaction;
#[cfg(test)]
mod places;
#[cfg(test)]
mod select;
#[cfg(test)]
mod states;
#[cfg(test)]
mod support;
#[cfg(test)]
mod wall;
