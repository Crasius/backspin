//! The stage's keys as a pure map from a key press to a [`Command`], for the Viewer and for Trim.
//!
//! A single key fires only with no modifier held, and Shift+Left/Right only with Shift alone, the
//! rule of `ui_theme::keys::consume_plain` (UI-01): Alt+J, Ctrl+I or Ctrl+Shift+Left stay
//! for the shortcuts that own them. What has the keyboard decides the rest ([`Focus`]):
//! - a text field (the Name field, a new tag) takes every key, letters are text;
//! - a slider (a track's volume, the listening volume) keeps the arrows;
//! - a button keeps Enter, which presses it (UI-02). Space plays and pauses even there, as an
//!   exception to UI-02.
//!
//! # The Viewer's keys
//! Left and Right open the previous and next clip, Shift+Left and Shift+Right seek
//! [`SEEK_SECONDS`], "," and "." step one frame back and on, J and L go to the previous and next
//! moment, Space plays and pauses, F adds the clip to the favourites or takes it out, Delete asks
//! to delete it, E opens Trim, F2 puts the keyboard in the Name field, Escape leaves full screen or
//! goes back to the library. Up, Down and M set the listening volume, "<" and ">" step the speed
//! ([`typed`]). T shows or hides the clip's input overlay on both pages. X opens the Export list on
//! both pages and in full screen; a digit then picks a preset in it, the list's own keys.
//!
//! # Trim's keys
//! I and O set the start and the end at the frame on screen, Enter saves the kept part as a new
//! clip, "," and "." step one frame and Shift+Left and Shift+Right one second (the points stand on
//! frames), Left and Right open the previous and next clip as in the Viewer (the unsaved points
//! stay with their clip, UW-07), J and L go to the moments, Space plays the kept part, F is the
//! favourite, Escape gives up a drag and then goes back to the Viewer. Up, Down, M, "<" and ">" as
//! in the Viewer. Delete, E and F2 have no button in Trim and do nothing there.
//!
//! # Full screen
//! The Viewer in full screen adds I and O, which go to Trim and set their point
//! ([`viewer_command`]); "?" opens the sheet of every key on both pages ([`typed`]), whose
//! rows are `super::sheet`'s.
//!
//! "<", ">" and "?" are matched as the characters typed, not as keys: on a German layout "<" and
//! ">" sit on one key of their own, Shift+Comma types ";" there, "?" is Shift+ß, and egui names no
//! key for any of them.

use egui::{Key, Modifiers};

/// What a key asks the stage to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Space.
    TogglePlay,
    /// "," and ".": this many frames.
    Step(i64),
    /// Shift+Left and Shift+Right: this many seconds.
    Jump(i64),
    /// J.
    PreviousMoment,
    /// L.
    NextMoment,
    /// I.
    SetIn,
    /// O.
    SetOut,
    /// Enter in Trim: "Save as new clip".
    Save,
    /// Delete: ask to delete the clip.
    Delete,
    /// F2: the Name field takes the keyboard.
    Rename,
    /// F: into the favourites or out of them.
    Favourite,
    /// E: Trim on the same clip.
    Trim,
    /// Escape (module doc).
    Escape,
    /// Left: open the previous clip in the library's order.
    Previous,
    /// Right: open the next clip.
    Next,
    /// Up and Down: the listening volume one step up or down.
    Volume(i8),
    /// M: mute or unmute what the user hears.
    Mute,
    /// ">": the next faster speed.
    Faster,
    /// "<": the next slower speed.
    Slower,
    /// "?": the sheet of every key.
    Keys,
    /// T: the clip's input overlay on or off; nothing on a clip without input data.
    Overlay,
    /// C in the Viewer: the library's quick add of collections for the clip.
    Collect,
    /// X: the Export list of presets.
    Export,
}

/// How far the Viewer's Shift+Left and Shift+Right seek, as the web's video players do.
pub const SEEK_SECONDS: i64 = 5;

/// What has the keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Nothing,
    Button,
    Slider,
    Text,
}

/// The Viewer's command of `key` pressed with `modifiers` while `focus` has the keyboard (module
/// doc, The Viewer's keys).
pub fn viewer_command(key: Key, modifiers: Modifiers, focus: Focus) -> Option<Command> {
    if focus == Focus::Text {
        return None;
    }
    let arrows_free = focus != Focus::Slider;
    if let Some(command) = arrows(key, modifiers, arrows_free) {
        return Some(match command {
            Arrow::Plain(-1) => Command::Previous,
            Arrow::Plain(_) => Command::Next,
            Arrow::Shift(sign) => Command::Jump(sign * SEEK_SECONDS),
        });
    }
    if !modifiers.is_none() {
        return None;
    }
    shared(key, arrows_free).or(match key {
        // A focused control that keeps the arrows keeps Delete too: on a cap inside the keys
        // it hides the cap.
        Key::Delete if arrows_free => Some(Command::Delete),
        Key::F2 => Some(Command::Rename),
        Key::E => Some(Command::Trim),
        Key::C => Some(Command::Collect),
        Key::I => Some(Command::SetIn),
        Key::O => Some(Command::SetOut),
        Key::Enter if focus != Focus::Button => Some(Command::Save),
        _ => None,
    })
}

