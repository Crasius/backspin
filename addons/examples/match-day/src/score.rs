//! A piano roll: notes to move and to stretch on a grid, and Delete removes one.
//! Shows `HandAt::total` for a drag that snaps to steps, and `cursor` on the edge of a note.
#![expect(clippy::cast_precision_loss, reason = "a score has a few dozen steps")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, page};

const KEYS: [&str; 8] = ["C5", "B4", "A4", "G4", "F4", "E4", "D4", "C4"];

// A stable slot keeps a note's identity when another one is deleted.
type Note = [i32; 3]; // step, pitch row, duration

#[derive(Clone)]
pub struct Music {
    notes: [Option<Note>; 11],
    picked: Option<usize>,
    origin: Option<Note>,
}

impl Default for Music {
    fn default() -> Self {
        let first = [[0, 7, 3], [1, 5, 2], [3, 3, 2], [5, 4, 1], [6, 2, 2]];
        let second = [[8, 6, 3], [8, 1, 2], [10, 3, 2], [12, 2, 1], [13, 0, 3], [13, 5, 3]];
        let mut notes = [None; 11];
        for (slot, note) in notes.iter_mut().zip(first.into_iter().chain(second)) {
            *slot = Some(note);
        }
        Self { notes, picked: None, origin: None }
    }
}

fn key_name(row: i32) -> &'static str {
    KEYS[row.unsigned_abs() as usize]
}

/// The whole steps in so much way over the grid.
fn whole_steps(way: f32, step: f32) -> i32 {
    #[expect(clippy::cast_possible_truncation, reason = "a drag spans a few steps")]
    let steps = (way / step).round() as i32;
    steps
}

fn roll() -> Drawing {
    let mut d = Drawing::new(612.0, 308.0);
    for (i, key) in KEYS.iter().enumerate() {
        let y = 30.0 + i as f32 * 34.0;
        let shade = if i % 2 == 0 { Color::Surface } else { Color::CONTROL };
        d = d.rect([4., y], [604., 33.], 3., shade).text([12., y + 6.], *key, 17., Color::Muted);
    }
    for i in 0..=16 {
        let x = 48. + 35. * i as f32;
        let bar = i % 4 == 0;
        d = d.line(vec![[x, 30.], [x, 302.]], if bar { 2.0 } else { 0.7 }, Color::Line);
        if bar && i < 16 {
            d = d.text([x + 3., 4.], (i / 4 + 1).to_string(), 17., Color::Muted);
        }
    }
    d
}

impl MatchDay {
    pub fn score(&self) -> View {
        let music = self.music.get();
        let mut grid = drawing(roll());
        let mut selection = "Select a note to edit it".to_string();
        for (id, note) in music.notes.iter().enumerate() {
            let Some([beat, key, length]) = *note else { continue };
            let (x, y, w) =
                (50. + beat as f32 * 35., 33. + key as f32 * 34., length as f32 * 35. - 4.);
            let active = music.picked == Some(id);
            if active {
                selection =
                    format!("{}   ·   Step {}   ·   Length {length}", key_name(key), beat + 1);
            }
            let tone = if active { GOLD } else { BLUE };
            grid = grid.area(format!("note{id}"), |a| {
                a.rect([x, y], [w, 28.])
                    .corners(Corners::Control)
                    .fill(tone)
                    .named(format!("{} at step {}", key_name(key), beat + 1))
                    .when(Hover, |v| v.edge(2., Color::Text))
                    .on_click(Self::pick_note.with(id))
                    .on(Drag, Self::edit_note.with((id, false)))
            });
            grid = grid.area(format!("edge{id}"), |a| {
                let mark = vec![[x + w - 5., y + 7.], [x + w - 5., y + 21.]];
                a.rect([x + w - 11., y], [11., 28.])
                    .draws(Drawing::default().line(mark, 2., Color::Surface))
                    .named(format!("Resize note {}", id + 1))
                    .cursor(Cursor::SizeAcross)
                    .on(Drag, Self::edit_note.with((id, true)))
            });
        }
        let grid = grid
            .ratio(612. / 308.)
            .width(share(1.))
            .named("Piano roll")
            .on(Key::DELETE, Self::delete_note);
        let total = small(format!("{} notes", music.notes.iter().flatten().count()));
        let tip =
            "Drag notes to snap to the grid. Drag the right edge to resize. Delete removes a note.";
        page("Sound score", tip, (grid, row((label(selection), spacer(), total))))
    }

    fn pick_note(&self, id: usize) {
        self.music.update(|m| m.picked = Some(id));
    }
    fn edit_note(&self, (id, resize): (usize, bool), hand: HandAt) {
        self.music.update(|m| {
            let Some(note) = &mut m.notes[id] else { return };
            let [beat, key, length] = *m.origin.get_or_insert(*note);
            let [x, y] = hand.total();
            let step = whole_steps(x, 35.);
            if resize {
                note[2] = (length + step).clamp(1, 16 - beat);
            } else {
                note[0] = (beat + step).clamp(0, 16 - length);
                note[1] = (key + whole_steps(y, 34.)).clamp(0, 7);
            }
            if hand.phase == Phase::Cancel {
                // Escape, or the view went away: it is where it was.
                *note = [beat, key, length];
            }
            m.picked = Some(id);
            if matches!(hand.phase, Phase::End | Phase::Cancel) {
                m.origin = None;
            }
        });
    }
    fn delete_note(&self) {
        self.music.update(|m| {
            if let Some(id) = m.picked.take() {
                m.notes[id] = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn snap_move_stretch_and_delete_a_note() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("score");
        let drag = |at| HandAt { from: [60., 280.], at, phase: Phase::End, ..Default::default() };
        p.by_hand("note0", Click).by_hand_at("note0", Drag, drag([98., 250.]));
        assert!(p.sees("D4   ·   Step 2"));
        p.by_hand_at("edge0", Drag, drag([131., 280.]));
        assert!(p.sees("Length 5"));
        for phase in [Phase::Start, Phase::Move, Phase::Cancel] {
            p.by_hand_at("note0", Drag, HandAt { phase, ..drag([300., 100.]) });
        }
        assert!(p.sees("D4   ·   Step 2"), "what is let go of with Escape goes back");
        shots(&mut p, "score");
        p.focuses("Piano roll").by_hand("Piano roll", Key::DELETE);
        assert!(p.sees("10 notes"));
    }
}
