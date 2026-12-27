//! What a row says under its label of the game (`crate::ui::bind`'s module doc): "Set for this
//! game" on a game's own value, and the note of what the user's change does to the games that run
//! (`logic::live`).

use crate::logic::live::Note;
use crate::page::{SettingsPage, codec_check, encoder};
use crate::ui::bind::input;
use crate::ui::card::Ink;
use crate::ui::table::{self, RowDef, RowId};
use bsp_i18n::{Text, text};

/// A game's own row with a value of its own.
pub(crate) const OWN: Text = text!("game.own");

/// What a row says under its label and how it is marked (module doc).
pub(crate) struct Second {
    pub words: Option<String>,
    pub ink: Ink,
    /// The row holds the own value of the game whose page shows.
    pub is_own: bool,
}

/// The note of what the user's changes do to the running games in the row `id`, where it shows
/// (module doc): on a game's page that game's own, on a default page the first running game's the
/// change touches (`logic::live`, Notes).
fn note(page: &SettingsPage, id: RowId) -> Option<Note> {
    match id {
        RowId::Gpu => page.live.gpu_note(),
        _ => page.live.note(page.scope(), id.game_field()?),
    }
}

/// The second line of the row `def` (module doc).
pub(crate) fn second_line(page: &SettingsPage, def: &RowDef) -> Second {
    // The codecs' test speaks on a game's page too: the codec it warns of can be the game's own.
    if def.id == RowId::CodecCheck {
        let is_warning = codec_check::broken(page).is_some();
        let ink = if is_warning { Ink::Pending } else { Ink::Hint };
        return Second { words: Some(codec_check::hint(page)), ink, is_own: false };
    }
    let note = note(page, def.id);
    let ink = match note {
        Some(note) if note.is_pending() => Ink::Pending,
        Some(_) => Ink::Note,
        None => Ink::Hint,
    };
    // A 4:4:4 switch that is off says why in the hint's place, on a game's page too.
    let blocked = match def.id {
        RowId::FullChroma => encoder::full_chroma_block(page),
        // A GPU whose encoder takes no regions has no board, and the row says why.
        RowId::SharpRegions => encoder::regions_block(page),
        // The press depth is the keys': off with them, and the row says so.
        RowId::InputDepth if !page.recording().input => Some(input::DEPTH_OFF.get().to_owned()),
        _ => None,
    };
    if let Some(game) = page.scope() {
        let field = def.id.game_field();
        let is_own = field.is_some_and(|field| page.draft.per_game.is_overridden(game, field));
        // A row that follows the defaults says nothing: only what differs speaks.
        let words = note.map(Note::label).or(is_own.then_some(OWN.get())).map(str::to_owned);
        return Second { words: blocked.or(words), ink, is_own };
    }
    let hint = def.hint.map(|hint| hint.text(page).into_owned()).filter(|hint| !hint.is_empty());
    // The rate row shares its field with the Quality row above it, which says the note: the rate
    // row keeps its size per hour alone (`crate::ui::bind`'s module doc).
    if def.id == RowId::Bitrate {
        return Second { words: hint, ink: Ink::Hint, is_own: false };
    }
    let words = match (note, hint, def.hint) {
        // A hint that reads the value stays (module doc).
        (Some(note), Some(hint), Some(table::Words::Of(_))) => {
            Some(format!("{hint} {}.", note.label()))
        }
        (Some(note), ..) => Some(note.label().to_owned()),
        (None, hint, _) => blocked.or(hint),
    };
    Second { words, ink, is_own: false }
}
