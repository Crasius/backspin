//! Must-tests of fusion on a profile that ranks its actions, with tick sequences as in
//! [`super::tests`]: `.` no hit; `K` the tag `KILL` (rank 1); `X` its count `KILL x2` (rank 2);
//! `D` the tag `DAMAGE ASSIST` (rank 0). The tags move along their row as others join them, so
//! the profile takes every place for one (`word_shift` as wide as the grid).

use bsp_model::event::EventKind;
use bsp_model::time::{TimeSpan, Timestamp};

use super::{Fusion, Observation};
use crate::profile::{FusionSpec, shipped};

const LIFE: usize = 38;

fn spec() -> FusionSpec {
    FusionSpec {
        fire_ticks: 2,
        rearm_ticks: 15,
        new_name_gap_ticks: 10,
        life_ticks: 38,
        word_shift: 448,
        confidence_cap: 90,
    }
}

fn kill() -> EventKind {
    shipped::kind("battlefield-6", "kill")
}

fn assist() -> EventKind {
    shipped::kind("battlefield-6", "assist")
}

/// The (tick, kind) of every event the sequence fires.
fn fire(ticks: &str) -> Vec<(i64, EventKind)> {
    let mut fusion = Fusion::new(&spec());
    let mut fired = Vec::new();
    for (i, c) in (0_i64..).zip(ticks.chars()) {
        let time = Timestamp::default() + TimeSpan::from_millis(100 * i);
        let seen = match c {
            'K' => Some((kill(), 3, 1, 387)),
            'X' => Some((kill(), 0, 2, 356)),
            'D' => Some((assist(), 2, 0, 267)),
            _ => None,
        };
        let seen = seen.map(|(event, action, rank, word_left)| Observation {
            event,
            action,
            rank,
            score: 0.8,
            word_left,
        });
        if let Some(event) = fusion.step(time, seen) {
            let tick = event.time.since(Timestamp::default()).as_millis() / 100;
            fired.push((tick, event.kind));
        }
    }
    fired
}

/// Regression (public footage): `DAMAGE ASSIST`, `KILL` and `SAVIOR` side by side. The ticks that
/// lost `KILL` read the assist tag, and each change that held fired again: one assist and one kill
/// gave four events.
#[test]
fn a_lesser_tag_beside_a_kill_tag_is_no_other_banner() {
    assert_eq!(fire("KKKDDDKKKDDDDKK"), [(0, kill())]);
    // The assist that came first is its own event, and the kill after it the next.
    assert_eq!(fire("DDDKKKDDDKKK"), [(0, assist()), (3, kill())]);
}

/// Regression: `KILL x2` read as `KILL` on the ticks that lost the count, nine changes in 1.3 s,
/// three events for two kills.
#[test]
fn a_count_is_the_next_kill_and_its_plain_word_read_again_is_none() {
    assert_eq!(fire("KKKKXXXKKXXKKKXX"), [(0, kill()), (4, kill())]);
    // Two kills at once: the count from its first tick is one event.
    assert_eq!(fire("XXXXKKXXKK"), [(0, kill())]);
}

/// A count is another banner and must show `fire_ticks` times in a row; empty ticks between
/// its views do not part them, a view of the plain word does. The price is a second kill whose
/// count never reads on two ticks running.
#[test]
fn a_count_fires_on_views_in_a_row_and_not_on_single_ones() {
    assert_eq!(fire("KKKX.XKKK"), [(0, kill()), (3, kill())]);
    assert_eq!(fire("KKKXKKXKKK"), [(0, kill())]);
}

/// A tag row can stand longer than a banner's life when tags keep joining it. The lesser tag
/// still there after the kill's life is the assist the kill hid.
#[test]
fn a_lesser_tag_is_a_banner_again_once_the_kill_outlived_its_life() {
    let ticks = format!("KKK{}", "D".repeat(LIFE + 4));
    let fired = fire(&ticks);
    assert_eq!(fired.len(), 2, "{fired:?}");
    assert_eq!(fired[0], (0, kill()));
    assert_eq!(fired[1].1, assist());
    assert!(fired[1].0 > i64::try_from(LIFE).unwrap(), "{fired:?}");
}
