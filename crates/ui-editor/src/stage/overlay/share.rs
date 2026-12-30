//! "Use for…" beside "Own look": the look the user made on a clip becomes the one of its game or of all games, with
//! its pictures, so that nobody does it twice.
//!
//! - **The files go first**, on a worker ([`ClipFiles::share_films`]); then the settings get the look
//!   ([`super::super::EditorAction::OverlayDefaults`]).
//! - **The clip follows from then on**, so that a later change there shows on it too. It keeps its own look where it
//!   would show something else: for all games, while its game has a look of its own.
//! - **"Undo"** stands in the place of "Use for…" until the user changes something or leaves the clip, and beside
//!   it whom a look is for now that stays the clip's own too. Until then nobody deletes a file of the looks before.
//! - **Games with a look of their own** do not take the one for all games. The line under it names them ([`note`]),
//!   at the moment the user may expect otherwise.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use bsp_i18n::{Kept, t};
use bsp_model::clip::InputOverlay;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::OverlaySettings;
use bsp_store::library::ClipEntry;
use egui::{Rect, Ui};
use ui_base::platform::open_folder_action;
use ui_overlay::Target as _;
use ui_overlay::rules::{self, Whose};
use ui_overlay::whose;
use ui_theme::toasts::{Toasts, WaysOut};
use ui_widgets::controls::menu::{self, Entry, Menu, Pick};

use super::section::{GAP, action};
use super::{Before, Overlay};
use crate::stage::jobs::{self, ClipFiles, Done};
use crate::stage::{Editor, Stage};

/// The look of a clip on its way to be the one of others.
pub struct Shared {
    clip: ClipId,
    to: Whose,
    look: Box<InputOverlay>,
    result: Result<(), Kept>,
}

/// The looks before the last "Use for…", and as it left them.
#[derive(Debug)]
pub(in crate::stage) struct Undo {
    to: Whose,
    before: Before,
    after: Before,
    /// Who keeps a look of its own, by name, and what [`note`] says of them.
    keepers: Vec<String>,
    note: Option<String>,
}

impl Undo {
    /// Writes its words, in the language in use now.
    pub(super) fn write_words(&mut self) {
        let keep = if self.to == Whose::All { whose::keep(&self.keepers) } else { None };
        self.note = keep.map(|keep| t!("overlay.all_use", keep = keep.as_str()));
    }
}

/// What of the last "Use for…" can be taken back: nothing once something else changed.
fn undo<'a>(overlay: &'a Overlay, defaults: &OverlaySettings) -> Option<&'a Undo> {
    let is_as_left =
        |undo: &&Undo| undo.after.own == overlay.own && undo.after.defaults == *defaults;
    overlay.shared.as_ref().filter(is_as_left)
}

/// Whom the clip's own look was just taken for.
pub(super) fn used_for(overlay: &Overlay, defaults: &OverlaySettings) -> Option<Whose> {
    undo(overlay, defaults).map(|undo| undo.to)
}

/// Whom the last "Use for…" did not reach (module doc), as long as it can be taken back.
pub(super) fn note<'a>(overlay: &'a Overlay, defaults: &OverlaySettings) -> Option<&'a str> {
    undo(overlay, defaults)?.note.as_deref()
}

/// The action at the right end of `room`: "Use for…" while the clip `is_own`, "Undo" after it (module doc);
/// where the room left of it ends. What the user picks comes back with [`arrived`].
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, room: Rect, is_own: bool) -> f32 {
    let session = &mut *stage.session;
    let Some(overlay) = session.overlay.as_mut() else { return room.right() };
    let defaults = &mut *stage.overlay_defaults;
    if undo(overlay, defaults).is_some() {
        let words = t!("overlay.undo");
        let (width, response) = action(ui, room, (words, words), true);
        if response.on_hover_text(t!("overlay.undo_tip")).clicked()
            && let Some(undo) = overlay.shared.take()
        {
            let sidecar = &session.entry.sidecar;
            Overlay::aim(&mut overlay.own, Whose::Clip, sidecar, defaults).restore(undo.before);
        }
        return room.right() - width - GAP;
    }
    if !is_own {
        return room.right();
    }
    let words = t!("overlay.use_for");
    let (width, button) = action(ui, room, (words, words), true);
    if button.clicked() {
        menu::toggle_below(ui, &button);
    }
    let whom = [overlay.words.game.as_str(), t!("overlay.all_games")];
    let picked = menu::show(ui, &button, &Menu::new(whom.map(Entry::item)));
    match picked.as_ref().and_then(Pick::split) {
        Some((0, _)) => overlay.sharing = Some(Whose::Game),
        Some(_) => overlay.sharing = Some(Whose::All),
        None => {}
    }
    room.right() - width - GAP
}

/// Has what the user picked on this frame done.
pub(super) fn ask(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    let Some(overlay) = session.overlay.as_mut() else { return };
    if let Some(to) = overlay.sharing.take()
        && let Some(look) = overlay.own.clone()
    {
        let files = Arc::clone(&editor.env.files);
        let (entry, done) = (session.entry.clone(), editor.done.clone());
        editor.env.spawner.spawn_kept(move || carry(&entry, (to, look), &*files, &done));
    }
}

fn carry(
    entry: &ClipEntry,
    (to, look): (Whose, InputOverlay),
    files: &dyn ClipFiles,
    done: &Sender<Done>,
) {
    let result = files.share_films(entry, &look.films);
    let result = result.map_err(|error| jobs::write_sentence(&error));
    // The editor is gone when nobody listens; then the look stays the clip's.
    let _editor_gone =
        done.send(Done::Shared(Shared { clip: entry.id, to, look: Box::new(look), result }));
}

/// The files are where the settings' looks have theirs, or are not (module doc).
pub(in crate::stage) fn arrived(
    editor: &mut Editor,
    shared: Shared,
    (toasts, now): (&mut Toasts, f64),
) {
    let Shared { clip, to, look, result } = shared;
    let Some(session) = editor.session.as_mut().filter(|own| own.entry.id == clip) else { return };
    let Some(overlay) = session.overlay.as_mut() else { return };
    if let Err(reason) = result {
        let folder = session.entry.video_path.parent();
        let folder = folder.map(std::path::Path::to_path_buf).unwrap_or_default();
        let text = t!("overlay.not_used_for", reason = &reason);
        toasts.error(now, text, WaysOut::new(open_folder_action(folder)));
        return;
    }
    let sidecar = &session.entry.sidecar;
    let defaults = &mut editor.overlay_defaults;
    let before = Overlay::aim(&mut overlay.own, to, sidecar, defaults).before();
    match to {
        Whose::Clip => return,
        Whose::Game => defaults.set_for_game(&sidecar.game, (*look).clone()),
        Whose::All => defaults.set_for_all((*look).clone()),
    }
    let follows = rules::shown(None, &sidecar.game, defaults);
    if overlay.own.as_ref() == Some(&*look) && *follows == look.normalized() {
        overlay.own = None;
    }
    let after = Overlay::aim(&mut overlay.own, to, sidecar, defaults).before();
    let names = &editor.overlay_names;
    let name = |game: &GameId| match names.get(game) {
        Some(name) => name.clone(),
        // Its look came from this clip.
        None if *game == sidecar.game => overlay.words.game.clone(),
        None => game.as_str().to_owned(),
    };
    let keepers = defaults.games.keys().map(name).collect();
    let mut undo = Undo { to, before, after, keepers, note: None };
    undo.write_words();
    overlay.shared = Some(undo);
}
