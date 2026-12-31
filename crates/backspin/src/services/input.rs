//! The mouse and the keys of a clip, for a layer over its picture ([`crate::Setup::overlay`]).
//!
//! ```ignore
//! app.may(Permission::Input, "to draw your keys over the clip");
//! app.overlay("keys", "Keys", Self::paint);
//!
//! fn paint(&self, clip: &Clip, frame: &Frame) -> Drawing {
//!     let Some(input) = input::between(clip, frame.at - secs(1), frame.at) else {
//!         return Drawing::default();                        // a clip without recorded input
//!     };
//!     ..
//! }
//! ```
//!
//! A layer is painted many frames at a time, and each looks back over nearly the same stretch.
//! So [`between`] keeps the last stretch and asks for a longer one than it was asked for: a second
//! of frames costs one question. What it gives may begin earlier and end later than asked.

use std::cell::RefCell;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Span, secs};
use backspin_contract::op::{Answer, Question};

pub use backspin_contract::input::{
    About, Buttons, Depth, Input, Key, LEAD, Moved, Press, Pressed, Start,
};

use crate::{inject, run};

/// How much more than asked for is fetched, for the frames that follow.
const AHEAD: Span = secs(1);

/// The clip the add-on looked at last.
#[derive(Default)]
struct Held {
    about: RefCell<Option<(ClipId, Option<Rc<About>>)>>,
    /// With the time it was asked from: a recording that began later has nothing before.
    input: RefCell<Option<(ClipId, Span, Rc<Input>)>>,
}

/// What was recorded of a clip's input; nothing when none was, or without
/// [`Permission::Input`](backspin_contract::package::Permission::Input).
pub fn about(clip: &Clip) -> Option<Rc<About>> {
    let held = inject::<Held>();
    if let Some((id, about)) = &*held.about.borrow()
        && *id == clip.id
    {
        return about.clone();
    }
    let Answer::AboutInput(about) = run::ask(Question::AboutInput(clip.id)) else { return None };
    let about = about.map(|about| Rc::new(*about));
    held.about.replace(Some((clip.id, about.clone())));
    about
}

/// The input of a clip in at least this stretch, both ends with it; nothing when none was recorded.
pub fn between(clip: &Clip, from: Span, to: Span) -> Option<Rc<Input>> {
    let from = Span(from.0.max(-LEAD.0));
    let held = inject::<Held>();
    if let Some((id, asked, input)) = &*held.input.borrow()
        && *id == clip.id
        && *asked <= from
        && input.to > to
    {
        return Some(Rc::clone(input));
    }
    let question = Question::Input { clip: clip.id, from, to: to + AHEAD };
    let Answer::Input(Some(input)) = run::ask(question) else { return None };
    let input = Rc::new(*input);
    held.input.replace(Some((clip.id, from, Rc::clone(&input))));
    Some(input)
}

/// Clips changed: one that was cut has another beginning.
pub(crate) fn forget() {
    if let Some(held) = run::injected::<Held>() {
        held.about.take();
        held.input.take();
    }
}
