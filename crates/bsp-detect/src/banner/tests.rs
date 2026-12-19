//! Must-tests of the banner rule on synthetic crops (rule `testing`, Detector rules): the shipped
//! profile's own masks and colours, drawn into noise, reduced by the CPU reference.

use bsp_model::detect::ClassMasks;
use bsp_model::event::Event;
use bsp_model::time::{TimeSpan, Timestamp};

use super::Candidate;
use super::bits::Run;
use crate::Detector;
use crate::profile::{Profile, TextMask, shipped};
use crate::synthetic::{
    Crop, ENEMY, SQUADS, TEAM, WHITE, YELLOW, banner, banner_on, dead_masks, off_centre_shift,
    small_shift,
};

fn profile() -> Profile {
    shipped::the_finals()
}

fn mask(profile: &Profile, word: &str) -> TextMask {
    profile.banner().unwrap().actions.iter().find(|a| a.word == word).unwrap().mask.clone()
}

/// The events of `ticks` ticks at 10 Hz on the same crop.
fn events(profile: &Profile, crop: &crate::synthetic::Crop, ticks: i64) -> Vec<Event> {
    let mut detector = Detector::new(profile);
    let masks = [crop.masks(profile)];
    (0..ticks)
        .filter_map(|i| {
            detector.tick(Timestamp::default() + TimeSpan::from_millis(100 * i), &masks)
        })
        .collect()
}

#[test]
fn each_action_word_with_its_name_colour_fires_its_event_at_the_first_tick() {
    let profile = profile();
    let cases =
        [("ELIMINATED", ENEMY, "kill"), ("ASSIST", ENEMY, "assist"), ("REVIVE", TEAM, "revive")];
    for (word, colour, kind) in cases {
        let crop = banner(&profile, &mask(&profile, word), colour, 0);
        let fired = events(&profile, &crop, 10);
        assert_eq!(fired.len(), 1, "{word}: {fired:?}");
        assert_eq!(fired[0].kind.id(), kind, "{word}");
        assert_eq!(fired[0].time, Timestamp::default(), "{word}");
    }
}

/// Every measured name colour with its channels in each of the six orders (all hues at the
/// measured saturation and brightness), and the HUD's own yellow.
fn hues() -> Vec<[u8; 3]> {
    let orders = [[0, 1, 2], [1, 2, 0], [2, 0, 1], [1, 0, 2], [2, 1, 0], [0, 2, 1]];
    let measured = [ENEMY, TEAM].into_iter().chain(SQUADS);
    let mut hues: Vec<[u8; 3]> =
        measured.flat_map(|colour| orders.map(|order| order.map(|c| colour[c]))).collect();
    hues.push(YELLOW);
    hues
}

/// The word alone names the event. Regressions: in the four-team modes the name has its
/// team's colour, and a class that knew only the two-team crimson saw no name (four manual
/// clips); a colour-blind setting changes the palette again, and a name
/// class per event kind would drop every banner whose name left its class or, worse, take the
/// kind from the colour.
#[test]
fn each_action_word_fires_its_event_whatever_the_names_hue() {
    let profile = profile();
    let cases = [("ELIMINATED", "kill"), ("ASSIST", "assist"), ("REVIVE", "revive")];
    for colour in hues() {
        for (word, kind) in cases {
            let crop = banner(&profile, &mask(&profile, word), colour, 0);
            let fired = events(&profile, &crop, 10);
            assert_eq!(fired.len(), 1, "{word} {colour:?}: {fired:?}");
            assert_eq!(fired[0].kind.id(), kind, "{word} {colour:?}");
        }
    }
}

/// Whether the player is dead after `ticks` ticks with the respawn bar in `bar` and the header
/// in `header` on their lit rows and on `clear` of their clear rows.
fn dead_after(profile: &Profile, ticks: i64, bar: [u8; 3], header: [u8; 3], clear: f32) -> bool {
    let mut detector = Detector::new(profile);
    let masks = [
        crate::synthetic::Crop::noise(profile, 0x5eed).masks(profile),
        dead_masks(profile, 0, bar, 1.0, clear),
        dead_masks(profile, 1, header, 1.0, clear),
    ];
    for i in 0..ticks {
        detector.tick(Timestamp::default() + TimeSpan::from_millis(100 * i), &masks);
    }
    detector.is_dead()
}

