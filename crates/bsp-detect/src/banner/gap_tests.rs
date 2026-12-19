//! Must-tests of words of several parts (module doc, Words of several parts) and of a name's
//! class beside a white word, on the shipped Apex Legends profile's own masks: a word drawn in
//! two parts further apart than `word.max_gap`, a word at the end of a longer line, the knock's
//! name in each colour the footage showed, and a word that counts beside its own name class only.

use bsp_model::event::Event;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::Detector;
use crate::profile::{Profile, TextMask, shipped};
use crate::synthetic::{Crop, WHITE, line_top};

/// The enemy name colours the notice showed: the default red, and a pink and a yellow (the
/// brightest tenth of the name's cells), and white.
const RED: [u8; 3] = [212, 65, 56];
const PINK: [u8; 3] = [179, 145, 145];
const YELLOW: [u8; 3] = [172, 172, 91];
/// Dark ground: a white speck of noise within the word gap would join the word.
const GROUND: [u8; 3] = [40, 44, 48];
/// The empty cells between a word and its name.
const NAME_GAP: usize = 6;
/// Letters of the drawn name.
const LETTERS: usize = 7;

fn profile() -> Profile {
    shipped::apex_legends()
}

fn mask(profile: &Profile, word: &str) -> TextMask {
    profile.banner().unwrap().actions.iter().find(|a| a.word == word).unwrap().mask.clone()
}

/// The mask's columns `cols` as a mask of their own.
fn part(mask: &TextMask, cols: std::ops::Range<u16>) -> TextMask {
    TextMask::new(cols.end - cols.start, mask.height(), |x, y| mask.get(cols.start + x, y))
}

/// The widest run of empty columns inside `mask`: where its words part.
fn widest_gap(mask: &TextMask) -> std::ops::Range<u16> {
    let empty: Vec<bool> = mask.column_counts().map(|c| c == 0).collect();
    let (mut best, mut start) = (0..0, None);
    for (x, &is_empty) in (0_u16..).zip(&empty) {
        match (is_empty, start) {
            (true, None) => start = Some(x),
            (false, Some(s)) => {
                if x - s > best.end - best.start {
                    best = s..x;
                }
                start = None;
            }
            _ => {}
        }
    }
    best
}

/// Draws the `pieces` (masks) from about the banner's centre, each `gaps[i]` empty cells after
/// the one before it, then the name in `name` after [`NAME_GAP`].
fn line(profile: &Profile, pieces: &[TextMask], gaps: &[usize], name: [u8; 3]) -> Crop {
    let spec = profile.banner().unwrap();
    let mut crop = Crop::even(profile, GROUND);
    let top = line_top(profile) - usize::from(spec.word.line_pad);
    let words: usize =
        pieces.iter().map(|p| usize::from(p.width())).sum::<usize>() + gaps.iter().sum::<usize>();
    let total = words + NAME_GAP + LETTERS * 7;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a fraction of the grid width"
    )]
    let centre = (spec.centre.at * f32::from(spec.region.grid_w)) as usize;
    let mut left = centre - total / 2;
    for (i, piece) in pieces.iter().enumerate() {
        if i > 0 {
            left += gaps[i - 1];
        }
        crop.draw_mask(piece, left, top, WHITE);
        left += usize::from(piece.width());
    }
    crop.draw_name(left + NAME_GAP, LETTERS, name);
    crop
}

/// The kinds of the events of 10 ticks at 10 Hz on `crop`.
fn kinds(profile: &Profile, crop: &Crop) -> Vec<&'static str> {
    let mut detector = Detector::new(profile);
    let masks = [crop.masks(profile)];
    let fired: Vec<Event> = (0..10)
        .filter_map(|i| {
            detector.tick(Timestamp::default() + TimeSpan::from_millis(100 * i), &masks)
        })
        .collect();
    fired.iter().map(|e| e.kind.id()).collect()
}

