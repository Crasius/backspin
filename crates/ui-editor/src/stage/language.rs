//! A switch of the language: the words the stage keeps are written again. The clips' titles come
//! from the app, which hands them in anew ([`Editor::retitle`]); every other word is the stage's
//! own and follows at its next frame ([`follow`]).

use bsp_i18n::language;
use bsp_store::library::ClipEntry;

use super::Editor;

/// The titles of the open clip and its neighbours, as `title` says them now.
pub(super) fn retitle(editor: &mut Editor, title: impl Fn(&ClipEntry) -> String) {
    let Some(session) = &mut editor.session else { return };
    session.title = title(&session.entry);
    for neighbour in session.neighbours.iter_mut().flatten() {
        neighbour.title = title(&neighbour.entry);
    }
}

/// Writes the words the stage keeps again when they are in another language than the one in use.
pub(super) fn follow(editor: &mut Editor) {
    let language = language();
    if std::ptr::eq(language, editor.language) {
        return;
    }
    editor.language = language;
    editor.full.write_words();
    if let Some(session) = &mut editor.session {
        session.write_words(editor.env.clock.wall_now(), editor.env.utc_offset_minutes);
    }
}
