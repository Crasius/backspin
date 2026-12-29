//! The lines of the log.

use backspin_contract::message::{FromAddon, Level};

use super::{say, with};

/// So many warnings are remembered; with one more it forgets them and says each once again.
const MOST_WARNED: usize = 256;

/// A warning about `what`, the first time only.
pub(crate) fn warn_once(what: &str, text: &str) {
    say_once(Level::Warning, what, text);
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
