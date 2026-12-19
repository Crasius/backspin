//! The keys sheet's rows (the full-screen player's, opened by "?"): three groups of what a key does
//! and the keys that do it. Each row names its presses, not only their caps, and the test below
//! sends every press through the stage's own key maps (`super::keys`), so a row cannot promise a
//! key the stage does not answer, and every command has its row.
//!
//! Beside the common keys the rows hold these: E opens Trim, F2 renames, T shows or hides the input
//! overlay, C adds the clip to collections, X opens the Export list.

use egui::Key;

/// One key press of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// A key alone.
    Key(Key),
    /// A key with Shift.
    Shift(Key),
    /// A character typed ("<", ">", "?"; `keys` module doc).
    Typed(&'static str),
}

impl Press {
    /// The words on its cap: the arrows by name ("Left"), which the key face draws as arrows.
    pub fn cap(self) -> &'static str {
        match self {
            Self::Typed(text) => text,
            Self::Key(key) | Self::Shift(key) => match key {
                Key::ArrowLeft => "Left",
                Key::ArrowRight => "Right",
                Key::ArrowUp => "Up",
                Key::ArrowDown => "Down",
                Key::Comma => ",",
                Key::Period => ".",
                Key::Delete => "Del",
                Key::Escape => "Esc",
                other => other.name(),
            },
        }
    }

    pub fn has_shift(self) -> bool {
        matches!(self, Self::Shift(_))
    }
}

/// What a key does and the keys that do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: &'static str,
    pub presses: &'static [Press],
}

/// A column of the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: &'static str,
    pub rows: &'static [Row],
}

const fn row(label: &'static str, presses: &'static [Press]) -> Row {
    Row { label, presses }
}

/// The sheet, column by column (module doc).
pub const SHEET: [Group; 3] = [
    Group {
        title: "Watch",
        rows: &[
            row("Play or pause", &[Press::Key(Key::Space)]),
            row("One frame back or on", &[Press::Key(Key::Comma), Press::Key(Key::Period)]),
            row("5 s back or on", &[Press::Shift(Key::ArrowLeft), Press::Shift(Key::ArrowRight)]),
            row("Slower or faster", &[Press::Typed("<"), Press::Typed(">")]),
            row("Quieter or louder", &[Press::Key(Key::ArrowDown), Press::Key(Key::ArrowUp)]),
            row("Mute", &[Press::Key(Key::M)]),
        ],
    },
    Group {
        title: "Moments and clips",
        rows: &[
            row("Previous or next moment", &[Press::Key(Key::J), Press::Key(Key::L)]),
            row(
                "Previous or next clip",
                &[Press::Key(Key::ArrowLeft), Press::Key(Key::ArrowRight)],
            ),
            row("Favourite", &[Press::Key(Key::F)]),
            row("Rename", &[Press::Key(Key::F2)]),
            row("Add to collection", &[Press::Key(Key::C)]),
            row("Delete the clip", &[Press::Key(Key::Delete)]),
        ],
    },
    Group {
        title: "Trim and view",
        rows: &[
            row("Trim", &[Press::Key(Key::E)]),
            row("Set start or end", &[Press::Key(Key::I), Press::Key(Key::O)]),
            row("Save as new clip", &[Press::Key(Key::Enter)]),
            row("Export", &[Press::Key(Key::X)]),
            row("Input overlay", &[Press::Key(Key::T)]),
            row("Close a popup, leave full screen", &[Press::Key(Key::Escape)]),
            row("Show these keys", &[Press::Typed("?")]),
        ],
    },
];

#[cfg(test)]
mod tests {
    use egui::Modifiers;

    use super::*;
    use crate::logic::keys::{self, Command, Focus};

    /// What the stage does with `press` on the full-screen Viewer, else in Trim.
    fn command(press: Press) -> Option<Command> {
        let (key, modifiers) = match press {
            Press::Typed(text) => return keys::typed(text, Focus::Nothing),
            Press::Key(key) => (key, Modifiers::NONE),
            Press::Shift(key) => (key, Modifiers::SHIFT),
        };
        keys::viewer_command(key, modifiers, Focus::Nothing)
            .or_else(|| keys::trim_command(key, modifiers, Focus::Nothing))
    }

    #[test]
    fn every_press_on_the_sheet_is_a_key_the_stage_answers() {
        for group in SHEET {
            for row in group.rows {
                for press in row.presses {
                    assert!(command(*press).is_some(), "{}: {press:?}", row.label);
                }
            }
        }
    }

    #[test]
    fn every_command_has_its_row() {
        let on_sheet: Vec<Command> = SHEET
            .iter()
            .flat_map(|group| group.rows.iter())
            .flat_map(|row| row.presses.iter())
            .filter_map(|press| command(*press))
            .collect();
        let every = [
            Command::TogglePlay,
            Command::Step(-1),
            Command::Step(1),
            Command::Jump(-keys::SEEK_SECONDS),
            Command::Jump(keys::SEEK_SECONDS),
            Command::PreviousMoment,
            Command::NextMoment,
            Command::SetIn,
            Command::SetOut,
            Command::Save,
            Command::Delete,
            Command::Rename,
            Command::Favourite,
            Command::Trim,
            Command::Escape,
            Command::Previous,
            Command::Next,
            Command::Volume(1),
            Command::Volume(-1),
            Command::Mute,
            Command::Faster,
            Command::Slower,
            Command::Keys,
            Command::Overlay,
            Command::Collect,
            Command::Export,
        ];
        for command in every {
            // A new command fails to compile here until it is in the list above.
            match command {
                Command::TogglePlay
                | Command::Step(_)
                | Command::Jump(_)
                | Command::PreviousMoment
                | Command::NextMoment
                | Command::SetIn
                | Command::SetOut
                | Command::Save
                | Command::Delete
                | Command::Rename
                | Command::Favourite
                | Command::Trim
                | Command::Escape
                | Command::Previous
                | Command::Next
                | Command::Volume(_)
                | Command::Mute
                | Command::Faster
                | Command::Slower
                | Command::Keys
                | Command::Overlay
                | Command::Collect
                | Command::Export => {}
            }
            assert!(on_sheet.contains(&command), "{command:?} has no row");
        }
    }

    #[test]
    fn caps_name_the_arrows_for_the_key_face() {
        assert_eq!(Press::Shift(Key::ArrowLeft).cap(), "Left");
        assert!(Press::Shift(Key::ArrowLeft).has_shift());
        assert_eq!(Press::Key(Key::Delete).cap(), "Del");
        assert_eq!(Press::Key(Key::Escape).cap(), "Esc");
        assert_eq!(Press::Key(Key::Comma).cap(), ",");
        assert_eq!(Press::Typed("?").cap(), "?");
        assert_eq!(Press::Key(Key::F2).cap(), "F2");
    }
}