/// Trim's command of `key` pressed with `modifiers` while `focus` has the keyboard (module doc,
/// Trim's keys).
pub fn trim_command(key: Key, modifiers: Modifiers, focus: Focus) -> Option<Command> {
    if focus == Focus::Text {
        return None;
    }
    let arrows_free = focus != Focus::Slider;
    if let Some(command) = arrows(key, modifiers, arrows_free) {
        return Some(match command {
            Arrow::Plain(-1) => Command::Previous,
            Arrow::Plain(_) => Command::Next,
            Arrow::Shift(sign) => Command::Jump(sign),
        });
    }
    if !modifiers.is_none() {
        return None;
    }
    shared(key, arrows_free).or(match key {
        Key::I => Some(Command::SetIn),
        Key::O => Some(Command::SetOut),
        Key::Enter if focus != Focus::Button => Some(Command::Save),
        _ => None,
    })
}

/// The command of the characters `text` typed while `focus` has the keyboard: "<" and ">" step
/// the speed, "?" opens the sheet of every key (module doc).
pub fn typed(text: &str, focus: Focus) -> Option<Command> {
    match text {
        _ if focus == Focus::Text => None,
        "<" => Some(Command::Slower),
        ">" => Some(Command::Faster),
        "?" => Some(Command::Keys),
        _ => None,
    }
}

/// A Left or Right press: plain or with Shift alone, and its direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrow {
    Plain(i64),
    Shift(i64),
}

fn arrows(key: Key, modifiers: Modifiers, arrows_free: bool) -> Option<Arrow> {
    let sign = match key {
        Key::ArrowLeft => -1,
        Key::ArrowRight => 1,
        _ => return None,
    };
    if !arrows_free {
        return None;
    }
    if modifiers.is_none() {
        Some(Arrow::Plain(sign))
    } else if modifiers == Modifiers::SHIFT {
        Some(Arrow::Shift(sign))
    } else {
        None
    }
}

