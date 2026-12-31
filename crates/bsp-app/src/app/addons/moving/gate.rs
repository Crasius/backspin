//! Why a place takes no clips now ([`place`], [`trouble`]), and what the user calls it.

use bsp_i18n::t;
use bsp_ipc::storage::message::status::{Activity, Status};
use bsp_model::addon::AddonId;
use bsp_store::library::clip_move::order::{Goes, Out};

use super::super::Addons;
use super::super::link::LinkState;

/// Why a place takes nothing, and what the user can do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wait {
    pub words: String,
    pub fix: Option<Fix>,
    /// Something does not work, so the words stand out as a place's do.
    pub is_trouble: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Start the add-on of this place again.
    StartAgain(AddonId),
}

fn wait(words: impl Into<String>) -> Wait {
    Wait { words: words.into(), fix: None, is_trouble: false }
}

/// Why the add-on `id` takes no job now.
pub fn place(addons: &Addons, id: &AddonId) -> Option<Wait> {
    let name = name_of(addons, id);
    let (words, again) = match addons.link(id.as_str()).map(|link| link.state()) {
        Some(LinkState::Ready) => return None,
        Some(LinkState::Connecting) => return Some(wait(t!("moves.place_starting", name = name))),
        Some(LinkState::Refused(_)) => (t!("moves.place_no_start", name = name), true),
        Some(LinkState::Gone(_)) => (t!("moves.place_stopped", name = name), true),
        None => (t!("moves.place_off", name = name), false),
    };
    let fix = again.then(|| Fix::StartAgain(id.clone()));
    Some(Wait { words, fix, is_trouble: true })
}

/// What keeps the place `name` from taking any clip, in its add-on's words.
pub fn trouble(name: &str, status: &Status) -> Option<String> {
    if status.activity != Activity::Stopped {
        return None;
    }
    let why = status.last_problem.as_ref().map(|problem| problem.message.trim());
    let why = why.filter(|why| !why.is_empty()).unwrap_or(t!("places.broken"));
    Some(t!("moves.takes_none", name = name, why = why))
}

/// The bytes free in a place that says its space.
pub fn free_in(status: &Status) -> Option<u64> {
    status.space.map(|space| space.limit.saturating_sub(space.used))
}

/// The place `id` by the title of its page, which is short.
pub fn name_of(addons: &Addons, id: &AddonId) -> String {
    addons.storage(id.as_str()).map_or_else(|| id.to_string(), |own| own.title.clone())
}

/// What a sentence calls the place a move goes to: a folder by its own name, without its path.
pub fn goes_name(addons: &Addons, to: &Goes) -> String {
    match to {
        Goes::Place(id) => name_of(addons, id),
        Goes::Out(Out::ThisPc {}) => t!("moves.this_pc").to_owned(),
        Goes::Out(Out::Folder(folder)) => {
            folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
        }
    }
}
