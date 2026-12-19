//! Must-tests of the banner rule on a row of score tags: the shipped Battlefield 6
//! profile's own masks, drawn on even ground and reduced by the CPU reference. A tag is a word
//! that stands alone, or a word with its count or its second word beside it.

use bsp_model::event::Event;
use bsp_model::time::{TimeSpan, Timestamp};

use super::BannerRule;
use crate::Detector;
use crate::profile::{Profile, TextMask, shipped};
use crate::synthetic::{Crop, WHITE, line_top};

/// Dark ground, far below the brightness the profile's text class asks for.
const GROUND: [u8; 3] = [40, 44, 48];
/// The cells between a word and its count (`KILL x2`), and between the two words of a tag
/// (`DAMAGE ASSIST`), as the game draws them on 2560 x 1440.
const COUNT_GAP: usize = 7;
const WORD_GAP: usize = 9;
/// The cells between the words of two tags: both frames and the space between them.
const TAG_GAP: usize = 28;
/// Glyphs of [`Crop::draw_name`] about as wide as `x2` and as `ASSIST`.
const COUNT: usize = 2;
const SECOND_WORD: usize = 5;

fn profile() -> Profile {
    shipped::battlefield_6()
}

fn mask(profile: &Profile, word: &str) -> TextMask {
    profile.banner().unwrap().actions.iter().find(|a| a.word == word).unwrap().mask.clone()
}

/// Draws `word` from `left` on the crop's text line in `colour`; returns the column after it.
fn draw(crop: &mut Crop, profile: &Profile, word: &str, left: usize, colour: [u8; 3]) -> usize {
    let mask = mask(profile, word);
    let top = line_top(profile) - usize::from(profile.banner().unwrap().word.line_pad);
    crop.draw_mask(&mask, left, top, colour);
    left + usize::from(mask.width())
}

/// The word and the id of the event's kind the rule reads on `crop`.
fn read(profile: &Profile, crop: &Crop) -> Option<(String, &'static str)> {
    let spec = profile.banner()?;
    let hit = BannerRule::new(spec).scan(&crop.masks(profile))?;
    let action = &spec.actions[usize::from(hit.action)];
    Some((action.word.clone(), hit.event.id()))
}

/// The events of `ticks` ticks at 10 Hz on the same crop.
fn events(profile: &Profile, crop: &Crop, ticks: i64) -> Vec<Event> {
    let mut detector = Detector::new(profile);
    let masks = [crop.masks(profile)];
    (0..ticks)
        .filter_map(|i| {
            detector.tick(Timestamp::default() + TimeSpan::from_millis(100 * i), &masks)
        })
        .collect()
}

#[test]
fn each_kill_tag_alone_fires_its_kill_at_the_first_tick() {
    let profile = profile();
    for (word, kind) in [("KILL", "kill"), ("HEADSHOT", "headshot")] {
        let mut crop = Crop::even(&profile, GROUND);
        draw(&mut crop, &profile, word, 300, WHITE);
        assert_eq!(read(&profile, &crop), Some((word.to_owned(), kind)));
        let fired = events(&profile, &crop, 10);
        assert_eq!(fired.len(), 1, "{word}: {fired:?}");
        assert_eq!(fired[0].kind.id(), kind, "{word}");
        assert_eq!(fired[0].time, Timestamp::default(), "{word}");
    }
}

#[test]
fn a_count_beside_a_kill_tag_reads_as_the_count() {
    let profile = profile();
    for (word, count, kind) in
        [("KILL", "KILL x2", "kill"), ("HEADSHOT", "HEADSHOT x2", "headshot")]
    {
        let mut crop = Crop::even(&profile, GROUND);
        let end = draw(&mut crop, &profile, word, 200, WHITE);
        crop.draw_name(end + COUNT_GAP, COUNT, WHITE);
        assert_eq!(read(&profile, &crop), Some((count.to_owned(), kind)));
    }
}

