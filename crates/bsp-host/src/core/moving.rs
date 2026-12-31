//! The move of many clips in the host (`bsp_storage::carry`): what the app orders of it, and what the
//! windows hear.
//!
//! The move is one for all storages and belongs to none, so it stands beside them. It lives as long as
//! the host: one that was under way when the last host ended goes on with this one, and the host does
//! not end by itself while clips are on their way. It ends before the storages do, which it uses.

use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{FromHost, MOVES};
use backspin_contract::moving::{
    ClipUnderWay, MoveAsk, MovePage, MoveStand, MoveState, MoveTells, MoveTo, MoveWay, PAGE,
};
use bsp_i18n::{Kept, t};
use bsp_ipc::ClientId;
use bsp_model::addon::AddonId;
use bsp_model::time::TimeSpan;
use bsp_storage::carry::{Carrier, Shown, Tools};
use bsp_store::library::clip_move::order::{Goes, Order, Out, Stand};

use super::clients::Peer;
use super::{Core, Event};

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for the move of clips")]
impl Core {
    /// Makes the carrier, which goes on with a move that was under way.
    pub(super) fn carry(&mut self) {
        let Some(storages) = &self.parts.storages else { return };
        let (events, librarian) = (self.parts.events.clone(), self.parts.librarian.clone());
        self.carrier = Some(Carrier::new(Tools {
            library: Arc::clone(&self.parts.catalogue),
            clock: Arc::clone(&storages.clock),
            timing: storages.pacing.timing(),
            board: Arc::clone(&self.board),
            free_space: bsp_store::free_space,
            told: Box::new(move |shown| {
                let _ending = events.send(Event::Moves(shown.map(Box::new)));
            }),
            changed: Box::new(move |clips| {
                librarian.touched(clips.iter().map(|clip| ClipId(clip.as_u128())).collect());
            }),
        }));
    }

    /// Whether clips are on their way: the host stays.
    pub(super) fn is_carrying(&self) -> bool {
        self.carrier.as_ref().is_some_and(Carrier::is_busy)
    }

    pub(super) fn move_asked(&mut self, client: ClientId, ask: MoveAsk) {
        let Some(carrier) = &self.carrier else { return };
        match ask {
            MoveAsk::Start(way, clips) => {
                let started = order(way, clips).map(|order| carrier.start(order));
                let why = match started {
                    Some(Ok(())) => return,
                    Some(Err(why)) => why.said(),
                    None => t!("storage.unknown").to_owned(),
                };
                let (addon, what, detail) = (String::new(), "move".to_owned(), String::new());
                self.send(client, &FromHost::Failed { addon, what, text: why, detail });
                // The window shows the move it ordered already.
                self.send(client, &self.move_now());
            }
            MoveAsk::Stop => carrier.stop(),
            MoveAsk::GoOn => carrier.go_on(),
            MoveAsk::Close => carrier.close(),
            MoveAsk::Tell(of, from) => {
                if let Some(shown) = carrier.shown() {
                    self.send(client, &FromHost::MovePage(page(&shown, (of, from))));
                }
            }
        }
    }

    /// The move has something new to tell.
    pub(super) fn moves(&mut self, shown: Option<Shown>) {
        let is_over = shown.as_ref().is_none_or(|shown| shown.stand != Stand::Goes);
        self.tell_move(&FromHost::Moves(shown.map(|shown| Box::new(told(shown)))));
        if is_over {
            self.leave_later();
        }
    }

    /// The host speaks another language: what the move says is in it from now on.
    pub(super) fn move_speaks(&self) {
        if self.carrier.as_ref().is_some_and(|own| own.shown().is_some()) {
            self.tell_move(&self.move_now());
        }
    }

    fn tell_move(&self, state: &FromHost) {
        let hears = |own: &Peer| own.is_window() && own.speaks >= MOVES;
        for (&client, _) in self.clients.iter().filter(|(_, own)| hears(own)) {
            self.send(client, state);
        }
    }

