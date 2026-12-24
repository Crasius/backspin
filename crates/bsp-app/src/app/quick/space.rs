//! The used space of a storage with a limit, for the quick settings' foot (module doc of `super`,
//! Storage).
//!
//! The add-ons that get a row are taken once, when the popover opens ([`at_opening`]): a status that
//! arrives while it stands open changes a row's words and never adds or takes a row, so nothing
//! under the pointer moves.

use bsp_addon::message::status::Space;

use crate::app::App;
use crate::app::addons::link::LinkState;
use crate::app::addons::ui::places::used_of;
use crate::app::addons::ui::settings_pages;

/// The words of a full storage.
pub const FULL: &str = "Full. Clips stay on this PC.";
/// The words of a storage whose add-on ended, or stopped saying its space, while the popover
/// stands open.
const UNKNOWN: &str = "Not known now";

/// One storage's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceRow {
    /// Its add-on's place in the host's list, whose page a click opens.
    pub at: usize,
    pub name: String,
    pub words: String,
    pub is_full: bool,
}

/// The add-ons with a page that say how much of their space is used, by their places in the
/// host's list.
pub fn at_opening(app: &App) -> Vec<usize> {
    let pages = settings_pages(&app.addons).into_iter();
    pages.map(|(at, ..)| at).filter(|at| space(app, *at).is_some()).collect()
}

/// The rows of this frame for the add-ons taken at the opening.
pub fn rows(app: &App) -> Vec<SpaceRow> {
    let named = |at: usize| Some(app.addons.listed().get(at)?.manifest.as_ref().ok()?.name.clone());
    let row = |at: usize| {
        let space = space(app, at);
        let is_full = space.is_some_and(|space| space.full);
        let words = match &space {
            _ if is_full => FULL.to_owned(),
            Some(space) => used_of(space),
            None => UNKNOWN.to_owned(),
        };
        Some(SpaceRow { at, name: named(at)?, words, is_full })
    };
    app.quick.spaces.iter().filter_map(|at| row(*at)).collect()
}

/// What the running add-on at `at` says of its space; an ended one's last status counts for
/// nothing.
fn space(app: &App, at: usize) -> Option<Space> {
    let id = app.addons.listed().get(at)?.id()?;
    let is_ready = app.addons.link(id)?.state() == LinkState::Ready;
    app.addons.status(id).filter(|_| is_ready)?.space
}
