//! What happens in clips, ready for a video: how many kills came in a row, and which stretches of
//! which clips show them.
//!
//! A library for add-ons, no add-on itself.
//!
//! ```ignore
//! let all = kit_moments::stretches(&clips, secs(3), secs(2));
//! let best = kit_moments::best(&all);                          // the play of the day
//! let video = kit_moments::best_within(&all, secs(60));        // a minute of highlights
//! ```

use std::cmp::Reverse;

use backspin::prelude::*;

/// The longest pause between two kills in a row.
const IN_A_ROW: Span = secs(10);

/// A part of a clip in which something happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub clip: ClipId,
    pub from: Span,
    pub to: Span,
    /// When the first thing happens.
    pub at: Span,
    /// How many things happen.
    pub count: usize,
    /// How many of them came in a row.
    pub run: usize,
}

impl Stretch {
    pub fn length(&self) -> Span {
        self.to - self.from
    }
}

/// Every stretch of `clips` in which something happens, in the order it was played, with `before`
/// and `after` around it.
///
/// - Kills count; in clips without any, everything but a death does.
/// - Kills in a row stay in one stretch, and so do stretches that would touch.
/// - Clips may overlap: what an earlier one shows is not shown again.
/// - Left out are clips whose video is elsewhere, and videos that were made from clips.
pub fn stretches(clips: &[Clip], before: Span, after: Span) -> Vec<Stretch> {
    let is_source = |clip: &&Clip| clip.is_here && clip.origin != Origin::Export;
    let mut clips: Vec<&Clip> = clips.iter().filter(is_source).collect();
    clips.sort_by_key(|clip| clip.created);
    let has_kills = clips.iter().any(|clip| clip.moments_of("kill").next().is_some());
    let counts = |moment: &&Moment| match has_kills {
        true => moment.is("kill"),
        false => !moment.is("death"),
    };

    let pause = IN_A_ROW.max(before + after + secs(1));
    let mut shown_until = Time(i64::MIN);
    let mut found = Vec::new();
    for clip in clips {
        let mut moments: Vec<&Moment> = clip.moments.iter().filter(counts).collect();
        moments.retain(|moment| clip.created + moment.at > shown_until);
        moments.sort_by_key(|moment| moment.at);
        shown_until = shown_until.max(clip.ends());
        for together in moments.chunk_by(|one, next| next.at - one.at <= pause) {
            let (Some(first), Some(last)) = (together.first(), together.last()) else { continue };
            found.push(Stretch {
                clip: clip.id,
                from: (first.at - before).max(Span(0)),
                to: (last.at + last.length + after).min(clip.length),
                at: first.at,
                count: together.len(),
                run: longest_run(together, clip),
            });
        }
    }
    found
}

/// The one to show when there is room for one: the longest run, then the most kills, then the
/// shorter one.
pub fn best(stretches: &[Stretch]) -> Option<&Stretch> {
    // Of equal ones the first: `max_by_key` alone takes the last.
    stretches.iter().rev().max_by_key(|own| (own.run, own.count, Reverse(own.length())))
}

/// The best ones that fit into `longest` together, in the order they were played. The very best
/// is always there.
pub fn best_within(stretches: &[Stretch], longest: Span) -> Vec<Stretch> {
    let mut order: Vec<usize> = (0..stretches.len()).collect();
    order.sort_by_key(|&at| stretches.get(at).map(|own| Reverse((own.run, own.count))));
    let mut length = Span(0);
    order.retain(|&at| {
        let more = stretches.get(at).map_or(Span(0), Stretch::length);
        let fits = length == Span(0) || length + more <= longest;
        if fits {
            length = length + more;
        }
        fits
    });
    order.sort_unstable();
    order.into_iter().filter_map(|at| stretches.get(at).cloned()).collect()
}

/// How many kills the clip shows in a row.
pub fn kills_in_a_row(clip: &Clip) -> usize {
    let mut kills: Vec<&Moment> = clip.moments_of("kill").collect();
    kills.sort_by_key(|kill| kill.at);
    longest_run(&kills, clip)
}