/// `DAMAGE` is an assist only left of `ASSIST`. Regression (public footage): `VEHICLE DAMAGE x2`
/// read as an assist while the name beside `DAMAGE` could have any width.
#[test]
fn damage_is_an_assist_beside_its_second_word_and_nothing_beside_a_count_or_alone() {
    let profile = profile();
    let mut crop = Crop::even(&profile, GROUND);
    let end = draw(&mut crop, &profile, "DAMAGE ASSIST", 150, WHITE);
    crop.draw_name(end + WORD_GAP, SECOND_WORD, WHITE);
    assert_eq!(read(&profile, &crop), Some(("DAMAGE ASSIST".to_owned(), "assist")));

    let mut counted = Crop::even(&profile, GROUND);
    let end = draw(&mut counted, &profile, "DAMAGE ASSIST", 150, WHITE);
    counted.draw_name(end + COUNT_GAP, COUNT, WHITE);
    assert_eq!(read(&profile, &counted), None, "VEHICLE DAMAGE x2");

    let mut alone = Crop::even(&profile, GROUND);
    draw(&mut alone, &profile, "DAMAGE ASSIST", 150, WHITE);
    assert_eq!(read(&profile, &alone), None, "VEHICLE DAMAGE");
}

/// The kill tag names a row it shares with the assist tag, on whichever side it stands and
/// although the assist's layout is read first.
#[test]
fn the_kill_tag_names_a_row_it_shares_with_an_assist_tag() {
    let profile = profile();
    let kill = Some(("KILL".to_owned(), "kill"));
    let mut crop = Crop::even(&profile, GROUND);
    let end = draw(&mut crop, &profile, "DAMAGE ASSIST", 60, WHITE);
    let end = crop.draw_name(end + WORD_GAP, SECOND_WORD, WHITE) + 1;
    draw(&mut crop, &profile, "KILL", end + TAG_GAP, WHITE);
    assert_eq!(read(&profile, &crop), kill);

    let mut crop = Crop::even(&profile, GROUND);
    let end = draw(&mut crop, &profile, "KILL", 60, WHITE);
    let end = draw(&mut crop, &profile, "DAMAGE ASSIST", end + TAG_GAP, WHITE);
    crop.draw_name(end + WORD_GAP, SECOND_WORD, WHITE);
    assert_eq!(read(&profile, &crop), kill);
}

/// Regression: the row had grown past the region's left edge, and what the edge left of `VEHICLE`
/// was as wide as `KILL` and scored 0.72 to 0.77 as it.
#[test]
fn a_word_the_regions_edge_cuts_off_is_not_read() {
    let profile = profile();
    let grid_w = usize::from(profile.banner().unwrap().region.grid_w);
    let width = usize::from(mask(&profile, "KILL").width());
    for left in [0, grid_w - width] {
        let mut crop = Crop::even(&profile, GROUND);
        draw(&mut crop, &profile, "KILL", left, WHITE);
        assert_eq!(read(&profile, &crop), None, "at {left}");
    }
    let mut crop = Crop::even(&profile, GROUND);
    draw(&mut crop, &profile, "KILL", 1, WHITE);
    assert!(read(&profile, &crop).is_some(), "one cell inside");
}

/// The HUD's text has the colour the player chose (white on most of the public videos, a yellow
/// green on two), so the class asks for bright text, not for a hue.
#[test]
fn a_tag_reads_in_any_bright_colour_and_not_in_a_dim_one() {
    let profile = profile();
    let bright = [WHITE, [226, 230, 60], [60, 230, 226], [230, 60, 226], [255, 120, 40]];
    for colour in bright {
        let mut crop = Crop::even(&profile, GROUND);
        draw(&mut crop, &profile, "KILL", 300, colour);
        assert!(read(&profile, &crop).is_some(), "{colour:?}");
    }
    let mut crop = Crop::even(&profile, GROUND);
    draw(&mut crop, &profile, "KILL", 300, [120, 120, 120]);
    assert_eq!(read(&profile, &crop), None, "dim text");
}

/// The row stands lower the more the popup shows above it (icons, the victim's name).
#[test]
fn a_tag_reads_on_every_row_the_popup_puts_it() {
    let profile = profile();
    let spec = profile.banner().unwrap();
    let kill = mask(&profile, "KILL");
    let pad = spec.word.line_pad;
    for band_top in [spec.band.top[0] + pad, spec.band.top[1] - pad] {
        let mut crop = Crop::even(&profile, GROUND);
        crop.draw_mask(&kill, 300, usize::from(band_top - pad), WHITE);
        assert!(read(&profile, &crop).is_some(), "band at {band_top}");
    }
}