/// The dead-state elements count in whatever hue the game's palette gives them: their
/// place tells them from the scene, not crimson. In one hue they count at once, in two once
/// they stayed. A surface that covers the rows beside an element too is no element, in any hue.
#[test]
fn the_dead_state_elements_count_in_any_hue() {
    let profile = profile();
    for colour in hues() {
        assert!(dead_after(&profile, 1, colour, colour, 0.0), "{colour:?}");
        assert!(!dead_after(&profile, 10, colour, colour, 1.0), "a surface in {colour:?}");
    }
    // The bar up and something of another hue on the header's rows: three death cameras
    // of the test clips read so for a tick or two.
    for (bar, header) in [(ENEMY, TEAM), (YELLOW, ENEMY)] {
        assert!(!dead_after(&profile, 4, bar, header, 0.0), "{bar:?} and {header:?} at first");
        assert!(dead_after(&profile, 5, bar, header, 0.0), "{bar:?} and {header:?} that stay");
        assert!(!dead_after(&profile, 10, bar, header, 1.0), "surfaces in {bar:?}, {header:?}");
    }
}

const KINDS: [(&str, &str); 3] =
    [("ELIMINATED", "kill"), ("ASSIST", "assist"), ("REVIVE", "revive")];

/// Dark even ground, and a sunlit sand floor.
const DARK: [u8; 3] = [40, 44, 52];
const SAND: [u8; 3] = [240, 200, 90];

/// The local-contrast layout reads what the colour classes cannot: a name that is not
/// saturated and bright (grey, white, the pale peach a team colour is reported to have) and a
/// word that is not white. The colour layout finds none of these banners: no class holds the
/// name, or none holds the word.
#[test]
fn pale_names_and_words_of_any_colour_fire_on_even_ground() {
    let profile = profile();
    let pale = [[150, 150, 150], WHITE, [255, 218, 185], [120, 90, 80]];
    for (word, kind) in KINDS {
        let word_mask = mask(&profile, word);
        for name in pale {
            let fired = events(&profile, &banner_on(&profile, &word_mask, [WHITE, name], DARK), 10);
            assert_eq!(fired.len(), 1, "{word} with a name in {name:?}: {fired:?}");
            assert_eq!(fired[0].kind.id(), kind, "{word} with a name in {name:?}");
        }
        for ink in [YELLOW, TEAM, [150, 150, 150]] {
            let fired = events(&profile, &banner_on(&profile, &word_mask, [ink, ENEMY], DARK), 10);
            assert_eq!(fired.len(), 1, "{word} in {ink:?}: {fired:?}");
            assert_eq!(fired[0].kind.id(), kind, "{word} in {ink:?}");
        }
    }
}

/// A name over ground of its own hue class. Regression (recoloured copies of one banner):
/// `ELIMINATED BRIGHTSOLDIER` in orange over a sunlit sand floor was missed in 12 of 16 recolours,
/// wherever name and floor fell into one colour class and the name's run was the whole line. The
/// name still stands out against the floor above and below it.
#[test]
fn a_name_over_even_ground_of_its_own_hue_class_fires() {
    let profile = profile();
    let orange = SQUADS[0];
    // Every hue: the channels of name and ground in each of the six orders.
    for order in [[0, 1, 2], [1, 2, 0], [2, 0, 1], [1, 0, 2], [2, 1, 0], [0, 2, 1]] {
        let turned = |colour: [u8; 3]| order.map(|c| colour[c]);
        // The orange name on the sand, which share a colour class in some orders, and on
        // crimson ground, which shares its class in every order.
        for (name, ground) in [(turned(orange), turned(SAND)), (turned(orange), turned(ENEMY))] {
            for (word, kind) in KINDS {
                let crop = banner_on(&profile, &mask(&profile, word), [WHITE, name], ground);
                let fired = events(&profile, &crop, 10);
                assert_eq!(fired.len(), 1, "{word} {name:?} on {ground:?}: {fired:?}");
                assert_eq!(fired[0].kind.id(), kind, "{word} {name:?} on {ground:?}");
            }
        }
    }
}

/// Text needs ground to stand out against: a word and a name that differ from the ground by
/// less than the contrast class asks are no banner, and neither is a word with nothing beside
/// it or even ground alone.
#[test]
fn text_too_close_to_its_ground_and_a_word_alone_do_not_fire() {
    let profile = profile();
    for word in ["ELIMINATED", "ASSIST", "REVIVE"] {
        let word_mask = mask(&profile, word);
        let faint = banner_on(&profile, &word_mask, [[230, 230, 226], [222, 214, 240]], WHITE);
        assert_eq!(events(&profile, &faint, 10), [], "{word} on white");
        let alone = banner_on(&profile, &word_mask, [WHITE, DARK], DARK);
        assert_eq!(events(&profile, &alone, 10), [], "{word} alone");
    }
    assert_eq!(events(&profile, &Crop::even(&profile, SAND), 10), []);
}

#[test]
fn a_banner_off_centre_does_not_fire() {
    let profile = profile();
    let word = mask(&profile, "ELIMINATED");
    let off = off_centre_shift(&profile);
    for shift in [-off, off] {
        let crop = banner(&profile, &word, ENEMY, shift);
        assert_eq!(events(&profile, &crop, 10), [], "shift {shift}");
    }
    // A small offset (a long name or the bounty after it moves the banner) still fires.
    for shift in [-small_shift(&profile), small_shift(&profile)] {
        let crop = banner(&profile, &word, ENEMY, shift);
        assert_eq!(events(&profile, &crop, 10).len(), 1, "shift {shift}");
    }
}