/// `ASSIST, KNOCKED DOWN` with its parts further apart than `word.max_gap`, as a 1080p picture
/// sets them. Regression: the rule read `KNOCKED DOWN` beside the white name and no assist
/// (20 assists missed on an evaluation run, three of them read as knocks). The
/// profile's mask is the word as drawn, so the test checks the reading, not the correlation.
#[test]
fn an_assist_in_two_parts_is_read_whole() {
    let profile = profile();
    let spec = profile.banner().unwrap();
    let whole = mask(&profile, "ASSIST, KNOCKED DOWN");
    let gap = widest_gap(&whole);
    let pieces = [part(&whole, 0..gap.start), part(&whole, gap.end..whole.width())];
    let apart = usize::from(spec.word.max_gap) + 3;
    let word_gap = spec.actions.iter().find(|a| a.word == "ASSIST, KNOCKED DOWN").unwrap();
    assert!(apart <= usize::from(word_gap.word_gap.unwrap()));
    let left = usize::from(pieces[0].width());
    let width = left + apart + usize::from(pieces[1].width());
    let split = TextMask::new(u16::try_from(width).unwrap(), whole.height(), |x, y| {
        let x = usize::from(x);
        if x < left {
            pieces[0].get(u16::try_from(x).unwrap(), y)
        } else if x >= left + apart {
            pieces[1].get(u16::try_from(x - left - apart).unwrap(), y)
        } else {
            false
        }
    });
    let with_split_mask = |drop_gap: bool| {
        let mut files = shipped::edited(shipped::apex_legends_files(), |json| {
            if drop_gap {
                for action in json["banner"]["actions"].as_array_mut().unwrap() {
                    action.as_object_mut().unwrap().remove("word_gap");
                }
            }
        });
        let (_, png) = files.iter_mut().find(|(name, _)| name == "assist_knocked.png").unwrap();
        *png = split.to_png().unwrap();
        shipped::rehash(&mut files);
        shipped::load(&files, shipped::game("apex-legends").events).expect("the profile loads")
    };
    let gapped = with_split_mask(false);
    assert_eq!(kinds(&gapped, &line(&gapped, &pieces, &[apart], WHITE)), ["assist"]);
    // Without the action's own gap the parts are read apart: no assist, as in version 1.
    let plain = with_split_mask(true);
    assert!(!kinds(&plain, &line(&plain, &pieces, &[apart], WHITE)).contains(&"assist"));
}

/// `ENEMY SQUAD ELIMINATED +50`, Wildcard's line for a squad another squad wiped, with the white
/// points where a name stands. Regression: its last word read as the player's elimination
/// (four false eliminations on an evaluation run). The same word alone still fires.
#[test]
fn a_word_at_the_end_of_a_longer_line_is_not_read_alone() {
    let profile = profile();
    let spec = profile.banner().unwrap();
    let eliminated = mask(&profile, "ELIMINATED");
    // `ENEMY SQUAD`: `SQUAD` of the squad wipe's mask, the part before its widest gap.
    let squad_wipe = mask(&profile, "SQUAD WIPE");
    let before = part(&squad_wipe, 0..widest_gap(&squad_wipe).start);
    let apart = usize::from(spec.word.max_gap) + 3;
    let longer = line(&profile, &[before, eliminated.clone()], &[apart], WHITE);
    assert_eq!(kinds(&profile, &longer), Vec::<&str>::new());
    assert_eq!(kinds(&profile, &line(&profile, &[eliminated], &[], WHITE)), ["kill"]);
}

/// The knock and the elimination fire whatever the name's colour: enemy names can show pink, yellow
/// or white instead of red, and version 1, which read a red name only, lost 10 of its 11 knocks.
#[test]
fn a_knock_and_an_elimination_fire_whatever_the_names_colour() {
    let profile = profile();
    for word in ["KNOCKED DOWN", "ELIMINATED"] {
        let kind = if word == "ELIMINATED" { "kill" } else { "knock" };
        for colour in [RED, PINK, YELLOW, WHITE] {
            let crop = line(&profile, &[mask(&profile, word)], &[], colour);
            assert_eq!(kinds(&profile, &crop), [kind], "{word} {colour:?}");
        }
    }
}

/// A word gap belongs to a word with a name beside it: a tag that stands alone has no name to
/// read its word up to.
#[test]
fn a_word_gap_on_a_word_that_stands_alone_is_refused() {
    let files = shipped::edited(shipped::battlefield_6_files(), |json| {
        let actions = json["banner"]["actions"].as_array_mut().unwrap();
        let alone = actions.iter_mut().find(|a| a["alone"] == true).unwrap();
        alone["word_gap"] = 12.into();
    });
    let events = shipped::game("battlefield-6").events;
    assert!(shipped::load(&files, events).is_err());
}

/// Control's `KILLED` (`name_class_only`) counts beside the enemy's red name only. Regression:
/// read beside a name of any class, the short word fired on white point lines (`SHARED EVO TO
/// WEAPONS +9`, `CRATE REVEAL +50`).
#[test]
fn a_word_marked_name_class_only_needs_a_name_of_its_class() {
    let profile = profile();
    let killed = mask(&profile, "KILLED");
    assert_eq!(kinds(&profile, &line(&profile, std::slice::from_ref(&killed), &[], RED)), ["kill"]);
    assert_eq!(kinds(&profile, &line(&profile, &[killed], &[], WHITE)), Vec::<&str>::new());
}

/// `name_class_only` belongs to a word with a name beside it.
#[test]
fn name_class_only_on_a_word_that_stands_alone_is_refused() {
    let files = shipped::edited(shipped::battlefield_6_files(), |json| {
        let actions = json["banner"]["actions"].as_array_mut().unwrap();
        let alone = actions.iter_mut().find(|a| a["alone"] == true).unwrap();
        alone["name_class_only"] = true.into();
    });
    let events = shipped::game("battlefield-6").events;
    assert!(shipped::load(&files, events).is_err());
}
