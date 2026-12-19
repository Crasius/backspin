//! The stage's questions, each the app's question (`ui_widgets::layout::dialog::ask`): a title that
//! names the clip, one line that says what happens to it, Cancel and the red button that does it.
//!
//! - **Delete**: that the clip is deleted permanently and cannot be restored: no Recycle Bin holds
//!   it. "Delete clip" has the focus, so Delete then Enter deletes from the keyboard.
//! - **Trim this clip**: that the rest of the file is removed and that this cannot be undone; a
//!   sound track switched off is named, since it goes too. "Trim clip" has the focus, as "Delete
//!   clip" has.
//!
//! - **Remove input data**: that the recorded mouse movement and key presses are deleted for good
//!   and that the video stays. "Remove input data" has the focus.
//!
//! Escape, a click on the scrim and Cancel leave the clip as it is.

use egui::{Id, Ui};
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use super::Stage;
use super::act::Intent;
use super::overlay::Removal;
use super::session::{Cut, Delete};

/// Delete's line (module doc).
const DELETE_BODY: &str = "The clip is deleted permanently. This can't be undone.";

/// A question's words.
struct Words<'a> {
    id: &'static str,
    heading: &'a str,
    body: &'a str,
    /// The red button.
    yes: &'a str,
}

pub(super) fn show(ui: &Ui, stage: &mut Stage<'_>) {
    delete(ui, stage);
    cut(ui, stage);
    remove_input(ui, stage);
}

fn delete(ui: &Ui, stage: &mut Stage<'_>) {
    let Delete::Asking { is_new } = stage.session.delete else { return };
    let heading = format!("Delete \u{201c}{}\u{201d}?", stage.session.shown_title());
    let words =
        Words { id: "editor delete", heading: &heading, body: DELETE_BODY, yes: "Delete clip" };
    match ask(ui, &words, is_new) {
        Answer::Yes => stage.intents.push(Intent::ConfirmDelete),
        Answer::No => stage.intents.push(Intent::CancelDelete),
        Answer::Open => stage.session.delete = Delete::Asking { is_new: false },
    }
}

fn cut(ui: &Ui, stage: &mut Stage<'_>) {
    let Cut::Asking { is_new } = stage.session.cut else { return };
    let heading = format!("Trim \u{201c}{}\u{201d}?", stage.session.shown_title());
    let drops_sound = stage.session.keep.iter().any(|is_kept| !is_kept);
    let body = if drops_sound {
        "Everything outside the kept part and the sound tracks switched off are removed from \
         its file. This cannot be undone."
    } else {
        "Everything outside the kept part is removed from its file. This cannot be undone."
    };
    let words = Words { id: "editor cut", heading: &heading, body, yes: "Trim clip" };
    match ask(ui, &words, is_new) {
        Answer::Yes => stage.intents.push(Intent::ConfirmCut),
        Answer::No => stage.intents.push(Intent::CancelCut),
        Answer::Open => stage.session.cut = Cut::Asking { is_new: false },
    }
}

/// "Remove input data": the companion file goes for good, the clip stays.
fn remove_input(ui: &Ui, stage: &mut Stage<'_>) {
    let Some(overlay) = stage.session.overlay.as_ref() else { return };
    let Removal::Asking { is_new } = overlay.removal else { return };
    let heading =
        format!("Remove the input data of \u{201c}{}\u{201d}?", stage.session.shown_title());
    let words = Words {
        id: "editor remove input",
        heading: &heading,
        body: "The mouse movement and key presses recorded with this clip are deleted, and its \
               overlay with them. The video stays. This cannot be undone.",
        yes: "Remove data",
    };
    let answer = ask(ui, &words, is_new);
    let Some(overlay) = stage.session.overlay.as_mut() else { return };
    match answer {
        Answer::Yes => stage.intents.push(Intent::RemoveInput),
        Answer::No => overlay.removal = Removal::Idle,
        Answer::Open => overlay.removal = Removal::Asking { is_new: false },
    }
}

/// Draws the question of `words`; its red button takes the focus on the frame it opens.
fn ask(ui: &Ui, words: &Words<'_>, is_new: bool) -> Answer {
    let lines = [words.body];
    let question = Question {
        id: Id::unique(words.id),
        title: words.heading,
        lines: &lines,
        yes: words.yes,
        is_destructive: true,
        focus: Focus::Yes,
        is_new,
    };
    dialog::ask(ui.ctx(), &question)
}
