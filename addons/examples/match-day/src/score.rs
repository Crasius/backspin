//! A piano roll: notes to move and to stretch on a grid, and Delete removes one.
//! Shows `HandAt::total` for a drag that snaps to steps, and `cursor` on the edge of a note.
#![expect(clippy::cast_precision_loss, reason = "a score has a few dozen steps")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, page};

/// The rows of the grid, from the top.
const KEYS: [&str; 8] = ["C5", "B4", "A4", "G4", "F4", "E4", "D4", "C4"];
const LAST_ROW: i32 = 7;
const STEPS: i32 = 16;
const STEPS_PER_BAR: i32 = 4;

const ROLL_SIZE: [f32; 2] = [612.0, 308.0];
/// Where the first step begins, right of the names of the keys.
const GRID_LEFT: f32 = 48.0;
/// Where the first row begins, under the numbers of the bars.
const GRID_TOP: f32 = 30.0;
const GRID_BOTTOM: f32 = 302.0;
const STEP_WIDTH: f32 = 35.0;
const ROW_HEIGHT: f32 = 34.0;
const NOTE_HEIGHT: f32 = 28.0;
/// How wide the edge is by which a note is stretched.
const EDGE_WIDTH: f32 = 11.0;

/// A note on the grid: when it begins, its row in `KEYS` and how many steps it lasts.
#[derive(Clone, Copy)]
struct Note {
    step: i32,
    row: i32,
    length: i32,
}

#[derive(Clone)]
pub struct Music {
    /// A deleted note leaves its slot empty, so the others keep their numbers.
    notes: Vec<Option<Note>>,
    picked: Option<usize>,
    /// The note in the hand as it was before.
    note_before_drag: Option<Note>,
}

impl Default for Music {
    fn default() -> Self {
        let notes = vec![
            Note { step: 0, row: 7, length: 3 },
            Note { step: 1, row: 5, length: 2 },
            Note { step: 3, row: 3, length: 2 },
            Note { step: 5, row: 4, length: 1 },
            Note { step: 6, row: 2, length: 2 },
            Note { step: 8, row: 6, length: 3 },
            Note { step: 8, row: 1, length: 2 },
            Note { step: 10, row: 3, length: 2 },
            Note { step: 12, row: 2, length: 1 },
            Note { step: 13, row: 0, length: 3 },
            Note { step: 13, row: 5, length: 3 },
        ];
        Self { notes: notes.into_iter().map(Some).collect(), picked: None, note_before_drag: None }
    }
}

/// Notes on a grid that the user drags, stretches and deletes.
#[component]
pub struct SoundScore {
    music: State<Music>,
}

impl Component for SoundScore {
    fn view(&self) -> View {
        let music = self.music.get();
        let mut roll = drawing(empty_roll());
        for (id, slot) in music.notes.iter().enumerate() {
            let Some(note) = *slot else { continue };
            let color = if music.picked == Some(id) { GOLD } else { BLUE };
            roll = roll
                .area(format!("note{id}"), |area| note_bar(area, id, note, color))
                .area(format!("edge{id}"), |area| note_edge(area, id, note));
        }
        let [width, height] = ROLL_SIZE;
        let roll = roll
            .ratio(width / height)
            .width(share(1.0))
            .named("Piano roll")
            .on(Key::DELETE, Self::delete_picked_note);
        page(
            "Sound score",
            "Drag notes to snap to the grid. Drag the right edge to resize. Delete removes a note.",
            (roll, score_status(&music)),
        )
    }
}

impl SoundScore {
    fn pick_note(&self, id: usize) {
        self.music.update(|music| music.picked = Some(id));
    }

    fn move_note(&self, id: usize, hand: HandAt) {
        let [across, down] = hand.total();
        self.drag_note(id, hand.phase, |note| Note {
            step: (note.step + whole_steps(across, STEP_WIDTH)).clamp(0, STEPS - note.length),
            row: (note.row + whole_steps(down, ROW_HEIGHT)).clamp(0, LAST_ROW),
            length: note.length,
        });
    }

    fn stretch_note(&self, id: usize, hand: HandAt) {
        let [across, _] = hand.total();
        self.drag_note(id, hand.phase, |note| Note {
            length: (note.length + whole_steps(across, STEP_WIDTH)).clamp(1, STEPS - note.step),
            ..note
        });
    }

    /// Changes a note while it is dragged. `changed` gets it as it was before the drag.
    fn drag_note(&self, id: usize, phase: Phase, changed: impl Fn(Note) -> Note) {
        self.music.update(|music| {
            let Some(note) = &mut music.notes[id] else { return };
            let before = *music.note_before_drag.get_or_insert(*note);
            // Cancel is Escape, or the view went away: the note goes back to where it was.
            *note = if phase == Phase::Cancel { before } else { changed(before) };
            music.picked = Some(id);
            if matches!(phase, Phase::End | Phase::Cancel) {
                music.note_before_drag = None;
            }
        });
    }

