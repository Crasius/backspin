//! Where the user is and where Back and Forward lead (UI-09): the library, the app's home, and
//! Settings at one of its seven sections, a bounded history of them, and the gestures that move
//! through it (Alt+Left and Alt+Right, mouse buttons 4 and 5, Ctrl+1 for the library, Ctrl+, for
//! Settings at the section shown last). The library head's gear and the settings sidebar's sections
//! and "Back to clips" open pages too (`frame`, `frame::sidebar`).
//!
//! The Viewer and Trim are the clip stage (`stage`): the Viewer an overlay over the library, Trim a
//! page over it. Neither is a history entry, and Back, Escape, the Viewer's Close and its scrim
//! lead to the library with the keyboard focus it had (UI-13).
//!
//! # Add-ons
//! The settings' sidebar ends with Add-ons, the list of the installed add-ons
//! ([`Page::Addons`], `addons::ui::list`), and under it one item per page an add-on that runs
//! brings into the settings ([`Page::Addon`], `addons::ui::page`). They are history entries like
//! the sections.
//!
//! # Settings sections
//! Each [`Section`] is one of ui-settings' eight pages; Back and Forward come back to a page where
//! the user left it (each page keeps its scroll offset). "Edit presets…" in an Export menu opens
//! `Page::Settings(ui_settings::open_export(..))`, Export with that preset chosen, as a history
//! entry like a sidebar item.
//!
//! A game's page on Games and the overlay editor stand in a section's place and are no history
//! entries either: Back leaves them first, the editor for the page it opened from and a game's
//! page for the gallery, as their ways back do (`ui_settings::SettingsPage::back`).
//!
//! Each page is one object for the app's lifetime and is drawn in a part of the frame of its own,
//! so it keeps its scroll offset while another shows. Moving through the history moves no
//! keyboard focus.

use egui::{Context, Key, KeyboardShortcut, Modifiers, PointerButton};
use ui_theme::surfaces;

use super::host::Slot;

/// Entries kept; the oldest go first (our own bound).
const MAX_ENTRIES: usize = 64;

/// The settings sidebar's sections, top to bottom: ui-settings' pages.
pub use ui_settings::Page as Section;

/// The pages of the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// The library, the app's home.
    Library,
    Settings(Section),
    /// The Add-ons page (module doc, Add-ons).
    Addons,
    /// An add-on's page in the settings: the add-on at this place of the host's list
    /// (`Addons::listed`).
    Addon(usize),
    /// An add-on's page in the navigation (`host::pages`).
    Own(Slot),
    /// An add-on's page in the settings (`host::pages`).
    OwnSettings(Slot),
    /// One add-on: what it adds, may do and needs (`host::details`).
    OneAddon(Slot),
}

/// The pages visited, oldest first, and the one shown.
#[derive(Debug)]
pub struct History {
    entries: Vec<Page>,
    at: usize,
}

impl History {
    pub fn new(start: Page) -> Self {
        Self { entries: vec![start], at: 0 }
    }

    pub fn current(&self) -> Page {
        self.entries[self.at]
    }

    /// Opens `page` after the current entry; the entries ahead go. Opening the page shown
    /// changes nothing.
    pub fn open(&mut self, page: Page) {
        if page == self.current() {
            return;
        }
        self.entries.truncate(self.at + 1);
        self.entries.push(page);
        if self.entries.len() > MAX_ENTRIES {
            self.entries.remove(0);
        }
        self.at = self.entries.len() - 1;
    }

    /// The entry before; `None` at the first.
    pub fn back(&mut self) -> Option<Page> {
        self.at = self.at.checked_sub(1)?;
        Some(self.current())
    }

    /// The entry after; `None` at the last.
    pub fn forward(&mut self) -> Option<Page> {
        if self.at + 1 >= self.entries.len() {
            return None;
        }
        self.at += 1;
        Some(self.current())
    }

    /// The add-on at `at` of the host's list is gone: its page leaves the history, and the pages of
    /// the add-ons behind it move up with the list. The page shown is not one of them.
    pub fn forget_addon(&mut self, at: usize) {
        let is_its = |page: &Page| *page == Page::Addon(at);
        self.at -= self.entries[..self.at].iter().filter(|page| is_its(page)).count();
        self.entries.retain(|page| !is_its(page));
        for page in &mut self.entries {
            if let Page::Addon(place) = page
                && *place > at
            {
                *place -= 1;
            }
        }
    }

