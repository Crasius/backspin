//! Must-tests of the fusion state machine with recorded tick sequences (DT-05). A sequence is a
//! string, one character per tick at 10 Hz: `.` no hit; `A` an `ELIMINATED` banner; `J` the same
//! banner with its word read one cell further right and `H` one cell further left, `j` and `h` the
//! same views at a lower score; `B` an `ELIMINATED` banner whose word begins two cells further
//! right (another name, four cells narrower); `W` one far to the left (a much longer name); `S` an
//! `ASSIST` banner.

use bsp_model::event::{Confidence, EventKind};
use bsp_model::time::{TimeSpan, Timestamp};

use super::{Fusion, Observation};
use crate::profile::{FusionSpec, shipped};

fn spec() -> FusionSpec {
    FusionSpec {
        fire_ticks: 3,
        rearm_ticks: 15,
        new_name_gap_ticks: 3,
        life_ticks: 36,
        word_shift: 1,
        confidence_cap: 90,
    }
}

fn kill() -> EventKind {
    shipped::kind("the-finals", "kill")
}

fn assist() -> EventKind {
    shipped::kind("the-finals", "assist")
}

/// The (tick, kind) of every event the sequence fires.
fn fire(ticks: &str) -> Vec<(i64, EventKind)> {
    let mut fusion = Fusion::new(&spec());
    let mut fired = Vec::new();
    for (i, c) in (0_i64..).zip(ticks.chars()) {
        let time = Timestamp::default() + TimeSpan::from_millis(100 * i);
        let seen = match c {
            'A' => Some((kill(), 0, 111)),
            'J' | 'j' => Some((kill(), 0, 112)),
            'H' | 'h' => Some((kill(), 0, 110)),
            'B' => Some((kill(), 0, 113)),
            'W' => Some((kill(), 0, 90)),
            'S' => Some((assist(), 1, 123)),
            _ => None,
        };
        let seen = seen.map(|(event, action, word_left)| Observation {
            event,
            action,
            rank: 0,
            score: if c.is_ascii_lowercase() { 0.65 } else { 0.8 },
            word_left,
        });
        if let Some(event) = fusion.step(time, seen) {
            let tick = event.time.since(Timestamp::default()).as_millis() / 100;
            fired.push((tick, event.kind));
        }
    }
    fired
}

#[test]
fn a_banner_fires_once_stamped_with_its_first_tick() {
    let fired = fire("..AAAAAAAAAAAAAAAAAAAAAAAAA.....");
    assert_eq!(fired, [(2, kill())]);
}

#[test]
fn an_event_carries_the_banners_first_hit_across_single_missing_ticks() {
    // Regression: ASSIST over an explosion hit with single ticks missing for 2 s; stamped with the
    // firing run, the event lay 2.1 s after the banner.
    assert_eq!(fire("..A.AA.A.AAA"), [(2, kill())]);
    // A gap as long as the one that separates banners starts the stretch again.
    assert_eq!(fire("..A...AAA"), [(6, kill())]);
}

#[test]
fn flicker_inside_a_banner_stays_one_event_and_short_runs_never_fire() {
    assert_eq!(fire("AAA.AA..AAA.A..AAAA"), [(0, kill())]);
    assert_eq!(fire("AA..AA..A.AA"), []);
}

#[test]
fn a_second_kill_whose_word_begins_two_cells_away_is_a_new_event() {
    // Two eliminations 3.2 s apart, the words at columns 113 and 111.
    let fired = fire("AAAAAAAAAAAAAAAAAA....BBBBBBBBBBBBBB");
    assert_eq!(fired, [(0, kill()), (22, kill())]);
}

#[test]
fn another_place_is_a_new_event_with_or_without_a_gap() {
    assert_eq!(fire("AAAAAA....WWWWW"), [(0, kill()), (10, kill())]);
    // Regression: the contrast layout read the old banner as it faded and the new one as it came,
    // two empty ticks between them where the colour classes left five; a place compared only after
    // a gap merged the second kill into the first.
    assert_eq!(fire("AAAAAA..WWWWW"), [(0, kill()), (8, kill())]);
    assert_eq!(fire("AAAAAAWWWWWBBBBB"), [(0, kill()), (6, kill()), (11, kill())]);
    // Hits that agree on no place are no banner.
    assert_eq!(fire("AAAAAAWBWBWBAAA"), [(0, kill())]);
}

#[test]
fn a_banner_at_the_same_place_returns_as_the_same_banner_until_the_region_clears() {
    assert_eq!(fire("AAAAA.....AAAAA"), [(0, kill())]);
    let after_rearm = format!("AAAAA{}AAAAA", ".".repeat(15));
    assert_eq!(fire(&after_rearm), [(0, kill()), (20, kill())]);
}

#[test]
fn a_returning_banner_is_known_by_its_words_place_whatever_its_name_reads() {
    // Regressions (recoloured copies of the test clips, four banners). Each banner came back after
    // a gap with its name read 4 to 8 cells wider or with another column profile, the ground behind
    // it joined to its cells, and fired a second time; its word began where it had, within a cell.
    assert_eq!(fire("AAAAAA....JJJJJ"), [(0, kill())]);
    assert_eq!(fire("AAA..............JAJAJ"), [(0, kill())]);
}

