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
        let notes = column((
            heading(t!("notes")),
            region("notes").about(&clip.id).or(self.notes(clip)).grow(),
            region(area::PLAYER_ACTIONS),
        ));
        let clip = column((
            region(area::PLAYER_PICTURE).grow(),
            region(area::PLAYER_TIMELINE),
            region(area::PLAYER_CONTROLS),
        ));
        row((notes.width(300.0), clip.grow())).gap(Space::Large)
    }

    fn notes(&self, clip: &Clip) -> View {
        let notes = self.notes.get(clip.id.to_string()).unwrap_or_default();
        let line = |(at, note): (usize, String)| {
            let gone = button("").icon(Icon::X).named(t!("remove")).quiet();
            row((text(note).grow(), gone.on_click(Self::remove.with((clip.id, at)))))
        };
        let lines: Vec<View> = notes.into_iter().enumerate().map(line).collect();
        let new = text_field("").placeholder(t!("new")).on_submit(Self::add.with(clip.id));
        column((scroll(lines).grow(), new))
    }

    fn add(&self, clip: ClipId, note: String) {
        if !note.trim().is_empty() {
            self.notes.update(clip.to_string(), |notes| notes.push(note));
        }
    }

    fn remove(&self, (clip, at): (ClipId, usize)) {
        self.notes.update(clip.to_string(), |notes| {
            if at < notes.len() {
                notes.remove(at);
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
