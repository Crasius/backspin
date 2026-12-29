//! The used space of a storage with a limit, for the quick settings' foot (module doc of `super`,
//! Storage).
//!
//! The storages that get a row are taken once, when the popover opens ([`at_opening`]): a status
//! that arrives while it stands open changes a row's words and never adds or takes a row, so
//! nothing under the pointer moves.

use bsp_i18n::{Text, text};
use bsp_ipc::storage::message::status::Space;

use crate::app::App;
use crate::app::addons::link::LinkState;
use crate::app::addons::ui::places::used_of;

/// The words of a full storage.
pub const FULL: Text = text!("quick.space_full");
/// The words of a storage that ended, or stopped saying its space, while the popover stands open.
const UNKNOWN: Text = text!("quick.space_unknown");

/// One storage's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceRow {
    /// The storage, whose page a click opens.
    pub id: String,
    pub name: String,
    pub words: String,
    pub is_full: bool,
}

/// The storages that say how much of their space is used.
pub fn at_opening(app: &App) -> Vec<String> {
    let all = app.addons.storages().iter().map(|own| own.id.to_string());
    all.filter(|id| space(app, id).is_some()).collect()
}

/// The rows of this frame for the storages taken at the opening.
pub fn rows(app: &App) -> Vec<SpaceRow> {
    let row = |id: &String| {
        let space = space(app, id);
        let is_full = space.is_some_and(|space| space.full);
        let words = match &space {
            _ if is_full => FULL.to_string(),
            Some(space) => used_of(space),
            None => UNKNOWN.to_string(),
        };
        let name = app.addons.storage(id)?.name.clone();
        Some(SpaceRow { id: id.clone(), name, words, is_full })
    };
    app.quick.spaces.iter().filter_map(row).collect()
}

/// What the running storage `id` says of its space; an ended one's last status counts for
/// nothing.
fn space(app: &App, id: &str) -> Option<Space> {
    let is_ready = app.addons.link(id)?.state() == LinkState::Ready;
    app.addons.status(id).filter(|_| is_ready)?.space
}
