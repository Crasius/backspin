//! The lines of the log.

use std::panic::Location;

use backspin_contract::message::{FromAddon, Level};
use backspin_contract::name_of;
use backspin_contract::view::Kind;

use super::{say, with};

/// So many warnings are remembered; with one more it forgets them and says each once again.
const MOST_WARNED: usize = 256;

/// A warning about `what`, the first time only.
pub(crate) fn warn_once(what: &str, text: &str) {
    say_once(Level::Warning, what, text);
}

/// Says to the developer that a word does nothing on a view of this kind, and what it is for.
pub(crate) fn misused(word: &str, kind: &Kind, fits: &str, at: &Location<'_>) {
    let kind = name_of(kind).to_lowercase();
    let text = format!("does nothing on `{kind}` ({at}). It is for {fits}.");
    say_once(Level::Error, &format!(".{word}(..)"), &text);
}

/// The same for a word that is said to a `component` and belongs to something in it.
pub(crate) fn misused_outside(word: &str, component: &str, at: &Location<'_>) {
    let text = format!(
        "does nothing on `{component}` ({at}): what stands in a component is its own. Give it an \
         input for that."
    );
    say_once(Level::Error, &format!(".{word}(..)"), &text);
}

/// Says to the developer that a flag cannot be flipped there.
pub(crate) fn out_of_place(at: &Location<'_>) {
    let text = "happens in the app, on a click, a gesture or an entry of a menu, and not here";
    say_once(Level::Error, &format!("`.flip()` at {at}"), text);
}

pub(crate) fn say_once(level: Level, what: &str, text: &str) {
    let is_new = with(|own| {
        let mut warned = own.warned.borrow_mut();
        if warned.len() >= MOST_WARNED && !warned.contains(what) {
            warned.clear();
        }
        warned.insert(what.to_owned())
    });
    if is_new {
        log(level, format!("`{what}` {text}"));
    }
}

pub(crate) fn log(level: Level, text: impl Into<String>) {
    say(FromAddon::Log { level, text: text.into() });
}
