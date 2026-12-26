//! The clip's moments (its markers, in time order) as both pages use them: the Viewer's list and
//! its highlighted row, J and L, the popup's moment, and Trim's snap.
//!
//! - **Lead-in.** Going to a moment lands a lead before it ([`Moment::landing`]): the Viewer's
//!   [`LEAD_IN`], so the user sees what led up to the moment instead of arriving on its frame;
//!   Trim's none, since its points are set on the moment's own frame. The functions below take the
//!   page's lead.
//! - **The current moment** is the last one whose landing the playhead has reached: the Viewer's
//!   list lights its row, so the row a click went to is lit at once.
//! - **J and L** go to the landing before or after the playhead. L takes the first landing more
//!   than [`LEAD`] after it, so a playing clip that just passed one goes on to the next; J the last
//!   landing more than [`BACK`] before it, so a second J right after a jump goes one further back,
//!   as a player's "previous track" does.
//! - **Near** is the moment nearest a time within a distance: the popup names it, Trim's handles
//!   snap to it (the distance comes from the strip's points, `stage::strip`). It is the moment's
//!   own time, without a lead.
//! - **Words and marks** come from the clip's own kinds (`bsp_model::clip::kinds`), so the editor
//!   names no game's events: a moment says what happened in its kind's words ("Kill", "Headshot",
//!   "Round won", a value's own as "Clutch 1v2") and carries its kind's [`Mark`], which the
//!   filmstrip draws. A kind the clip does not describe reads as its id under the plain mark.
//! - **Listed.** A streak's count is no moment (`kinds::is_moment`): the trackers emit a multi-kill
//!   with every kill after the first, at that kill's time, so its count ("6K") stood as a second
//!   row and a second mark behind each kill, which does not belong in the lists or on the strip.
//!   The kill it counts is the moment. The clip's stored markers keep the counts: the library's
//!   filters and titles read them from there.
//! - **Groups.** Moments at one time are one group ([`groups`]): one plate on the strip, one
//!   place for the full-screen pill's "Moment 2 of 3", one preview label ("Kill, round won").

use bsp_model::clip::kinds::{self, MarkerKind};
use bsp_model::clip::{ClipMarker, Sidecar, streaks};
use bsp_model::time::TimeSpan;
use ui_widgets::controls::filmstrip::feed::Kill;
use ui_widgets::markers::Mark;

use super::timecode;

/// How far before a moment the Viewer lands (our own number).
pub const LEAD_IN: TimeSpan = TimeSpan::from_secs(2);
/// How far past the playhead L's next landing must lie (our own number: two frames at 60 fps).
pub const LEAD: TimeSpan = TimeSpan::from_millis(33);
/// How far before the playhead J's landing must lie (our own number).
pub const BACK: TimeSpan = TimeSpan::from_millis(750);

/// One moment of a clip with its words, made once per clip (UR-02).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    pub at: TimeSpan,
    /// Its kind's mark on the filmstrip.
    pub mark: Mark,
    /// "Kill", "Headshot", "Round won".
    pub label: String,
    /// "0:12".
    pub time: String,
    /// What a click does, for screen readers: "Jump to the kill at 0:12".
    pub name: String,
    /// The id of its kind.
    pub kind: String,
    /// The words its plate on the strip carries beside the mark ([`of_clip`]).
    pub tag: Option<&'static str>,
}

/// The kill one of the clip's markers stands for, as an add-on tells it.
#[derive(Clone)]
pub struct FeedKill {
    /// The marker's kind and time; no kind for a kill the clip does not show.
    pub kind: String,
    pub at: TimeSpan,
    /// Its number in the run of the user's kills it is of; 0 for a kill that is not the user's.
    pub run: usize,
    pub kill: Kill,
}

impl Moment {
    /// Where going to the moment lands with `lead` before it (module doc, Lead-in); the page
    /// keeps it inside the part it may seek in.
    pub fn landing(&self, lead: TimeSpan) -> TimeSpan {
        self.at - lead
    }
}

