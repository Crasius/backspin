//! Parts of a view with inputs, outputs and a state of their own.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(note_rows, "A row that tells the view around it").of("Output"),
    specimen!(note_in_a_dialog, "The same row in a dialog").of("Component"),
];

/// A note at a moment of a clip.
#[derive(Clone)]
pub(crate) struct Note {
    id: u32,
    time: Span,
    text: String,
}

/// The notes the gallery begins with.
pub(crate) fn first_notes() -> Vec<Note> {
    let note = |id, time, text: &str| Note { id, time, text: text.to_owned() };
    vec![
        note(1, secs(12), "The smoke came too late"),
        note(2, secs(47), "Hold the ramp until the call"),
    ]
}

/// One note. The user can change its words or delete it.
#[component]
struct NoteRow {
    note: Note,
    on_save: Output<String>,
    on_delete: Output,
    is_editing: State<bool>,
    new_text: State<String>,
}

impl Component for NoteRow {
    fn view(&self) -> View {
        if self.is_editing.get() {
            row((
                field(&self.new_text).named("Note").grow(),
                button("Cancel").on_click(Self::cancel),
                button("Save").primary().on_click(Self::save),
            ))
        } else {
            row((
                small(self.note.time.to_string()),
                text(&self.note.text).grow(),
                button("Edit").on_click(Self::edit),
                button("Delete").on_click(&self.on_delete),
            ))
        }
    }
}

impl NoteRow {
    fn edit(&self) {
        self.new_text.set(self.note.text.clone());
        self.is_editing.set(true);
    }

    fn cancel(&self) {
        self.is_editing.set(false);
    }

    fn save(&self) {
        self.on_save.send(self.new_text.get());
        self.is_editing.set(false);
    }
}

impl Sheet for NoteRow {}

impl Gallery {
    /// Each row has a state of its own: the user can change one while the others stay as they are.
    fn note_rows(&self) -> View {
        let row_of = |note: Note| {
            let id = note.id;
            NoteRow::new(note)
                .on_save(Self::change_note.with(id))
                .on_delete(Self::delete_note.with(id))
        };
        column(each(self.notes.get(), |note| note.id, row_of))
    }

    fn change_note(&self, id: u32, text: String) {
        self.notes.update(|notes| {
            if let Some(note) = notes.iter_mut().find(|note| note.id == id) {
                note.text = text;
            }
        });
    }

    fn delete_note(&self, id: u32) {
        self.notes.update(|notes| notes.retain(|note| note.id != id));
    }
}

impl Gallery {
    /// The dialog tells the view that opened it, like a row on a page.
    fn note_in_a_dialog(&self) -> View {
        button("Open the note").on_click(Self::open_note)
    }

    fn open_note(&self) {
        let first = self.notes.get().into_iter().next();
        if let Some(note) = first {
            let id = note.id;
            sheet::open("Note", NoteRow::new(note).on_save(Self::save_from_dialog.with(id)));
        }
    }

    fn save_from_dialog(&self, id: u32, text: String) {
        self.change_note(id, text);
        sheet::close();
    }
}
