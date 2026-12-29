//! The keys sheet's rows (the full-screen player's, opened by "?"): three groups of what a key does
//! and the keys that do it. Each row names its presses, not only their caps, and the test below
//! sends every press through the stage's own key maps (`super::keys`), so a row cannot promise a
//! key the stage does not answer, and every command has its row. The keys of add-ons
//! (`stage::viewer::added`) stand among the clip's, before Delete ([`ADDED_TO`]).
//!
//! Beside the common keys the rows hold these: E opens Trim, F2 renames, T shows or hides the input
//! overlay, X opens the Export list.

use bsp_i18n::{Text, t, text};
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
                // The widget knows these four by their English names and draws them as arrows.
                Key::ArrowLeft => "Left",
                Key::ArrowRight => "Right",
                Key::ArrowUp => "Up",
                Key::ArrowDown => "Down",
                Key::Comma => ",",
                Key::Period => ".",
                Key::Delete => t!("keys.delete"),
                Key::Escape => "Esc",
                Key::Space => t!("keys.space"),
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
    pub label: Text,
    pub presses: &'static [Press],
}

/// A column of the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: Text,
    pub rows: &'static [Row],
}

const fn row(label: Text, presses: &'static [Press]) -> Row {
    Row { label, presses }
}

/// The group of [`SHEET`] the add-ons' keys stand in, before its last row.
pub const ADDED_TO: usize = 1;

/// The sheet, column by column (module doc).
pub const SHEET: [Group; 3] = [
    Group {
        title: text!("sheet.watch"),
        rows: &[
            row(text!("sheet.play"), &[Press::Key(Key::Space)]),
            row(text!("sheet.frame"), &[Press::Key(Key::Comma), Press::Key(Key::Period)]),
            row(
                text!("sheet.five"),
                &[Press::Shift(Key::ArrowLeft), Press::Shift(Key::ArrowRight)],
            ),
            row(text!("sheet.speed"), &[Press::Typed("<"), Press::Typed(">")]),
            row(text!("sheet.volume"), &[Press::Key(Key::ArrowDown), Press::Key(Key::ArrowUp)]),
            row(text!("sheet.mute"), &[Press::Key(Key::M)]),
        ],
    },
    Group {
        title: text!("sheet.moments"),
        rows: &[
            row(text!("sheet.moment"), &[Press::Key(Key::J), Press::Key(Key::L)]),
            row(text!("sheet.clip"), &[Press::Key(Key::ArrowLeft), Press::Key(Key::ArrowRight)]),
            row(text!("sheet.favourite"), &[Press::Key(Key::F)]),
            row(text!("sheet.rename"), &[Press::Key(Key::F2)]),
            row(text!("sheet.delete"), &[Press::Key(Key::Delete)]),
        ],
    },
    Group {
        title: text!("sheet.trim_view"),
        rows: &[
            row(text!("sheet.trim"), &[Press::Key(Key::E)]),
            row(text!("sheet.ends"), &[Press::Key(Key::I), Press::Key(Key::O)]),
            row(text!("sheet.save"), &[Press::Key(Key::Enter)]),
            row(text!("sheet.export"), &[Press::Key(Key::X)]),
            row(text!("sheet.overlay"), &[Press::Key(Key::T)]),
            row(text!("sheet.close"), &[Press::Key(Key::Escape)]),
            row(text!("sheet.keys"), &[Press::Typed("?")]),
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
                | Command::Export => {}
            }
            assert!(on_sheet.contains(&command), "{command:?} has no row");
        }
    }
}