#[test]
fn another_word_of_the_same_width_does_not_fire() {
    let profile = profile();
    let eliminated = mask(&profile, "ELIMINATED");
    let (w, h) = (eliminated.width(), eliminated.height());
    let pad = profile.banner().unwrap().word.line_pad;
    // The word mirrored, and bars of the word's ink in a regular pattern on its text rows.
    let mirrored = TextMask::new(w, h, |x, y| eliminated.get(w - 1 - x, y));
    let bars = TextMask::new(w, h, |x, y| x % 9 < 4 && (pad..h - pad).contains(&y));
    for (name, word) in [("mirrored", mirrored), ("bars", bars)] {
        let crop = banner(&profile, &word, ENEMY, 0);
        assert_eq!(events(&profile, &crop, 10), [], "{name}");
    }
}

/// Two candidates on one word are two bands' views of it, and the fuller one is read whatever the
/// scores. Regression (a recoloured copy of a clip): a second band two rows into the line saw the
/// top of `ASSIST`, which read `REVIVE` at 0.74 against the whole word's 0.72 on three ticks, and
/// one banner fired a revive and a second assist.
#[test]
fn the_fuller_view_of_one_word_is_the_hit_whatever_it_scores() {
    use super::BannerHit;
    let hit = |action: u8, score: f32, band_top: u16, word: (u16, u16), word_cells: u32| {
        let word = Run { left: word.0, right: word.1 };
        let layout = Candidate {
            word_class: 0,
            name_class: 1,
            band_top,
            word,
            name: Some(Run { left: 189, right: 238 }),
        };
        BannerHit {
            action,
            event: shipped::kind("the-finals", "assist"),
            score,
            rank: 0,
            layout,
            word_cells,
        }
    };
    let whole = hit(1, 0.716, 29, (145, 178), 310);
    let top = hit(2, 0.737, 20, (147, 178), 95);
    assert!(whole.beats(&top, None) && !top.beats(&whole, None));
    // The same view of the word, and words that share no column: the better score.
    let other_band = hit(1, 0.80, 28, (145, 178), 310);
    assert!(other_band.beats(&whole, None) && !whole.beats(&other_band, None));
    let elsewhere = hit(2, 0.737, 50, (40, 80), 95);
    assert!(elsewhere.beats(&whole, None) && !whole.beats(&elsewhere, None));
    // Where the newest banner stands on top, the upper line, whatever the scores; lines less
    // than a band apart are one line, and the score decides.
    let older = hit(1, 0.95, 62, (140, 156), 300);
    let newer = hit(1, 0.80, 28, (120, 134), 300);
    assert!(newer.beats(&older, Some(12)) && !older.beats(&newer, Some(12)));
    assert!(older.beats(&newer, None));
    let near = hit(1, 0.80, 55, (120, 134), 300);
    assert!(older.beats(&near, Some(12)));
}

/// Overwatch draws its elimination on a crimson plate and a save or a shield, white text beside
/// an icon too, on a blue one; before the plate check the skull's mask took the save's icon and
/// fired kills on `SAVED` and `PROTECTED` notices (33 false alarms of an evaluation
/// run). A candidate counts only over the plate's colour between its word and its name.
#[test]
fn a_word_and_name_count_only_on_the_profiles_plate() {
    let profile = Profile::for_game(shipped::game("overwatch"), None).unwrap();
    let spec = profile.banner().unwrap();
    let plate = spec.plate.expect("Overwatch's profile has a plate").class;
    let classes = u8::try_from(profile.classes().len()).unwrap();
    let mut masks = ClassMasks::new(spec.region.grid_w, spec.region.grid_h, classes);
    let word = Run { left: 140, right: 156 };
    let name = Run { left: 166, right: 212 };
    let candidate =
        Candidate { word_class: 0, name_class: 0, band_top: 30, word, name: Some(name) };
    assert!(!super::on_plate(&masks, spec, &candidate), "no plate behind the gap");
    let rows = candidate.band_top..candidate.band_top + spec.band.rows;
    for y in rows.clone() {
        for x in word.right + 1..name.left {
            masks.set(plate, x, y);
        }
    }
    assert!(super::on_plate(&masks, spec, &candidate), "the gap on the plate");
    let alone = Candidate { name: None, ..candidate };
    assert!(super::on_plate(&ClassMasks::new(4, 4, classes), spec, &alone), "no name, no gap");
    masks.clear();
    for y in rows.take(usize::from(spec.band.rows) / 3) {
        for x in word.right + 1..name.left {
            masks.set(plate, x, y);
        }
    }
    assert!(!super::on_plate(&masks, spec, &candidate), "a third of the gap is no plate");
}
