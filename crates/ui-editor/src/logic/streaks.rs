//! The names League of Legends gives kills in quick succession, read from the times of a clip's
//! kills: the last kill of a run carries the run's name, the ones before it none.
//!
//! - **The rule** is the game's as far as times tell it: a kill at most [`NEXT`] after the one
//!   before goes on with the run, the fifth at most [`FIFTH`] after the fourth. A run ends at
//!   five; the next kill starts a new one.
//! - The times are the recorder's (a snapshot a second), so a kill near the bound may fall on the
//!   other side than in the game.

use bsp_model::time::TimeSpan;

/// How long after a kill the next one still goes on with the run.
const NEXT: TimeSpan = TimeSpan::from_secs(10);
/// The same between the fourth kill and the fifth.
const FIFTH: TimeSpan = TimeSpan::from_secs(30);
/// The name of a run of one to five kills.
const NAMES: [&str; 5] = ["Kill", "Double kill", "Triple kill", "Quadra kill", "Pentakill!"];

/// The name each kill of `kills` (in time order) carries (module doc).
pub fn names(kills: &[TimeSpan]) -> Vec<Option<&'static str>> {
    let mut names = vec![None; kills.len()];
    let mut run = 0;
    for (index, at) in kills.iter().enumerate() {
        run += 1;
        let bound = if run == 4 { FIFTH } else { NEXT };
        let goes_on =
            run < NAMES.len() && kills.get(index + 1).is_some_and(|next| *next - *at <= bound);
        if !goes_on {
            names[index] = Some(NAMES[run - 1]);
            run = 0;
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(seconds: &[i64]) -> Vec<Option<&'static str>> {
        names(&seconds.iter().map(|at| TimeSpan::from_secs(*at)).collect::<Vec<_>>())
    }

    #[test]
    fn the_last_kill_of_a_run_carries_its_name() {
        assert_eq!(named(&[]), []);
        assert_eq!(named(&[5]), [Some("Kill")]);
        assert_eq!(named(&[5, 15, 26]), [None, Some("Double kill"), Some("Kill")]);
        assert_eq!(named(&[1, 1, 2]), [None, None, Some("Triple kill")], "two at one time");
    }

    #[test]
    fn only_the_fifth_kill_has_the_longer_time() {
        let penta = [None, None, None, None, Some("Pentakill!")];
        assert_eq!(named(&[0, 5, 10, 15, 45]), penta);
        assert_eq!(
            named(&[0, 5, 10, 15, 46]),
            [None, None, None, Some("Quadra kill"), Some("Kill")]
        );
        assert_eq!(named(&[0, 5, 10, 21]), [None, None, Some("Triple kill"), Some("Kill")]);
    }

    #[test]
    fn a_kill_after_a_pentakill_starts_a_new_run() {
        assert_eq!(named(&[0, 1, 2, 3, 4, 5])[4..], [Some("Pentakill!"), Some("Kill")]);
    }
}
