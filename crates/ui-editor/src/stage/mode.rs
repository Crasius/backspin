//! Which page of the open clip the stage draws, where Trim goes back to, and the window's full
//! screen (module doc of [`super`], One stage, two pages).

use egui::{Context, ViewportCommand};

use super::{Editor, EditorAction};

/// The page of the open clip the stage draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The Viewer: watch the clip, its moments, sound and details.
    #[default]
    Viewer,
    /// Trim: set the start and the end, save them or a new clip.
    Trim,
}

/// What the picture showed in a frame, for the walkthroughs that time a switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    /// The skeleton, a state, or nothing.
    #[default]
    Nothing,
    /// The clip's first frame decoded ahead (`crate::firsts`), while the player opens it.
    FirstFrame,
    /// The player's own frame.
    Frame,
}

/// The window's full screen as the stage asked for it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Fullscreen {
    pub is_on: bool,
    /// A change to send with the next frame's context.
    wanted: Option<bool>,
    /// What the window reported last frame.
    seen: Option<bool>,
}

impl Fullscreen {
    /// Asks for full screen on or off with the next frame.
    pub fn set(&mut self, is_on: bool) {
        self.is_on = is_on;
        self.wanted = Some(is_on);
    }

    /// Follows the window when it left full screen without the stage (a Windows key), so
    /// Escape then closes instead of leaving a full screen that is gone. Only a report that goes
    /// from full screen to not counts: the window takes a few frames to get there.
    pub fn follow(&mut self, ctx: &Context) {
        let reported = ctx.input(|input| input.viewport().fullscreen);
        if self.seen == Some(true) && reported == Some(false) && self.wanted.is_none() {
            self.is_on = false;
        }
        self.seen = reported;
    }

    /// Sends the change asked for, if any.
    pub fn send(&mut self, ctx: &Context) {
        if let Some(is_on) = self.wanted.take() {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(is_on));
        }
    }
}

/// The header's back button, and Escape with nothing else to close: Trim goes back to the
/// Viewer it was reached from, else out of the stage.
pub(super) fn back(editor: &mut Editor) {
    if editor.back_to_details() {
        return;
    }
    if editor.mode == Mode::Trim && editor.opened_as == Mode::Viewer {
        editor.mode = Mode::Viewer;
    } else {
        editor.actions.push(EditorAction::Close);
    }
}

/// The Viewer's Trim: Trim on the same clip, playing or paused as it was.
pub(super) fn trim(editor: &mut Editor) {
    if editor.mode == Mode::Viewer {
        editor.mode = Mode::Trim;
    }
}