    /// Carries out the user's `choice`.
    pub fn go(&mut self, choice: Move) {
        match choice {
            Move::Back => {
                self.back();
            }
            Move::Forward => {
                self.forward();
            }
            Move::Open(page) => self.open(page),
        }
    }
}

/// A move the user asked for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Back,
    Forward,
    /// The gear, a sidebar item, "Back to clips", Ctrl+1 or Ctrl+,.
    Open(Page),
}

const BACK: KeyboardShortcut = KeyboardShortcut::new(Modifiers::ALT, Key::ArrowLeft);
const FORWARD: KeyboardShortcut = KeyboardShortcut::new(Modifiers::ALT, Key::ArrowRight);
const LIBRARY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num1);
const SETTINGS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma);

/// Takes this frame's navigation keys and mouse buttons; at most one move. Ctrl+, opens Settings
/// at `section`, the one shown last. A listening hotkey field gets them all instead: it binds
/// Mouse 4 or Alt+Left rather than the page going back.
pub fn read_input(ctx: &Context, section: Section) -> Option<Move> {
    if surfaces::capture_listens(ctx) {
        return None;
    }
    ctx.input_mut(|input| {
        let back =
            input.consume_shortcut(&BACK) || input.pointer.button_pressed(PointerButton::Extra1);
        let forward =
            input.consume_shortcut(&FORWARD) || input.pointer.button_pressed(PointerButton::Extra2);
        let settings = input.consume_shortcut(&SETTINGS).then_some(Page::Settings(section));
        let library = input.consume_shortcut(&LIBRARY).then_some(Page::Library);
        if back {
            Some(Move::Back)
        } else if forward {
            Some(Move::Forward)
        } else {
            settings.or(library).map(Move::Open)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{History, MAX_ENTRIES, Move, Page, Section};

    #[test]
    fn back_and_forward_walk_the_entries_and_a_new_page_drops_the_ones_ahead() {
        let mut history = History::new(Page::Library);
        assert_eq!(history.back(), None, "the first entry has nothing before it");
        history.go(Move::Open(Page::Settings(Section::Games)));
        history.go(Move::Open(Page::Settings(Section::Recording)));
        assert_eq!(history.back(), Some(Page::Settings(Section::Games)));
        assert_eq!(history.back(), Some(Page::Library));
        assert_eq!(history.forward(), Some(Page::Settings(Section::Games)));
        history.go(Move::Open(Page::Settings(Section::Games)));
        assert_eq!(
            history.current(),
            Page::Settings(Section::Games),
            "the page shown opens nothing new"
        );
        assert_eq!(
            history.forward(),
            Some(Page::Settings(Section::Recording)),
            "and keeps what lies ahead"
        );
        history.back();
        history.go(Move::Open(Page::Library));
        assert_eq!(history.forward(), None, "a new page drops the entries ahead");
    }

    #[test]
    fn an_uninstalled_add_on_leaves_the_history_and_the_others_move_up() {
        let mut history = History::new(Page::Library);
        for page in [Page::Addon(0), Page::Addon(2), Page::Addon(1), Page::Addons, Page::Addon(2)] {
            history.open(page);
        }
        history.back();
        history.forget_addon(1);
        assert_eq!(history.current(), Page::Addons);
        assert_eq!(history.forward(), Some(Page::Addon(1)), "the third is the second now");
        history.back();
        assert_eq!(history.back(), Some(Page::Addon(1)));
        assert_eq!(history.back(), Some(Page::Addon(0)));
    }

    #[test]
    fn the_history_keeps_its_newest_entries() {
        let mut history = History::new(Page::Library);
        for _ in 0..MAX_ENTRIES {
            history.open(Page::Settings(Section::Audio));
            history.open(Page::Library);
        }
        let mut steps = 0;
        while history.back().is_some() {
            steps += 1;
        }
        assert_eq!(steps, MAX_ENTRIES - 1);
    }
}
