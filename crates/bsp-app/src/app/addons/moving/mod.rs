//! Moving the clips of one storage away: to another storage, back to this PC, or into a folder of the
//! user's choice.
//!
//! The move is the add-on host's (`bsp_storage::carry`). It takes the clips where they go, writes down
//! how far it is, and goes on without this window and after a restart. The app orders it
//! ([`order`]) and shows how it stands, as the host says it whenever that changes
//! (`backspin_contract::moving`). There is one at a time.
//!
//! - `plan`: the window that starts one, with `ground` for what the disk says of a goal.
//! - `view`: the card of the one there is.
//! - `gate`: why a place takes no clips now, and what the user calls it.
//! - `writes`: **a clip on its way** ([`holds`]) stays as it is: no trim and no re-encode starts on it,
//!   and it is not renamed or deleted. The limits of Storage leave every clip alone the move still has
//!   before it (`bsp_store::retention`).

mod gate;
mod ground;
pub mod plan;
pub mod view;
pub mod writes;

use backspin_contract::link::ToHost;
use backspin_contract::moving::{MoveAsk, MoveStand, MoveState, MoveTo, MoveWay};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::library::clip_move::order::{Goes, Out};
use egui::Context;
use ui_settings::FreeSpace;
use ui_view::MoveSaid;

use super::ui::move_pictures::Slots;
use crate::app::App;
use crate::app::host::{contract_id, library_id};
use crate::app::parts::Parts;

/// The move of clips as the app knows it (module doc).
pub struct Moves {
    /// How it stands by the host's last word.
    state: Option<MoveState>,
    /// The clips on their way, for the workers that write next to clips (`writes`).
    held: writes::Held,
    free: FreeSpace,
    /// The window for the next move, while it is open.
    pub window: Option<plan::Window>,
    /// The clips on their way whose pictures its card shows.
    pub pictures: Slots,
}

impl Moves {
    /// From now on the writes of `parts` leave the clips on their way alone (`writes`).
    pub fn new(parts: &mut Parts) -> Self {
        let free = parts.free_space;
        let (held, pictures) = (writes::Held::guarding(parts), Slots::default());
        Self { state: None, held, free, window: None, pictures }
    }

    fn heard(&mut self, state: Option<MoveState>) {
        let clips = state.iter().flat_map(|own| &own.under_way);
        self.held.set(clips.filter_map(|own| library_id(own.clip)).collect());
        self.state = state;
    }

    /// Whether the app waits for the disk's answer in the window.
    #[cfg(test)]
    pub fn is_working(&self) -> bool {
        self.window.as_ref().is_some_and(plan::Window::is_asking_disk)
    }
}

/// Whether `clip` is on its way now (module doc).
pub fn holds(app: &App, clip: ClipId) -> bool {
    app.moves.held.has(clip)
}

/// Once a pass: what the host said of the move.
pub fn follow(app: &mut App, ctx: &Context) {
    if let Some(MoveSaid(state)) = app.host.places.take_move() {
        let was_going = app.moves.state.as_ref().is_some_and(|own| own.stand == MoveStand::Goes);
        app.moves.heard(state.map(|state| *state));
        if was_going {
            view::tell_end(app, ctx);
        }
        ctx.request_repaint();
    }
}

fn ask(app: &App, ask: MoveAsk) {
    app.host.places.send(ToHost::Move(ask));
}

/// Orders the move of `clips` from a place to a goal, which deletes there or not. It is shown at once;
/// the host's word follows.
fn order(app: &mut App, (from, to, deletes): (AddonId, Goes, bool), clips: &[(ClipId, u64)]) {
    let to = match to {
        Goes::Place(own) => MoveTo::Storage(own.to_string()),
        Goes::Out(Out::ThisPc {}) => MoveTo::ThisPc,
        Goes::Out(Out::Folder(folder)) => MoveTo::Folder(folder.display().to_string()),
    };
    let way = MoveWay { from: from.to_string(), to, deletes };
    app.moves.heard(Some(MoveState {
        way: way.clone(),
        clips: u64::try_from(clips.len()).unwrap_or(u64::MAX),
        bytes: clips.iter().map(|(_, bytes)| bytes).sum(),
        done: 0,
        done_bytes: 0,
        rate: 0,
        left_s: None,
        took_s: None,
        under_way: Vec::new(),
        failed: 0,
        why: Vec::new(),
        left_there: None,
        twice: 0,
        stand: MoveStand::Goes,
        waits: None,
        is_stopping: false,
    }));
    let clips = clips.iter().map(|(clip, bytes)| (contract_id(*clip), *bytes)).collect();
    ask(app, MoveAsk::Start(way, clips));
}
