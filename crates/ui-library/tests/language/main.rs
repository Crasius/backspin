//! The Clips page in another language: a switch while it stands ([`switch`]) and the layout audit
//! of its screens in German ([`audit`]), over the walkthroughs' world.
//!
//! The language is the whole process's, so these tests have a binary of their own and take turns
//! ([`German`]). Each module is `#[cfg(test)]` so the test exemptions in `clippy.toml` cover its
//! helpers too.

#[cfg(test)]
mod audit;
#[cfg(test)]
#[path = "../walkthrough/collections/file.rs"]
#[expect(dead_code, reason = "the walkthroughs' helpers; these tests only write the file")]
mod file;
#[cfg(test)]
#[path = "../walkthrough/held.rs"]
#[expect(dead_code, reason = "the walkthroughs' helpers; these tests hold no write")]
mod held;
#[cfg(test)]
#[path = "../walkthrough/host.rs"]
#[expect(dead_code, reason = "the walkthroughs' helpers; these tests have the one real add-on")]
mod host;
#[cfg(test)]
#[path = "../walkthrough/stage.rs"]
#[expect(dead_code, reason = "the walkthroughs' helpers; these tests look at no saved value")]
mod stage;
#[cfg(test)]
#[path = "../walkthrough/support.rs"]
#[expect(dead_code, reason = "the walkthroughs' helpers; these tests need the page alone")]
mod support;
#[cfg(test)]
mod switch;

#[cfg(test)]
use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(test)]
static TURN: Mutex<()> = Mutex::new(());

/// One test's turn at the process's language: English at its start and again at its end.
#[cfg(test)]
pub struct German {
    _turn: MutexGuard<'static, ()>,
}

#[cfg(test)]
impl German {
    pub fn turn() -> Self {
        Self { _turn: TURN.lock().unwrap_or_else(PoisonError::into_inner) }
    }

    pub fn speak() {
        bsp_i18n::set_language(&bsp_i18n::LANGUAGES[1]);
        assert_eq!(bsp_i18n::language().tag, "de");
    }

    pub fn speak_english() {
        bsp_i18n::set_language(&bsp_i18n::LANGUAGES[0]);
    }
}

#[cfg(test)]
impl Drop for German {
    fn drop(&mut self) {
        Self::speak_english();
    }
}