    /// What a window that comes hears of the move.
    pub(super) fn move_now(&self) -> FromHost {
        let shown = self.carrier.as_ref().and_then(Carrier::shown);
        FromHost::Moves(shown.map(|shown| Box::new(told(shown))))
    }
}

/// The order of `clips` along `way`; `None` where a name is none of a storage.
fn order(way: MoveWay, clips: Vec<(ClipId, u64)>) -> Option<Order> {
    let to = match way.to {
        MoveTo::Storage(own) => Goes::Place(AddonId::new(&own)?),
        MoveTo::ThisPc => Goes::THIS_PC,
        MoveTo::Folder(folder) => Goes::Out(Out::Folder(folder.into())),
    };
    let own = |clip: ClipId| bsp_model::ids::ClipId::from_u128(clip.0);
    let list = clips.into_iter().map(|(clip, bytes)| (own(clip), bytes)).collect();
    let (from, delete) = (AddonId::new(&way.from)?, way.deletes);
    Some(Order::new(from, to, delete, list))
}

const fn told_id(clip: bsp_model::ids::ClipId) -> ClipId {
    ClipId(clip.as_u128())
}

/// The clips of the list `of` from the place `from` on, at most [`PAGE`] of them.
fn page(shown: &Shown, (of, from): (MoveTells, u64)) -> MovePage {
    let first = usize::try_from(from).unwrap_or(usize::MAX);
    let with_why = |list: &[(bsp_model::ids::ClipId, Kept)]| {
        let own = list.iter().skip(first).take(PAGE);
        own.map(|(clip, why)| (told_id(*clip), why.said())).collect()
    };
    let clips = match of {
        MoveTells::Stayed => with_why(&shown.failed),
        MoveTells::Left => with_why(&shown.left_there),
        MoveTells::Twice => {
            let own = shown.twice.iter().skip(first).take(PAGE);
            own.map(|clip| (told_id(*clip), String::new())).collect()
        }
    };
    MovePage { of, from, clips }
}

/// How many are in `list`, and why, when it is one reason for all of them.
fn summed(list: &[(bsp_model::ids::ClipId, Kept)]) -> (u64, Option<String>) {
    let why = list.first().map(|(_, why)| why);
    let why = why.filter(|why| list.iter().all(|(_, own)| own == *why));
    (u64::try_from(list.len()).unwrap_or(u64::MAX), why.map(Kept::said))
}

fn told(shown: Shown) -> MoveState {
    let ((failed, why), (left_there, why_left)) =
        (summed(&shown.failed), summed(&shown.left_there));
    let to = match shown.to {
        Goes::Place(own) => MoveTo::Storage(own.to_string()),
        Goes::Out(Out::ThisPc {}) => MoveTo::ThisPc,
        Goes::Out(Out::Folder(folder)) => MoveTo::Folder(folder.display().to_string()),
    };
    let under_way = shown.under_way.iter().map(|own| ClipUnderWay {
        clip: told_id(own.clip),
        bytes: own.bytes,
        done: own.done,
    });
    let seconds = |span: TimeSpan| u64::try_from(span.as_millis() / 1000).unwrap_or(0);
    MoveState {
        way: MoveWay { from: shown.from.to_string(), to, deletes: shown.delete },
        clips: shown.clips,
        bytes: shown.bytes,
        done: shown.done,
        done_bytes: shown.done_bytes,
        rate: shown.rate,
        left_s: shown.left.map(seconds),
        took_s: shown.took.map(seconds),
        under_way: under_way.collect(),
        failed,
        why,
        left_there,
        why_left,
        twice: u64::try_from(shown.twice.len()).unwrap_or(u64::MAX),
        stand: match shown.stand {
            Stand::Goes => MoveStand::Goes,
            Stand::Holds(why) => MoveStand::Holds(why.said()),
            Stand::Stopped => MoveStand::Stopped,
            Stand::Ended => MoveStand::Ended,
        },
        waits: shown.waits.as_ref().map(Kept::said),
        is_stopping: shown.is_stopping,
    }
}
