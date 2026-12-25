//! A switch of the language (`bsp_i18n::set_language`) while the page stands: the one place that
//! notices it and says again what the page keeps in words. [`follow`] runs with every poll, which
//! the shell calls in every frame, and compares the language in use with the one the page's texts
//! were built in.
//!
//! Everything else the pages show is said when it is drawn, or kept as the message it is
//! (`bsp_i18n::Text`, `bsp_i18n::Kept`).

use bsp_i18n::language;

use crate::page::SettingsPage;

/// Says the kept words in the language in use, once after a switch (module doc).
pub(crate) fn follow(page: &mut SettingsPage) {
    if page.texts.language == language() {
        return;
    }
    page.refresh();
    page.messages.say_again(&page.draft);
    page.activity.say_again();
    page.game_settings.forget_words();
}
