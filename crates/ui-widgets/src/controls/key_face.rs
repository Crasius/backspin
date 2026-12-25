//! What a key cap shows (key hints, fixed caps and the capture field, [`super::chips`] and
//! [`super::keys`]): its words, with the arrow keys' names drawn as the app's arrow icons. A cap
//! is named by words ("Up", "Left Right", "Ctrl + Left"), which is what screen readers read; the
//! face replaces each word "Left", "Right", "Up" or "Down" with its arrow, so no cap draws an
//! arrow character as an icon. The other keys are written as the user's keyboard names them
//! ([`ui_theme::keys::said`]).

use egui::{Color32, FontId, Pos2, Ui, pos2};
use ui_theme::keys::said;
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};

/// Between two parts of a face: about a space of the cap's font.
const GAP_EM: f32 = 0.3;
/// An arrow's box against the cap's font size: the arrow's shaft spans about two thirds of its
/// box, so a box a fifth larger than the words stands as tall as their capitals.
const ARROW_EM: f32 = 1.2;

/// One part of a face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part<'a> {
    Words(&'a str),
    Arrow(Icon),
}

/// The arrow of the key `word` names, in English or as [`said`] writes it: a binding's cap label
/// may come in the user's language already.
fn arrow(word: &str) -> Option<Icon> {
    let arrows = [
        ("Left", icons::ARROW_LEFT),
        ("Right", icons::ARROW_RIGHT),
        ("Up", icons::ARROW_UP),
        ("Down", icons::ARROW_DOWN),
    ];
    let found = arrows.into_iter().find(|(name, _)| *name == word || said(name) == word);
    found.map(|(_, icon)| icon)
}

/// The parts of `key`: runs of words between the arrow keys' names, in order.
fn parts(key: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut run_start = None;
    let mut offset = 0;
    for word in key.split(' ') {
        let end = offset + word.len();
        match arrow(word) {
            Some(icon) => {
                if let Some(start) = run_start.take() {
                    parts.push(Part::Words(key[start..offset].trim_end()));
                }
                parts.push(Part::Arrow(icon));
            }
            None if word.is_empty() => {}
            None => {
                run_start.get_or_insert(offset);
            }
        }
        offset = end + 1;
    }
    if let Some(start) = run_start {
        parts.push(Part::Words(&key[start..]));
    }
    parts
}

/// The width of `key`'s face in `font`.
pub fn width(ui: &Ui, key: &str, font: &FontId) -> f32 {
    let gap = font.size * GAP_EM;
    let spaced: f32 = parts(key)
        .iter()
        .map(|part| match part {
            Part::Words(words) => crate::elide::width(ui, &said(words), font.clone()) + gap,
            Part::Arrow(_) => font.size * ARROW_EM + gap,
        })
        .sum();
    (spaced - gap).max(0.0)
}

/// Paints `key`'s face in `font` and `ink`, centred on `center`.
pub fn paint(ui: &Ui, key: &str, font: &FontId, ink: Color32, center: Pos2) {
    let gap = font.size * GAP_EM;
    let mut x = center.x - width(ui, key, font) / 2.0;
    for part in parts(key) {
        match part {
            Part::Words(words) => {
                let galley = text::line(ui, &said(words), font.clone(), ink, f32::INFINITY);
                let size = galley.size();
                ui.painter().galley(pos2(x, center.y - size.y / 2.0), galley, ink);
                x += size.x;
            }
            Part::Arrow(icon) => {
                let side = font.size * ARROW_EM;
                icons::paint(ui.painter(), icon, pos2(x + side / 2.0, center.y), side, ink);
                x += side;
            }
        }
        x += gap;
    }
}

#[cfg(test)]
mod tests {
    use ui_theme::theme::icons;

    use super::{Part, parts};

    #[test]
    fn the_arrow_keys_names_become_arrows_and_other_words_stay() {
        assert_eq!(parts("Space"), [Part::Words("Space")]);
        assert_eq!(parts("Up"), [Part::Arrow(icons::ARROW_UP)]);
        assert_eq!(
            parts("Left Right"),
            [Part::Arrow(icons::ARROW_LEFT), Part::Arrow(icons::ARROW_RIGHT)]
        );
        assert_eq!(
            parts("Ctrl + Shift + Down"),
            [Part::Words("Ctrl + Shift +"), Part::Arrow(icons::ARROW_DOWN)]
        );
        assert_eq!(parts("J L"), [Part::Words("J L")], "letters stay words");
        assert_eq!(parts("Leftover"), [Part::Words("Leftover")], "only whole words");
    }
}