#[test]
fn a_second_kill_at_the_first_ones_place_fires_once_its_banner_outlives_the_first() {
    // Two victims with names of one width: the words begin at one column. The game rebuilds the
    // banner with a few empty ticks (here three).
    let pair = |first: usize, gap: usize, second: usize| {
        format!("{}{}{}", "A".repeat(first), ".".repeat(gap), "A".repeat(second))
    };
    // The first banner ran its 2.9 s: the second is new with its third hit, at its own time.
    assert_eq!(fire(&pair(29, 3, 29)), [(0, kill()), (32, kill())]);
    // The second kill 1.7 s after the first (four empty ticks between the banners): it fires when
    // its banner is seen later than the first could be, stamped with its start.
    assert_eq!(fire(&pair(17, 4, 29)), [(0, kill()), (21, kill())]);
    // And a third.
    let three = format!("{}....{}", pair(17, 4, 20), "A".repeat(29));
    assert_eq!(fire(&three), [(0, kill()), (21, kill()), (45, kill())]);
    // One banner with gaps over busy ground stays one event for its whole life.
    assert_eq!(fire("AAAAA....AAAA.....AAAAA....AAAAAA"), [(0, kill())]);
    assert_eq!(fire(&pair(10, 14, 12)), [(0, kill())]);
    // Hits past the life without a gap before them: stamped with the first of them.
    assert_eq!(fire(&"A".repeat(45)), [(0, kill()), (37, kill())]);
}

#[test]
fn a_banners_views_lie_about_its_clearest_one_and_do_not_creep() {
    // Views at 111 and 112 are one banner; 113 is two cells from where the banner's clearest
    // view began, so it is another banner, although it is one cell from the last view.
    assert_eq!(fire("AAAJJJ....BBBBB"), [(0, kill()), (10, kill())]);
    assert_eq!(fire("AAABAA....BBBBB"), [(0, kill()), (10, kill())]);
    // Regression (enemy colours to yellow): the word read a cell right of its place for a tick and
    // a cell left of it while the banner faded; views held to each other took the fading ones for
    // another banner, which fired.
    assert_eq!(fire("AAJAhhhhA....AAAA"), [(0, kill())]);
    // A faint first view a cell off: the clearer view gives the place.
    assert_eq!(fire("hAAAAJJ"), [(0, kill())]);
    assert_eq!(fire("hhhJJJJ"), [(0, kill()), (3, kill())]);
}

#[test]
fn a_returning_banner_misread_at_first_stays_the_same_banner() {
    // Regression: THENOBLEOILBARON came back after 6 empty ticks read through the purple wall
    // behind it for two ticks, and fired again.
    assert_eq!(fire("AAAAAA......WWAAAAA"), [(0, kill())]);
    // The doubt ends with the gap that follows it.
    assert_eq!(fire("AAAAAA....WW....AAAAA"), [(0, kill())]);
}

#[test]
fn a_new_banner_after_a_gap_fires_with_its_first_hit_even_with_a_tick_missing() {
    assert_eq!(fire("AAAAAA....B.BBBBB"), [(0, kill()), (10, kill())]);
    // Two differing hits and then nothing: no event.
    assert_eq!(fire("AAAAAA....BB......"), [(0, kill())]);
}

#[test]
fn another_action_word_is_a_new_event_without_a_gap() {
    assert_eq!(fire("SSSSSAAAAA"), [(0, assist()), (5, kill())]);
    // A banner too short to fire, replaced by another word.
    assert_eq!(fire("SSAAAAA"), [(2, kill())]);
}

#[test]
fn a_word_misread_for_a_tick_does_not_start_the_banner_again() {
    // Regression: one tick in the middle of a `REVIVE` banner read `ASSIST` at 0.68. The other word
    // started a new banner at once, the next tick's right word another, and three ticks later the
    // same banner fired a second time.
    assert_eq!(fire("AAAAAASAAAAAA"), [(0, kill())]);
    assert_eq!(fire("AAAAAASSAAAAAA"), [(0, kill())]);
    // Misread on its first tick: the event is the word that stays.
    assert_eq!(fire("SAAAAA"), [(1, kill())]);
}

#[test]
fn confidence_is_the_best_score_of_the_run_capped() {
    let mut fusion = Fusion::new(&spec());
    let mut last = None;
    for (i, score) in (0_i64..).zip([0.65, 0.72, 0.7]) {
        let seen = Observation { event: kill(), action: 0, rank: 0, score, word_left: 111 };
        last = fusion.step(Timestamp::default() + TimeSpan::from_millis(100 * i), Some(seen));
    }
    assert_eq!(last.map(|e| e.confidence), Some(Confidence::from_percent(72)));
    let mut capped = Fusion::new(&spec());
    let seen = Observation { event: kill(), action: 0, rank: 0, score: 0.99, word_left: 111 };
    let fired = (0..3).find_map(|_| capped.step(Timestamp::default(), Some(seen)));
    assert_eq!(fired.map(|e| e.confidence), Some(Confidence::from_percent(90)));
}