/// The moments of `markers`, whose kinds `kinds` describe, in time order (module doc, Words and
/// marks, Listed).
pub fn of(markers: &[ClipMarker], kinds: &[MarkerKind]) -> Vec<Moment> {
    let mut moments: Vec<Moment> = markers
        .iter()
        .filter(|marker| kinds::is_moment(kinds, &marker.kind))
        .map(|marker| {
            let label = kinds::label_of(kinds, marker);
            let time = timecode::clock(marker.at);
            let name = format!("Jump to the {} at {time}", label.to_lowercase());
            Moment {
                at: marker.at,
                mark: kinds::mark_of(kinds, &marker.kind),
                label,
                time,
                name,
                kind: marker.kind.clone(),
                tag: None,
            }
        })
        .collect();
    moments.sort_by_key(|moment| moment.at);
    moments
}

/// The moments of the clip `sidecar`: [`of`], and the last kill of a run is tagged as the whole run
/// (`bsp_model::clip::streaks`). A plain kill also reads as the run; one that says more about
/// itself ("Headshot") keeps its words. Where `feed` tells the user's kills, their runs are the
/// ones the game counted, not the ones the markers' times suggest.
pub fn of_clip(sidecar: &Sidecar, feed: &[FeedKill]) -> Vec<Moment> {
    let mut moments = of(&sidecar.markers, &sidecar.kinds);
    let mut runs = told_runs(feed);
    if runs.is_empty() {
        runs = streaks::of_clip(sidecar).into_iter().map(|run| (run.at, run.name)).collect();
    }
    for (at, run) in runs {
        let is_last =
            |moment: &&mut Moment| moment.at == at && streaks::is_kill(sidecar, &moment.kind);
        let Some(kill) = moments.iter_mut().rev().find(is_last) else { continue };
        if kill.kind == "kill" {
            run.clone_into(&mut kill.label);
            kill.name = format!("Jump to the {} at {}", run.to_lowercase(), kill.time);
        }
        kill.tag = Some(run);
    }
    moments
}

/// The last kill the clip shows of each run in `feed`, with what the game called it.
fn told_runs(feed: &[FeedKill]) -> Vec<(TimeSpan, &'static str)> {
    let own: Vec<&FeedKill> = feed.iter().filter(|told| told.run > 0).collect();
    let of_run = own.chunk_by(|told, next| next.run > told.run);
    let last = of_run.filter_map(|run| run.iter().rev().find(|told| !told.kind.is_empty()));
    last.map(|told| (told.at, streaks::league_name(told.run))).collect()
}

/// The moments at one time (module doc, Groups).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub at: TimeSpan,
    /// Its moments' places in the clip's moments.
    pub moments: std::ops::Range<usize>,
    /// Its moments' labels, the later ones in lower case: "Kill, round won".
    pub words: String,
}

/// The groups of `moments` (in time order), made once per clip (UR-02).
pub fn groups(moments: &[Moment]) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut start = 0;
    while let Some(first) = moments.get(start) {
        let end =
            start + moments[start..].iter().take_while(|moment| moment.at == first.at).count();
        let mut words = String::new();
        for (place, moment) in moments[start..end].iter().enumerate() {
            if place == 0 {
                words.push_str(&moment.label);
            } else {
                words.push_str(", ");
                words.push_str(&moment.label.to_lowercase());
            }
        }
        groups.push(Group { at: first.at, moments: start..end, words });
        start = end;
    }
    groups
}

/// The group the moment at place `index` belongs to.
pub fn group_of(groups: &[Group], index: usize) -> Option<usize> {
    groups.iter().position(|group| group.moments.contains(&index))
}

/// The moment that speaks for all at the time of the one at place `index`: the tagged one, else
/// the first.
pub fn speaker(moments: &[Moment], groups: &[Group], index: usize) -> usize {
    let Some(group) = group_of(groups, index).and_then(|at| groups.get(at)) else { return index };
    let mut places = group.moments.clone();
    let is_tagged = |place: &usize| moments.get(*place).is_some_and(|one| one.tag.is_some());
    places.find(is_tagged).unwrap_or(group.moments.start)
}

/// The kills in `feed` behind the moment at place `index`: a run's name stands for all its kills.
/// None unless every one is told, so a run never shows fewer than it says.
pub fn kills<'a>(moments: &[Moment], index: usize, feed: &'a [FeedKill]) -> Vec<&'a Kill> {
    let Some(moment) = moments.get(index) else { return Vec::new() };
    let is_own = |told: &&FeedKill| told.kind == moment.kind && told.at == moment.at;
    let Some(last) = feed.iter().rposition(|told| is_own(&told)) else { return Vec::new() };
    let Some((last, before)) = feed.get(..=last).and_then(<[FeedKill]>::split_last) else {
        return Vec::new();
    };
    let mut kills = vec![&last.kill];
    if moment.tag.is_none() {
        return kills;
    }
    let mut own = before.iter().rev().filter(|told| told.run > 0);
    for number in (1..last.run).rev() {
        match own.next() {
            Some(told) if told.run == number => kills.push(&told.kill),
            _ => return Vec::new(),
        }
    }
    kills.reverse();
    kills
}