    fn delete_picked_note(&self) {
        self.music.update(|music| {
            if let Some(id) = music.picked.take() {
                music.notes[id] = None;
            }
        });
    }
}

/// The rows with the names of their keys, and the steps with the numbers of their bars.
fn empty_roll() -> Drawing {
    let [width, height] = ROLL_SIZE;
    let mut roll = Drawing::new(width, height);
    for (row, key) in KEYS.iter().enumerate() {
        let top = GRID_TOP + row as f32 * ROW_HEIGHT;
        let color = if row % 2 == 0 { Color::Surface } else { Color::CONTROL };
        roll = roll.rect([4.0, top], [604.0, 33.0], 3.0, color).text(
            [12.0, top + 6.0],
            *key,
            17.0,
            Color::Muted,
        );
    }
    for step in 0..=STEPS {
        let left = GRID_LEFT + step as f32 * STEP_WIDTH;
        let is_bar_start = step % STEPS_PER_BAR == 0;
        let line_width = if is_bar_start { 2.0 } else { 0.7 };
        roll = roll.line(vec![[left, GRID_TOP], [left, GRID_BOTTOM]], line_width, Color::Line);
        if is_bar_start && step < STEPS {
            let bar_number = step / STEPS_PER_BAR + 1;
            roll = roll.text([left + 3.0, 4.0], bar_number.to_string(), 17.0, Color::Muted);
        }
    }
    roll
}

/// The top left corner of a note in the drawing, a little inside its step and row.
fn note_corner(note: Note) -> [f32; 2] {
    let left = GRID_LEFT + 2.0 + note.step as f32 * STEP_WIDTH;
    let top = GRID_TOP + 3.0 + note.row as f32 * ROW_HEIGHT;
    [left, top]
}

fn note_width(note: Note) -> f32 {
    note.length as f32 * STEP_WIDTH - 4.0
}

fn note_bar(area: Area, id: usize, note: Note, color: Color) -> Area {
    area.rect(note_corner(note), [note_width(note), NOTE_HEIGHT])
        .corners(Corners::Control)
        .fill(color)
        .named(format!("{} at step {}", key_name(note), note.step + 1))
        .when(Hover, |look| look.edge(2.0, Color::Text))
        .on_click(SoundScore::pick_note.with(id))
        .on(Drag, SoundScore::move_note.with(id))
}

/// The right edge of a note, with a mark on it, to stretch it by.
fn note_edge(area: Area, id: usize, note: Note) -> Area {
    let [left, top] = note_corner(note);
    let right = left + note_width(note);
    let mark = vec![[right - 5.0, top + 7.0], [right - 5.0, top + 21.0]];
    area.rect([right - EDGE_WIDTH, top], [EDGE_WIDTH, NOTE_HEIGHT])
        .draws(Drawing::default().line(mark, 2.0, Color::Surface))
        .named(format!("Resize note {}", id + 1))
        .cursor(Cursor::SizeAcross)
        .on(Drag, SoundScore::stretch_note.with(id))
}

fn score_status(music: &Music) -> View {
    let picked_note = music.picked.and_then(|id| music.notes[id]);
    let picked_words = match picked_note {
        Some(note) => {
            format!("{}   ·   Step {}   ·   Length {}", key_name(note), note.step + 1, note.length)
        }
        None => "Select a note to edit it".to_owned(),
    };
    let note_count = music.notes.iter().flatten().count();
    row((label(picked_words), spacer(), small(format!("{note_count} notes"))))
}

fn key_name(note: Note) -> &'static str {
    KEYS[note.row.unsigned_abs() as usize]
}

/// The whole steps in a distance on the grid.
fn whole_steps(distance: f32, step_size: f32) -> i32 {
    #[expect(clippy::cast_possible_truncation, reason = "a drag spans a few steps")]
    let steps = (distance / step_size).round() as i32;
    steps
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn snap_move_stretch_and_delete_a_note() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("score");
        let drag = |at| HandAt { from: [60., 280.], at, phase: Phase::End, ..Default::default() };
        page.by_hand("note0", Click).by_hand_at("note0", Drag, drag([98., 250.]));
        assert!(page.sees("D4   ·   Step 2"));
        page.by_hand_at("edge0", Drag, drag([131., 280.]));
        assert!(page.sees("Length 5"));
        for phase in [Phase::Start, Phase::Move, Phase::Cancel] {
            page.by_hand_at("note0", Drag, HandAt { phase, ..drag([300., 100.]) });
        }
        assert!(page.sees("D4   ·   Step 2"), "what is let go of with Escape goes back");
        shots(&mut page, "score");
        page.focuses("Piano roll").by_hand("Piano roll", Key::DELETE);
        assert!(page.sees("10 notes"));
    }
}
