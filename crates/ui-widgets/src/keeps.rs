//! The keys that belong to what has the keyboard, for a page that reads its own before it is drawn.
//!
//! - **Whose a press is.** What has the focus, and what is open over a page, names in each frame the presses it
//!   takes ([`keep`]). The page takes its own out of those that are left ([`free`]).
//! - **Before the frame is drawn** only the names of the frame before are known. So the page leaves a press to
//!   whoever named it then. Where that is gone by now and nobody names the press in this frame, the page has
//!   it back in the next one.
//!
//! **Bound:** the presses named in two passes, and those of one pass that were left to somebody; nothing is
//! named while nothing has the focus.

use egui::{Context, Event, EventFilter, Id, Key, Modifiers, Ui};

/// A key that belongs to somebody, with those of the eight ways to hold Ctrl, Shift and Alt.
#[derive(Clone, Copy, Debug)]
struct Named {
    key: Key,
    ways: u8,
    /// Also in the next pass, whatever is said then ([`keep_typed`]).
    outlasts: bool,
}

impl Named {
    fn is(self, event: &Event) -> bool {
        matches!(event, Event::Key { key, modifiers, .. }
            if self.key == *key && self.ways & way(*modifiers) != 0)
    }
}

/// The presses named so far ([`keep`]).
#[derive(Clone, Debug, Default)]
struct Kept {
    pass: u64,
    now: Vec<Named>,
    before: Vec<Named>,
    /// What the page left to somebody in this pass and in the one before.
    left: Vec<Event>,
    left_before: Vec<Event>,
}

impl Kept {
    /// What was named two passes ago is no longer so.
    fn turn(&mut self, pass: u64) {
        if pass == self.pass {
            return;
        }
        std::mem::swap(&mut self.now, &mut self.before);
        std::mem::swap(&mut self.left, &mut self.left_before);
        self.now.clear();
        self.left.clear();
        if pass != self.pass + 1 {
            self.before.clear();
            self.left_before.clear();
        }
        self.pass = pass;
    }
}

/// The presses of a frame that are the page's ([`free`]).
pub struct Free {
    /// Those somebody named and nobody took ([`self`], Before the frame is drawn).
    given_back: Vec<Event>,
    named: Vec<Named>,
}

impl Free {
    /// Takes those of which `is_taken` says yes.
    pub fn take(&mut self, ctx: &Context, mut is_taken: impl FnMut(&Event) -> bool) {
        self.given_back.retain(|event| !is_taken(event));
        let is_named = |event: &Event| self.named.iter().any(|own| own.is(event));
        ctx.input_mut(|input| {
            input.events.retain(|event| is_named(event) || !is_taken(event));
        });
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
    with(ctx, |own| own.now.push(Named { key, ways, outlasts: false }));
}

/// The press of `key` belongs to the field that the user types in, also when it comes: egui lets go of a field
/// with it before anybody is asked.
pub fn keep_typed(ctx: &Context, key: Key) {
    with(ctx, |own| own.now.push(Named { key, ways: u8::MAX, outlasts: true }));
}

/// Takes the press of `key`, which belongs to who asks.
pub fn take(ctx: &Context, key: Key) -> bool {
    keep(ctx, key, |_| true);
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}

/// The same for either of two keys that do one thing.
pub fn take_either(ctx: &Context, [one, other]: [Key; 2]) -> bool {
    let (is_one, is_other) = (take(ctx, one), take(ctx, other));
    is_one || is_other
}

/// What has the focus as `id` takes the keys of `filter` itself: egui moves no focus with them, and a page
/// leaves them to it.
pub fn focused(ui: &Ui, id: Id, filter: EventFilter) {
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    keep_all(ui.ctx(), filter);
}

/// The presses of `filter` belong to who says so in this frame.
pub fn keep_all(ctx: &Context, filter: EventFilter) {
    let across = [Key::ArrowLeft, Key::ArrowRight].map(|key| (key, filter.horizontal_arrows));
    let down = [Key::ArrowUp, Key::ArrowDown].map(|key| (key, filter.vertical_arrows));
    let others = [(Key::Tab, filter.tab), (Key::Escape, filter.escape)];
    for (key, is_kept) in across.into_iter().chain(down).chain(others) {
        if is_kept {
            keep(ctx, key, |_| true);
        }
    }
}

/// What the page may take in this frame; it asks once, before it is drawn.
pub fn free(ctx: &Context) -> Free {
    let is_press = |event: &&Event| matches!(event, Event::Key { pressed: true, .. });
    let pressed: Vec<_> =
        ctx.input(|input| input.events.iter().filter(is_press).cloned().collect());
    let (free, is_left) = with(ctx, |own| {
        let named: Vec<_> = own.now.iter().chain(&own.before).copied().collect();
        let is_named = |all: &[Named], event: &Event| all.iter().any(|own| own.is(event));
        let mut given_back = std::mem::take(&mut own.left_before);
        given_back.retain(|event| !is_named(&own.before, event));
        let lasting: Vec<_> = named.iter().filter(|own| own.outlasts).copied().collect();
        let is_left = |event: &Event| is_named(&named, event) && !is_named(&lasting, event);
        own.left = pressed.into_iter().filter(is_left).collect();
        (Free { given_back, named }, !own.left.is_empty())
    });
    if is_left {
        ctx.request_repaint();
    }
    free
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Right, with nothing held.
    const RIGHT: Modifiers = Modifiers::NONE;

    /// With what Right was held as a page takes it, in a frame in which it is pressed with `held` and `draw`
    /// draws what stands on the page.
    fn taken(ctx: &Context, held: &[Modifiers], draw: &dyn Fn(&Context)) -> Vec<Modifiers> {
        let press = |modifiers: &Modifiers| Event::Key {
            key: Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: *modifiers,
        };
        let events = held.iter().map(press).collect();
        let mut taken = Vec::new();
        let input = egui::RawInput { events, ..egui::RawInput::default() };
        let mut output = ctx.run_ui(input, |ui| {
            free(ui.ctx()).take(ui.ctx(), |event| {
                if let Event::Key { modifiers, .. } = event {
                    taken.push(*modifiers);
                }
                true
            });
            draw(ui.ctx());
        });
        output.textures_delta.clear();
        taken
    }

    #[test]
    fn a_key_belongs_to_whoever_names_it_as_it_is_held() {
        let ctx = Context::default();
        let names = |ctx: &Context| keep(ctx, Key::ArrowRight, |held| !held.alt);
        assert_eq!(taken(&ctx, &[RIGHT], &names), [RIGHT], "nobody has named it yet");
        assert_eq!(taken(&ctx, &[RIGHT, Modifiers::ALT], &names), [Modifiers::ALT]);
        assert_eq!(taken(&ctx, &[], &names), [], "whoever names it has it");
    }

    /// Regression: a control that was gone held its keys for one more frame, and the press was lost.
    #[test]
    fn a_press_left_to_what_is_gone_comes_back() {
        let ctx = Context::default();
        let nothing = |_: &Context| {};
        taken(&ctx, &[], &|ctx| keep(ctx, Key::ArrowRight, |_| true));
        assert_eq!(taken(&ctx, &[RIGHT], &nothing), []);
        assert_eq!(taken(&ctx, &[], &nothing), [RIGHT]);
        assert_eq!(taken(&ctx, &[], &nothing), [], "once");
        // One that egui took the focus from with this very press.
        taken(&ctx, &[], &|ctx| keep_typed(ctx, Key::ArrowRight));
        assert_eq!(taken(&ctx, &[RIGHT], &nothing), []);
        assert_eq!(taken(&ctx, &[], &nothing), []);
    }
}
