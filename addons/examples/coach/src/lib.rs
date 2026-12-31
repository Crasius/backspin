//! A player for whoever watches clips to learn from them: their notes on the left, the clip beside
//! them, and nothing that leads away. The picture, the timeline, the controls and the buttons are
//! the app's own, so playing, cutting and exporting work as before. A note keeps the time it was made
//! at, and a click on that goes there.

use backspin::prelude::*;

#[derive(Default)]
pub struct Coach {
    /// What was noted on each clip, by its id.
    notes: SavedMap<Vec<Note>>,
}

#[data]
struct Note {
    time: Span,
    text: String,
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
            // The words of quiet buttons begin that far in: all on the left stands on one line.
            heading(t!("notes")).pad(Pads::left(Space::Medium)),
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

/// What was noted on one clip: a line for each note, and a button for the next one.
#[component]
struct ClipNotes {
    clip: ClipId,
    all_notes: SavedMap<Vec<Note>>,
    /// Where the clip stood when the user began the note they are writing.
    new_note_at: State<Option<Span>>,
}

impl Component for ClipNotes {
    fn view(&self) -> View {
        // The clip is open beside the notes, so this is the player the user sees.
        let player = player(self.clip);
        let notes = self.all_notes.get(self.clip.to_string()).unwrap_or_default();
        let note_lines = notes.into_iter().enumerate().map(|(index, note)| {
            let time = button(note.time.to_string()).quiet().on_click(player.go_to(note.time));
            let remove = button("").icon(Icon::X).named(t!("remove")).quiet();
            row((time, text(note.text).grow(), remove.on_click(Self::remove_note.with(index))))
        });
        let new_note = if self.new_note_at.get().is_some() {
            text_field("").placeholder(t!("what")).on_submit(Self::add_note).into_view()
        } else {
            let begins = (player.pause(), player.with_time(Self::begin_note));
            button(t!("new")).icon(Icon::PLUS).quiet().on_click(begins).into_view()
        };
        column((scroll(note_lines).grow(), new_note))
    }
}

impl ClipNotes {
    fn begin_note(&self, time: Span) {
        self.new_note_at.set(Some(time));
    }

    fn add_note(&self, text: String) {
        let Some(time) = self.new_note_at.take() else { return };
        if !text.trim().is_empty() {
            self.all_notes.update(self.clip.to_string(), |notes| {
                notes.push(Note { time, text });
                notes.sort_by_key(|note| note.time);
            });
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

    fn write_note(app: &mut TestApp<Coach>, clip: ClipId, time: Span, note: &str) {
        let mut player = app.replaced(area::PLAYER, clip);
        player.player_at(time).click("New note");
        player.change(On::Submit, Value::Text(note.into()));
    }

    #[test]
    fn a_click_on_the_time_of_a_note_goes_there() {
        let mut app = TestApp::<Coach>::new();
        let ace = app.clip(clip("cs2"));
        write_note(&mut app, ace, secs(12), "Too early");
        write_note(&mut app, ace, secs(5), "Hold the smoke");
        let mut player = app.replaced(area::PLAYER, ace);
        player.click("0:12");
        assert_eq!(player.player_time(), secs(12));
        player.click("0:05");
        assert_eq!(player.player_time(), secs(5));
        app.assert_no_failure();
    }

    #[test]
    fn a_note_stays_with_its_clip() {
        let mut app = TestApp::<Coach>::new();
        let (ace, clutch) = (app.clip(clip("cs2")), app.clip(clip("cs2")));
        write_note(&mut app, ace, secs(12), "Too early");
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
