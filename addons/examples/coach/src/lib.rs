//! A player for whoever watches clips to learn from them: their notes on the left, the clip beside
//! them, and nothing that leads away. The picture, the timeline, the controls and the buttons are
//! the app's own, so playing, cutting and exporting work as before.

use backspin::prelude::*;

#[derive(Default)]
pub struct Coach {
    /// What was noted on each clip, by its id.
    notes: SavedMap<Vec<String>>,
}

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.replace(area::PLAYER, t!("player"), Self::player);
        // Another add-on can put something under the notes, or show them its own way.
        app.opens("notes");
    }
}

impl Coach {
    fn player(&self, clip: &Clip) -> View {
        let notes = ClipNotes::new(clip.id, self.notes.clone());
        let notes_side = column((
            heading(t!("notes")),
            region("notes").about(&clip.id).or(notes).grow(),
            region(area::PLAYER_ACTIONS),
        ));
        let clip_side = column((
            region(area::PLAYER_PICTURE).grow(),
            region(area::PLAYER_TIMELINE),
            region(area::PLAYER_CONTROLS),
        ));
        row((notes_side.width(300.0), clip_side.grow())).gap(Space::Large)
    }
}

/// What was noted on one clip: a line for each note, and a field for the next one.
#[component]
struct ClipNotes {
    clip: ClipId,
    all_notes: SavedMap<Vec<String>>,
}

impl Component for ClipNotes {
    fn view(&self) -> View {
        let notes = self.all_notes.get(self.clip.to_string()).unwrap_or_default();
        let note_lines = notes.into_iter().enumerate().map(|(index, note)| {
            let remove = button("").icon(Icon::X).named(t!("remove")).quiet();
            row((text(note).grow(), remove.on_click(Self::remove_note.with(index))))
        });
        let new_note = text_field("").placeholder(t!("new")).on_submit(Self::add_note);
        column((scroll(note_lines).grow(), new_note))
    }
}

impl ClipNotes {
    fn add_note(&self, note: String) {
        if !note.trim().is_empty() {
            self.all_notes.update(self.clip.to_string(), |notes| notes.push(note));
        }
    }

    fn remove_note(&self, index: usize) {
        self.all_notes.update(self.clip.to_string(), |notes| {
            if index < notes.len() {
                notes.remove(index);
            }
        });
    }
}

backspin::export!(Coach);

#[cfg(test)]
mod tests {
    use backspin::contract::view::{On, Value};
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn the_players_own_parts_stand_beside_the_notes() {
        let mut app = TestApp::<Coach>::new();
        let ace = app.clip(clip("cs2"));
        let player = app.replaced(area::PLAYER, ace);
        assert!(player.sees("Notes"));
        assert_eq!(player.leaves_out(), ["backspin/player/details"]);
        app.assert_no_failure();
    }

    #[test]
    fn a_note_stays_with_its_clip() {
        let mut app = TestApp::<Coach>::new();
        let (ace, clutch) = (app.clip(clip("cs2")), app.clip(clip("cs2")));
        let note = Value::Text("Too early".into());
        app.replaced(area::PLAYER, ace).change(On::Submit, note);
        let mut app = app.started_again();
        assert!(!app.replaced(area::PLAYER, clutch).sees("Too early"));
        let mut player = app.replaced(area::PLAYER, ace);
        assert!(player.sees("Too early"));
        player.shot("a note");
        player.click("Remove this note");
        assert!(!player.sees("Too early"));
        app.assert_no_failure();
    }
}