/// What players call so many kills in a row; nothing for one.
pub fn run_name(game: &str, kills: usize) -> Option<Text> {
    // Five in a round is the whole enemy team there.
    let has_rounds = ["cs2", "valorant"].contains(&game);
    match kills {
        0 | 1 => None,
        2 => Some(text!("run.double")),
        3 => Some(text!("run.triple")),
        4 => Some(text!("run.quadra")),
        _ if has_rounds => Some(text!("run.ace")),
        _ => Some(text!("run.penta")),
    }
}

/// A run ends with a pause, with the player's death and with the round.
fn longest_run(moments: &[&Moment], clip: &Clip) -> usize {
    let ends = |own: &&Moment| own.is("death") || own.is("round_win");
    let ends: Vec<Span> = clip.moments.iter().filter(ends).map(|own| own.at).collect();
    let goes_on = |one: &&Moment, next: &&Moment| {
        next.at - one.at <= IN_A_ROW && !ends.iter().any(|end| (one.at..next.at).contains(end))
    };
    moments.chunk_by(goes_on).map(<[&Moment]>::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use backspin::test::clip;

    use super::*;

    /// A clip of 30 s that begins `start` seconds in, with moments as kind and second.
    fn played(start: i64, moments: &[(&str, i64)]) -> Clip {
        let moments = moments.iter().map(|&(kind, at)| Moment {
            kind: kind.to_owned(),
            counts_as: if kind == "headshot" { vec!["kill".to_owned()] } else { Vec::new() },
            at: secs(at),
            ..Moment::default()
        });
        let id = ClipId(start.unsigned_abs().into());
        let (created, moments) = (Time(0) + secs(start), moments.collect());
        Clip { id, created, moments, ..clip("cs2") }
    }

    fn cut(clips: &[Clip]) -> Vec<(i64, i64, usize)> {
        let all = stretches(clips, secs(3), secs(2));
        all.iter().map(|own| (own.from.0 / 1000, own.to.0 / 1000, own.run)).collect()
    }

    #[test]
    fn kills_in_a_row_stay_in_one_stretch() {
        let own = played(0, &[("kill", 2), ("headshot", 11), ("kill", 25), ("assist", 28)]);
        assert_eq!(cut(&[own]), [(0, 13, 2), (22, 27, 1)]);
    }

    #[test]
    fn a_kill_two_clips_show_is_in_the_video_once() {
        // The second clip begins 20 s after the first: its kill at 5 s is the first one's at 25 s.
        let clips = [played(20, &[("kill", 5), ("kill", 20)]), played(0, &[("kill", 25)])];
        assert_eq!(cut(&clips), [(22, 27, 1), (17, 22, 1)]);
    }

    #[test]
    fn clips_without_kills_show_what_else_happens() {
        let clips = [played(0, &[("highscore", 20), ("death", 5)])];
        assert_eq!(cut(&clips), [(17, 22, 1)]);
    }

    #[test]
    fn a_video_made_from_clips_and_a_clip_that_is_elsewhere_are_no_source() {
        let own = played(0, &[("kill", 9)]);
        let made = Clip { origin: Origin::Export, ..own.clone() };
        let away = Clip { is_here: false, ..own };
        assert_eq!(cut(&[made, away]), []);
    }

    #[test]
    fn a_death_and_the_end_of_a_round_end_a_run() {
        assert_eq!(kills_in_a_row(&played(0, &[("kill", 1), ("kill", 2), ("kill", 3)])), 3);
        assert_eq!(kills_in_a_row(&played(0, &[("kill", 1), ("death", 2), ("kill", 3)])), 1);
        // The kill that wins the round still belongs to it.
        let won = [("kill", 1), ("kill", 2), ("round_win", 2), ("kill", 9)];
        assert_eq!(kills_in_a_row(&played(0, &won)), 2);
    }

    #[test]
    fn the_best_go_in_first_and_play_in_order() {
        let clips = [
            played(0, &[("kill", 5)]),
            played(100, &[("kill", 5), ("kill", 7)]),
            played(200, &[("kill", 5), ("kill", 7), ("kill", 9)]),
        ];
        let all = stretches(&clips, secs(3), secs(2));
        assert_eq!(best(&all), all.get(2));
        // 9 s and 7 s fit, the 5 s of the single kill do not.
        assert_eq!(best_within(&all, secs(16)), all[1..]);
        assert_eq!(best_within(&all, secs(1)), all[2..], "the best is there however long it is");
    }
}