/// The plain keys both pages answer alike.
fn shared(key: Key, arrows_free: bool) -> Option<Command> {
    match key {
        Key::ArrowUp | Key::ArrowDown if arrows_free => {
            Some(Command::Volume(if key == Key::ArrowUp { 1 } else { -1 }))
        }
        Key::Space => Some(Command::TogglePlay),
        Key::Comma => Some(Command::Step(-1)),
        Key::Period => Some(Command::Step(1)),
        Key::J => Some(Command::PreviousMoment),
        Key::L => Some(Command::NextMoment),
        Key::F => Some(Command::Favourite),
        Key::M => Some(Command::Mute),
        Key::T => Some(Command::Overlay),
        Key::X => Some(Command::Export),
        Key::Escape => Some(Command::Escape),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_typed_angle_brackets_step_the_speed_except_in_a_text_field() {
        assert_eq!(typed(">", Focus::Nothing), Some(Command::Faster));
        assert_eq!(typed("<", Focus::Button), Some(Command::Slower));
        assert_eq!(typed("<", Focus::Slider), Some(Command::Slower));
        assert_eq!(typed(">", Focus::Text), None);
        assert_eq!(typed("j", Focus::Nothing), None, "letters are keys, not typed commands");
        assert_eq!(typed("?", Focus::Button), Some(Command::Keys));
        assert_eq!(typed("?", Focus::Text), None);
    }

    #[test]
    fn the_viewer_supports_i_and_o_in_both_window_sizes() {
        let key = |key, modifiers, focus| viewer_command(key, modifiers, focus);
        assert_eq!(key(Key::I, Modifiers::NONE, Focus::Nothing), Some(Command::SetIn));
        assert_eq!(key(Key::O, Modifiers::NONE, Focus::Button), Some(Command::SetOut));
        assert_eq!(key(Key::E, Modifiers::NONE, Focus::Nothing), Some(Command::Trim));
        assert_eq!(key(Key::I, Modifiers::CTRL, Focus::Nothing), None);
        assert_eq!(key(Key::O, Modifiers::NONE, Focus::Text), None);
    }

    #[test]
    fn the_viewers_keys_are_the_keys_boards_in_the_app_card() {
        let key = |key, modifiers| viewer_command(key, modifiers, Focus::Nothing);
        assert_eq!(key(Key::ArrowLeft, Modifiers::NONE), Some(Command::Previous));
        assert_eq!(key(Key::ArrowRight, Modifiers::NONE), Some(Command::Next));
        assert_eq!(key(Key::ArrowLeft, Modifiers::SHIFT), Some(Command::Jump(-5)));
        assert_eq!(key(Key::ArrowRight, Modifiers::SHIFT), Some(Command::Jump(5)));
        assert_eq!(key(Key::Comma, Modifiers::NONE), Some(Command::Step(-1)));
        assert_eq!(key(Key::Period, Modifiers::NONE), Some(Command::Step(1)));
        assert_eq!(key(Key::Comma, Modifiers::SHIFT), None, "Shift+Comma types another sign");
        assert_eq!(key(Key::J, Modifiers::NONE), Some(Command::PreviousMoment));
        assert_eq!(key(Key::L, Modifiers::NONE), Some(Command::NextMoment));
        assert_eq!(key(Key::Space, Modifiers::NONE), Some(Command::TogglePlay));
        assert_eq!(key(Key::F, Modifiers::NONE), Some(Command::Favourite));
        assert_eq!(key(Key::Delete, Modifiers::NONE), Some(Command::Delete));
        assert_eq!(key(Key::E, Modifiers::NONE), Some(Command::Trim));
        assert_eq!(key(Key::F2, Modifiers::NONE), Some(Command::Rename));
        assert_eq!(key(Key::C, Modifiers::NONE), Some(Command::Collect));
        assert_eq!(key(Key::X, Modifiers::NONE), Some(Command::Export));
        assert_eq!(key(Key::X, Modifiers::CTRL), None, "Ctrl+X stays the system's");
        assert_eq!(key(Key::C, Modifiers::CTRL), None, "Ctrl+C copies the file");
        assert_eq!(key(Key::Escape, Modifiers::NONE), Some(Command::Escape));
        assert_eq!(key(Key::Enter, Modifiers::NONE), Some(Command::Save));
        assert_eq!(key(Key::K, Modifiers::NONE), None);
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(key(Key::ArrowLeft, ctrl_shift), None);
        assert_eq!(key(Key::ArrowLeft, Modifiers::ALT), None);
        assert_eq!(key(Key::F, Modifiers::CTRL), None);
        assert_eq!(key(Key::Delete, Modifiers::SHIFT), None);
    }

    #[test]
    fn trims_keys_set_the_points_step_frames_open_the_neighbours_and_save_on_enter() {
        let key = |key, modifiers, focus| trim_command(key, modifiers, focus);
        assert_eq!(key(Key::I, Modifiers::NONE, Focus::Nothing), Some(Command::SetIn));
        assert_eq!(key(Key::O, Modifiers::NONE, Focus::Slider), Some(Command::SetOut));
        assert_eq!(key(Key::Enter, Modifiers::NONE, Focus::Nothing), Some(Command::Save));
        assert_eq!(key(Key::Enter, Modifiers::NONE, Focus::Button), None, "Enter presses it");
        assert_eq!(key(Key::Comma, Modifiers::NONE, Focus::Nothing), Some(Command::Step(-1)));
        assert_eq!(key(Key::Period, Modifiers::NONE, Focus::Slider), Some(Command::Step(1)));
        assert_eq!(key(Key::ArrowLeft, Modifiers::NONE, Focus::Nothing), Some(Command::Previous));
        assert_eq!(key(Key::ArrowRight, Modifiers::NONE, Focus::Button), Some(Command::Next));
        assert_eq!(key(Key::ArrowRight, Modifiers::SHIFT, Focus::Button), Some(Command::Jump(1)));
        assert_eq!(key(Key::ArrowRight, Modifiers::NONE, Focus::Slider), None);
        assert_eq!(key(Key::F, Modifiers::NONE, Focus::Nothing), Some(Command::Favourite));
        assert_eq!(key(Key::X, Modifiers::NONE, Focus::Button), Some(Command::Export));
        for viewer_only in [Key::Delete, Key::E, Key::F2, Key::C] {
            assert_eq!(key(viewer_only, Modifiers::NONE, Focus::Nothing), None, "{viewer_only:?}");
        }
        assert_eq!(key(Key::I, Modifiers::CTRL, Focus::Nothing), None);
    }

    #[test]
    fn a_text_field_takes_every_key_and_a_slider_keeps_the_arrows() {
        let typed =
            [Key::Space, Key::F, Key::J, Key::ArrowLeft, Key::Delete, Key::Escape, Key::I, Key::X];
        for key in typed {
            assert_eq!(viewer_command(key, Modifiers::NONE, Focus::Text), None, "{key:?}");
            assert_eq!(trim_command(key, Modifiers::NONE, Focus::Text), None, "{key:?}");
        }
        let slider = |key| viewer_command(key, Modifiers::NONE, Focus::Slider);
        assert_eq!(slider(Key::ArrowLeft), None);
        assert_eq!(slider(Key::ArrowUp), None);
        assert_eq!(slider(Key::Space), Some(Command::TogglePlay));
        assert_eq!(slider(Key::Delete), None, "a cap inside the keys keeps Delete");
        let volume = |key| viewer_command(key, Modifiers::NONE, Focus::Button);
        assert_eq!(volume(Key::ArrowUp), Some(Command::Volume(1)));
        assert_eq!(volume(Key::ArrowDown), Some(Command::Volume(-1)));
        assert_eq!(volume(Key::M), Some(Command::Mute));
    }
}