/// The last moment whose landing with `lead` is at or before `at`.
pub fn current(moments: &[Moment], at: TimeSpan, lead: TimeSpan) -> Option<usize> {
    moments.partition_point(|moment| moment.landing(lead) <= at).checked_sub(1)
}

/// L's landing with `lead` after `at` (module doc).
pub fn next(moments: &[Moment], at: TimeSpan, lead: TimeSpan) -> Option<TimeSpan> {
    moments.iter().map(|moment| moment.landing(lead)).find(|landing| *landing > at + LEAD)
}

/// J's landing with `lead` before `at` (module doc).
pub fn previous(moments: &[Moment], at: TimeSpan, lead: TimeSpan) -> Option<TimeSpan> {
    moments.iter().map(|moment| moment.landing(lead)).rev().find(|landing| *landing + BACK < at)
}

/// The moment nearest `at` no further than `within` from it.
pub fn near(moments: &[Moment], at: TimeSpan, within: TimeSpan) -> Option<usize> {
    let distance = |moment: &Moment| (moment.at - at).as_hns().unsigned_abs();
    let (index, nearest) = moments.iter().enumerate().min_by_key(|(_, moment)| distance(moment))?;
    (distance(nearest) <= within.as_hns().unsigned_abs()).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bsp_model::clip::ClipKind;
    use bsp_model::game::GameId;
    use ui_widgets::controls::filmstrip::feed::Fighter;

    use crate::logic::export::tests::{marker, source};

    fn s(millis: i64) -> TimeSpan {
        TimeSpan::from_millis(millis)
    }

    fn valued(kind: &str, value: u32, millis: i64) -> ClipMarker {
        ClipMarker { value, ..marker(kind, millis) }
    }

    /// The moments of `markers` by the kinds a clip that holds them describes them with.
    fn listed(markers: &[ClipMarker]) -> Vec<Moment> {
        of(markers, &kinds::describe(markers, &[]))
    }

    fn moments() -> Vec<Moment> {
        listed(&[marker("round_win", 40_000), marker("kill", 12_400), marker("headshot", 17_400)])
    }

    #[test]
    fn moments_are_in_time_order_with_their_words() {
        let moments = moments();
        let words: Vec<_> = moments.iter().map(|m| (m.time.as_str(), m.label.as_str())).collect();
        assert_eq!(words, [("0:12", "Kill"), ("0:17", "Headshot"), ("0:40", "Round won")]);
        assert_eq!(moments[1].name, "Jump to the headshot at 0:17");
        let marks: Vec<_> = moments.iter().map(|moment| moment.mark).collect();
        assert_eq!(marks, [Mark::Diamond, Mark::RingWithDot, Mark::Square], "their kinds' marks");
    }

    /// The words and marks are the clip's own: a kind no shipped game has reads by its entry,
    /// one the clip does not describe by its id under the plain mark.
    #[test]
    fn a_moment_reads_by_the_clips_own_kinds() {
        let own = MarkerKind {
            id: "capture".to_owned(),
            one: "Capture".to_owned(),
            many: "Captures".to_owned(),
            title: "capture".to_owned(),
            value: None,
            mark: Mark::Trophy,
            counts_as: Vec::new(),
            weight: 30,
            streak_of: None,
        };
        let markers = [marker("capture", 1_000), marker("unheard_of", 2_000)];
        let moments = of(&markers, &[own]);
        let shown: Vec<_> = moments.iter().map(|m| (m.label.as_str(), m.mark)).collect();
        assert_eq!(shown, [("Capture", Mark::Trophy), ("unheard_of", Mark::Plain)]);
        assert_eq!(moments[0].name, "Jump to the capture at 0:01");
        let clutch = listed(&[valued("clutch", 2, 3_000), marker("match_win", 4_000)]);
        let words: Vec<_> = clutch.iter().map(|moment| moment.label.as_str()).collect();
        assert_eq!(words, ["Clutch 1v2", "Match won"], "a value's own words");
    }

    #[test]
    fn the_current_moment_is_the_last_one_reached() {
        let moments = moments();
        let none = TimeSpan::ZERO;
        assert_eq!(current(&moments, s(5_000), none), None);
        assert_eq!(current(&moments, s(12_400), none), Some(0));
        assert_eq!(current(&moments, s(21_300), none), Some(1));
        assert_eq!(current(&moments, s(56_000), none), Some(2));
    }

    #[test]
    fn j_and_l_step_over_the_moment_just_reached() {
        let moments = moments();
        let none = TimeSpan::ZERO;
        assert_eq!(next(&moments, s(0), none), Some(s(12_400)));
        assert_eq!(next(&moments, s(12_400), none), Some(s(17_400)), "not the one it stands on");
        assert_eq!(next(&moments, s(40_000), none), None);
        assert_eq!(previous(&moments, s(21_300), none), Some(s(17_400)));
        assert_eq!(previous(&moments, s(17_400), none), Some(s(12_400)), "a second J goes further");
        assert_eq!(previous(&moments, s(12_800), none), None);
    }

    /// Regression: a click on a moment arrived on its frame, too late to see it happen.
    #[test]
    fn the_viewers_lead_in_lands_before_the_moment_and_lights_its_row() {
        let moments = moments();
        let landing = moments[1].landing(LEAD_IN);
        assert_eq!(landing, s(15_400), "two seconds before the headshot at 17.4 s");
        assert_eq!(current(&moments, landing, LEAD_IN), Some(1), "its row is lit on landing");
        assert_eq!(current(&moments, s(10_000), LEAD_IN), None, "before the kill's lead-in");
        assert_eq!(next(&moments, s(0), LEAD_IN), Some(s(10_400)));
        assert_eq!(next(&moments, landing, LEAD_IN), Some(s(38_000)), "L from a landing");
        assert_eq!(previous(&moments, s(38_000), LEAD_IN), Some(landing), "J from a landing");
        assert_eq!(previous(&moments, landing, LEAD_IN), Some(s(10_400)), "a second J");
    }

    #[test]
    fn moments_at_one_time_are_one_group_without_the_multi_kills_count() {
        let moments = listed(&[
            marker("kill", 7_200),
            marker("kill", 53_600),
            valued("multi_kill", 3, 53_600),
            marker("round_win", 53_600),
        ]);
        let groups = groups(&moments);
        assert_eq!(groups.len(), 2, "one group per time");
        assert_eq!(groups[1].moments, 1..3, "the kill and the round won, not the 3K");
        assert_eq!(groups[1].words, "Kill, round won");
        assert_eq!(groups[0].words, "Kill");
        assert_eq!(group_of(&groups, 2), Some(1));
        assert_eq!(group_of(&groups, 0), Some(0));
    }

    /// Regression: the list read "0:29 Headshot, 0:29 6K, 0:31 Headshot, 0:31 7K, 0:37 Headshot,
    /// 0:37 8K, 0:42 Headshot, 0:42 9K".
    #[test]
    fn a_kills_count_is_no_moment_of_its_own() {
        let kills = [(29_000, 6), (31_000, 7), (37_000, 8), (42_000, 9)];
        let markers: Vec<ClipMarker> = kills
            .into_iter()
            .flat_map(|(at, count)| [marker("headshot", at), valued("multi_kill", count, at)])
            .collect();
        let moments = listed(&markers);
        let words: Vec<_> = moments.iter().map(|m| (m.time.as_str(), m.label.as_str())).collect();
        let headshot = |time| (time, "Headshot");
        let kills = [headshot("0:29"), headshot("0:31"), headshot("0:37"), headshot("0:42")];
        assert_eq!(words, kills, "one moment per kill");
        assert!(moments.iter().all(|moment| moment.mark == Mark::RingWithDot), "its own mark");
        assert_eq!(groups(&moments).len(), 4, "one plate and one place in the pill per kill");
        // L from the start stops once per kill, J goes back the same way.
        let (mut here, mut stops) = (TimeSpan::ZERO, Vec::new());
        while let Some(landing) = next(&moments, here, LEAD_IN) {
            stops.push(landing);
            here = landing;
        }
        assert_eq!(stops, [s(27_000), s(29_000), s(35_000), s(40_000)]);
        assert_eq!(previous(&moments, here, LEAD_IN), Some(s(35_000)));
        let rest = listed(&[valued("multi_kill", 5, 1_000), marker("one_tap", 2_000)]);
        let words: Vec<_> = rest.iter().map(|moment| moment.label.as_str()).collect();
        assert_eq!(words, ["One-tap"], "an ace counts its kill too");
    }

    #[test]
    fn a_runs_last_kill_reads_and_is_tagged_as_the_run() {
        let clip = |game: &str, markers: &[ClipMarker]| Sidecar {
            game: GameId::new(game),
            kinds: kinds::describe(markers, &[]),
            markers: markers.to_vec(),
            ..source(ClipKind::Auto)
        };
        let shown = |clip: &Sidecar| {
            let tagged = |moment: Moment| (moment.label, moment.tag, moment.name);
            of_clip(clip, &[]).into_iter().map(tagged).collect::<Vec<_>>()
        };
        let markers = [marker("kill", 10_000), marker("death", 9_000), marker("kill", 14_000)];
        let [death, first, last] = shown(&clip("league-of-legends", &markers)).try_into().unwrap();
        assert_eq!((death.1, first.1), (None, None));
        assert_eq!((last.0.as_str(), last.1), ("Double kill", Some("Double kill")));
        assert_eq!(last.2, "Jump to the double kill at 0:14");
        let markers = [marker("kill", 10_000), marker("kill", 14_000), marker("headshot", 40_000)];
        let [first, _, last] = shown(&clip("cs2", &markers)).try_into().unwrap();
        assert_eq!((first.1, last.1), (None, Some("3K")));
        assert_eq!(last.0, "Headshot", "it says more than the count");
        assert_eq!(shown(&clip("cs2", &markers[..2]))[1].0, "2K");
        assert!(shown(&clip("rust", &markers)).iter().all(|moment| moment.1.is_none()));
    }

    /// Regression: kills of different fights, joined in one video, read "Pentakill!".
    #[test]
    fn a_run_is_named_as_the_game_counted_it() {
        let markers = [10, 12, 14, 16].map(|at| marker("kill", at * 1000));
        let clip = Sidecar {
            game: GameId::new("league-of-legends"),
            kinds: kinds::describe(&markers, &[]),
            markers: markers.to_vec(),
            ..source(ClipKind::Auto)
        };
        let named = |name: &str| Fighter { picture: None, name: name.to_owned() };
        let told = |kind: &str, at: i64, run, victim: &str| FeedKill {
            kind: kind.to_owned(),
            at: s(at * 1000),
            run,
            kill: Kill { killer: Some(named("Talon")), victim: named(victim), assists: vec![] },
        };
        // The first ends a run the clip does not show the start of.
        let feed = [
            told("", 10, 1, "Ashe"),
            told("", 10, 2, "Lux"),
            told("kill", 10, 3, "Jinx"),
            told("kill", 12, 1, "Ashe"),
            told("death", 13, 0, "Talon"),
            told("kill", 14, 2, "Lux"),
            told("kill", 16, 1, "Jinx"),
        ];
        let moments = of_clip(&clip, &feed);
        let tags: Vec<_> = moments.iter().map(|moment| moment.tag).collect();
        assert_eq!(tags, [Some("Triple kill"), None, Some("Double kill"), Some("Kill")]);
        let killed = |index| {
            let kills = kills(&moments, index, &feed).into_iter();
            kills.map(|kill| kill.victim.name.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(killed(0), ["Ashe", "Lux", "Jinx"]);
        assert_eq!(killed(1), ["Ashe"], "a kill inside a run speaks for itself");
        assert_eq!(killed(2), ["Ashe", "Lux"]);
        assert_eq!(kills(&moments, 0, &feed[1..]).len(), 0, "two kills are no three");
        assert_eq!(of_clip(&clip, &[])[3].tag, Some("Quadra kill"), "untold, by the times");
    }

    #[test]
    fn near_finds_the_nearest_moment_within_the_distance() {
        let moments = moments();
        assert_eq!(near(&moments, s(17_000), s(500)), Some(1));
        assert_eq!(near(&moments, s(15_000), s(500)), None);
        assert_eq!(near(&moments, s(14_800), s(3_000)), Some(0), "the nearer of two");
        assert_eq!(near(&[], s(0), s(1_000)), None);
    }
}
