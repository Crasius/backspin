//! The keys that belong to what has the keyboard, for a page that reads its own before it is drawn.
//!
//! What has the focus, and what is open over a page, names in each frame the presses it takes ([`keep`]). The
//! page asks before it reads its shortcuts ([`kept`]) and leaves those where they are.
//!
//! **Bound:** the presses named in two passes; nothing is named while nothing has the focus.

use egui::{Context, Event, EventFilter, Id, Key, Modifiers, Ui};

/// The presses named so far ([`keep`]): each key with those of the eight ways to hold Ctrl, Shift and Alt.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    pass: u64,
    now: Vec<(Key, u8)>,
    before: Vec<(Key, u8)>,
}

impl Kept {
    /// What was named two passes ago is no longer so.
    fn turn(&mut self, pass: u64) {
        if pass == self.pass {
            return;
        }
        std::mem::swap(&mut self.now, &mut self.before);
        self.now.clear();
        if pass != self.pass + 1 {
            self.before.clear();
        }
        self.pass = pass;
    }

    /// Whether the press of `key` with `held` belongs to somebody.
    pub fn has(&self, key: Key, held: Modifiers) -> bool {
        let is_it = |(own, ways): &(Key, u8)| *own == key && ways & way(held) != 0;
        self.now.iter().chain(&self.before).any(is_it)
    }

    /// The same of `event`, where that is a key.
    pub fn takes(&self, event: &Event) -> bool {
        matches!(event, Event::Key { key, modifiers, .. } if self.has(*key, *modifiers))
    }
}

/// The bit of one way to hold Ctrl, Shift and Alt.
fn way(held: Modifiers) -> u8 {
    let is_ctrl = held.command || held.ctrl;
    1 << (u8::from(is_ctrl) | u8::from(held.shift) << 1 | u8::from(held.alt) << 2)
}

fn with<R>(ctx: &Context, then: impl FnOnce(&mut Kept) -> R) -> R {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let own = data.get_temp_mut_or_default::<Kept>(Id::unique("keys of the focus"));
        own.turn(pass);
        then(own)
    })
}

/// The press of `key` belongs to who says so in this frame, where `takes` says yes to what is held with it.
pub fn keep(ctx: &Context, key: Key, takes: impl Fn(Modifiers) -> bool) {
    let either = [false, true];
    let all = either.iter().flat_map(|command| {
        let of_shift = move |shift: &bool| either.map(|alt| (*command, *shift, alt));
        either.iter().flat_map(of_shift)
    });
    let ways = all
        .map(|(command, shift, alt)| Modifiers { command, shift, alt, ..Modifiers::default() })
        .filter(|held| takes(*held))
        .fold(0, |ways, held| ways | way(held));
    with(ctx, |own| own.now.push((key, ways)));
}

/// Takes the press of `key`, which belongs to who asks.
pub fn take(ctx: &Context, key: Key) -> bool {
    keep(ctx, key, |_| true);
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}

/// What has the focus as `id` takes the keys of `filter` itself: egui moves no focus with them, and a page
/// leaves them to it.
pub fn focused(ui: &Ui, id: Id, filter: EventFilter) {
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    let across = [Key::ArrowLeft, Key::ArrowRight].map(|key| (key, filter.horizontal_arrows));
    let down = [Key::ArrowUp, Key::ArrowDown].map(|key| (key, filter.vertical_arrows));
    let others = [(Key::Tab, filter.tab), (Key::Escape, filter.escape)];
    for (key, is_kept) in across.into_iter().chain(down).chain(others) {
        if is_kept {
            keep(ui.ctx(), key, |_| true);
        }
    }
}

/// What belongs to whom in the frame before this one and in this one so far.
pub fn kept(ctx: &Context) -> Kept {
    with(ctx, |own| own.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_belongs_to_the_focus_for_the_frame_after_it_was_drawn() {
        let ctx = Context::default();
        let frame = |draw: &dyn Fn(&Context)| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| draw(ui.ctx()));
            output.textures_delta.clear();
        };
        let has = |held| kept(&ctx).has(Key::ArrowRight, held);
        frame(&|ctx| keep(ctx, Key::ArrowRight, |held| !held.alt));
        assert!(has(Modifiers::NONE) && has(Modifiers::SHIFT));
        assert!(!has(Modifiers::ALT), "the one that keeps it says no to that");
        assert!(!kept(&ctx).has(Key::ArrowLeft, Modifiers::NONE));
        frame(&|ctx| {
            assert!(kept(ctx).has(Key::ArrowRight, Modifiers::NONE), "before it is drawn");
        });
        frame(&|ctx| {
            assert!(!kept(ctx).has(Key::ArrowRight, Modifiers::NONE), "it was not drawn again");
        });
    }
}
