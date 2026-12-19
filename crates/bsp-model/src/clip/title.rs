//! A clip's title from its events ("Clutch 1v3, 3 kills", "Headshot", "2 kills, 1 one-tap",
//! "Revive, round won", "Highscore", "Bookmark"): cards and headers show it when the clip has no
//! title, and a clip's file name carries it when it has none (`super::clip_file_stem`). The
//! single home of this rule, generic over the clip's own kinds ([`super::kinds`]): it
//! names no kind, so a kind a game declares tomorrow gets its title from its words.
//!
//! - **One part per kind that counts as no other** (a kill, an assist, a round won), with what
//!   counts as it: the count is the clip's events of that kind ([`Tally::count`]).
//!   - The part names **the most specific kind all of them share**: three headshots read
//!     "3 headshots", not "3 kills"; one that is a one-tap reads "One-tap".
//!   - **A second part** names the most specific kind only some of them are, with its count:
//!     "3 kills, 1 headshot", "2 headshots, 1 one-tap". It is never the first part's own kind:
//!     a kill marker beside "multi-kill, 3" (a clip cut after the round's first kills) reads
//!     "3 kills", not "3 kills, 1 kill".
//!   - **A streak's named value** stands for the whole part when the count is that value and
//!     the counted moments are one streak: five kills read "Ace". A streak is counted from the
//!     clip's moments and not stored, so the clip's kind says whether they are one: an
//!     auto clip is one round or fight (the trigger policy made it from one group), while a
//!     manual clip, a recording or an edit may span several, and five kills there stay
//!     "5 kills". A file from before that holds the streak's own count as a marker; there the
//!     name stands only when that count is the clip's ("multi-kill, 5"), whatever the clip's
//!     kind, so five kills of two rounds, "multi-kill, 3" and "multi-kill, 2", stay "5 kills".
//!   - **A kind whose markers carry a value** and that is no streak reads by its value's words:
//!     "Clutch 1v3".
//! - **The number.** A count above one reads "3 kills" (the kind's `many`, in lower case). One
//!   event reads by its kind's title word alone ("Assist", "Headshot"), except one event of a
//!   kind a streak counts, which keeps its count: "1 kill". Kills are counted; a single assist
//!   is named. Every kind counts alike: two rounds won in one clip read "2 round wins".
//! - **Order and length.** Parts go by their kind's weight, the heaviest first; a kind's second
//!   part follows its first; a title has at most [`TITLE_PARTS`] parts. A kind of weight 0 (a
//!   death) and a kind without an entry name nothing.
//! - **The bookmark** names a clip only when the clip holds nothing else: bookmarks alone read
//!   "Bookmark", a kill and a bookmark "1 kill".

use super::ClipKind;
use super::kinds::{self, MarkerKind};
use super::marker::ClipMarker;
use super::tally::Tally;
use crate::event::BOOKMARK;

/// Parts of an event title at most: "4 kills, round won", never a list of everything.
pub const TITLE_PARTS: usize = 2;

/// The title of a clip of kind `clip` whose markers are `markers` and whose kinds `kinds`
/// describe (module doc). `None` when the markers name nothing (none at all, or only deaths).
pub fn event_title(markers: &[ClipMarker], kinds: &[MarkerKind], clip: ClipKind) -> Option<String> {
    let parts = event_parts(markers, kinds, clip == ClipKind::Auto);
    let first = parts.first()?;
    let mut title = capitalised(first);
    for part in parts.iter().skip(1) {
        title.push_str(", ");
        title.push_str(part);
    }
    Some(title)
}

/// The title's parts in order, [`TITLE_PARTS`] at most; `one_streak` when the clip's moments
/// are one round or fight (module doc, A streak's named value).
fn event_parts(markers: &[ClipMarker], kinds: &[MarkerKind], one_streak: bool) -> Vec<String> {
    let tally = Tally::of(markers, kinds);
    let is_bookmark = |kind: &MarkerKind| kind.id == BOOKMARK.id;
    let mut named: Vec<(&MarkerKind, Vec<String>)> = roots(markers, kinds)
        .into_iter()
        .filter(|root| root.weight > 0 && !is_bookmark(root))
        .map(|root| (root, parts_of(&tally, root, one_streak)))
        .filter(|(_, parts)| !parts.is_empty())
        .collect();
    // Stable: kinds of one weight keep the order their first markers have.
    named.sort_by_key(|(root, _)| std::cmp::Reverse(root.weight));
    let mut parts: Vec<String> = named.into_iter().flat_map(|(_, parts)| parts).collect();
    parts.truncate(TITLE_PARTS);
    let only_bookmarks = markers.iter().all(|marker| marker.kind == BOOKMARK.id);
    if parts.is_empty() && !markers.is_empty() && only_bookmarks {
        let word = kinds::find(kinds, BOOKMARK.id).map_or(BOOKMARK.words.title, |kind| &kind.title);
        parts.push(word.to_owned());
    }
    parts
}

/// The kinds that get a part, in the order of their first markers: for each moment the kind it
/// counts as last (itself when it counts as none), for each streak the kind it counts.
fn roots<'a>(markers: &[ClipMarker], kinds: &'a [MarkerKind]) -> Vec<&'a MarkerKind> {
    let mut roots: Vec<&MarkerKind> = Vec::new();
    for marker in markers {
        let Some(kind) = kinds::find(kinds, &marker.kind) else { continue };
        let counted = match &kind.streak_of {
            Some(of) => kinds::find(kinds, of),
            None => Some(kind),
        };
        let Some(counted) = counted else { continue };
        let root = kinds::ancestors(kinds, counted).last().unwrap_or(counted);
        if !roots.iter().any(|held| std::ptr::eq(*held, root)) {
            roots.push(root);
        }
    }
    roots
}

/// The one or two parts of `root` and what counts as it (module doc); none when the clip holds
/// no event of it. `one_streak` as [`event_parts`] takes it.
fn parts_of(tally: &Tally<'_>, root: &MarkerKind, one_streak: bool) -> Vec<String> {
    let Some(root) = kinds::find(tally.kinds(), &root.id) else { return Vec::new() };
    let count = tally.count(root);
    if count == 0 {
        return Vec::new();
    }
    // A streak without a marker of its own is counted from the moments, and only where they are
    // one streak; one with markers (an older file) names the count only when it carries it.
    let names_count = |stored: u32| stored == count || (stored == 0 && one_streak);
    let streak_name = tally
        .streaks_of(root)
        .filter(|streak| names_count(tally.largest(streak)))
        .find_map(|streak| streak.value.as_ref().and_then(|words| words.name(count)));
    if let Some(name) = streak_name {
        return vec![name.to_lowercase()];
    }
    if let Some(words) = &root.value {
        return vec![words.label(tally.largest(root)).to_lowercase()];
    }
    let family = || {
        let kinds = tally.kinds();
        kinds
            .iter()
            .filter(move |kind| !kind.is_streak() && kinds::counts_as(kinds, kind, &root.id))
    };
    let depth = |kind: &MarkerKind| kinds::ancestors(tally.kinds(), kind).count();
    let most_specific =
        |a: &&MarkerKind, b: &&MarkerKind| depth(a).cmp(&depth(b)).then(a.weight.cmp(&b.weight));
    // A streak that stands for more events than the markers show says nothing of their kind.
    let all_marked = tally.marked(root) == count;
    let shared = family()
        .filter(|kind| all_marked && tally.marked(kind) == count)
        .max_by(most_specific)
        .unwrap_or(root);
    let is_counted = tally.streaks_of(root).next().is_some();
    let first = match count {
        1 if !std::ptr::eq(shared, root) || !is_counted => shared.title.clone(),
        _ => counted(count, shared),
    };
    let some = family()
        .filter(|kind| !std::ptr::eq(*kind, shared))
        .filter(|kind| kinds::counts_as(tally.kinds(), kind, &shared.id))
        .filter(|kind| (1..count).contains(&tally.marked(kind)))
        .max_by(most_specific);
    let second = some.map(|kind| counted(tally.marked(kind), kind));
    std::iter::once(first).chain(second).collect()
}

/// "1 kill", "3 kills".
fn counted(count: u32, kind: &MarkerKind) -> String {
    if count == 1 {
        format!("1 {}", kind.title)
    } else {
        format!("{count} {}", kind.many.to_lowercase())
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::kinds::describe;
    use crate::clip::test_markers::{EVENTS, OBJECTIVE, at, list, marker, valued};

    /// The title of the markers as an older file's auto clip holds them (`json`, the list's
    /// entries), read through the legacy table.
    fn old(json: &str) -> Option<String> {
        let markers = list(json);
        event_title(&markers, &describe(&markers, &[]), ClipKind::Auto)
    }

    const fn old_kill(headshot: bool) -> &'static str {
        if headshot {
            r#"{"kind":"kill","headshot":true}"#
        } else {
            r#"{"kind":"kill","headshot":false}"#
        }
    }

    /// The cases the title rule had while it named the kinds itself, on markers of the shape the
    /// files before version 6 hold: every title stays, and a round and a match won read as two
    /// parts, where the match alone was named.
    #[test]
    fn the_markers_of_older_files_keep_their_titles() {
        let (kill, head) = (old_kill(false), old_kill(true));
        let tap = r#"{"kind":"one_tap"}"#;
        let highscore = r#"{"kind":"highscore","run":600000000}"#;
        let cases: [(&[&str], Option<&str>); 20] = [
            (&[], None),
            (&[r#"{"kind":"death"}"#], None),
            (&[head], Some("Headshot")),
            (&[kill], Some("1 kill")),
            (&[kill, head, kill], Some("3 kills, 1 headshot")),
            (&[head, head], Some("2 headshots")),
            (&[kill, kill, kill, kill, r#"{"kind":"round_win"}"#], Some("4 kills, round won")),
            (
                &[r#"{"kind":"clutch","against":3}"#, r#"{"kind":"multi_kill","count":3}"#],
                Some("Clutch 1v3, 3 kills"),
            ),
            (&[r#"{"kind":"multi_kill","count":5}"#, kill], Some("Ace")),
            (
                &[r#"{"kind":"revive"}"#, r#"{"kind":"assist"}"#, r#"{"kind":"assist"}"#],
                Some("2 assists, revive"),
            ),
            (&[r#"{"kind":"bookmark"}"#], Some("Bookmark")),
            (&[kill, r#"{"kind":"bookmark"}"#], Some("1 kill")),
            (&[r#"{"kind":"bookmark"}"#, r#"{"kind":"death"}"#], None),
            (&[head, tap], Some("One-tap")),
            (&[head, tap, head, tap], Some("2 one-taps")),
            (&[head, tap, head], Some("2 headshots, 1 one-tap")),
            (&[kill, head, tap, r#"{"kind":"round_win"}"#], Some("2 kills, 1 one-tap")),
            (&[highscore], Some("Highscore")),
            (&[highscore, highscore], Some("2 highscores")),
            (&[r#"{"kind":"match_win"}"#], Some("Match won")),
        ];
        for (markers, title) in cases {
            let json = markers.join(",");
            assert_eq!(old(&json).as_deref(), title, "{json}");
        }
        let both = r#"{"kind":"round_win"},{"kind":"match_win"}"#;
        assert_eq!(old(both).as_deref(), Some("Match won, round won"), "change 3");
        assert_eq!(old(r#"{"kind":"round_win"}"#).as_deref(), Some("Round won"));
        // The generic count per kind: a clip over two round ends, which read "Round won".
        let twice = r#"{"kind":"round_win"},{"kind":"round_win"}"#;
        assert_eq!(old(twice).as_deref(), Some("2 round wins"));
    }

    /// A streak's count above the kill markers the clip holds (a manual clip, a recording's
    /// part or a trimmed copy whose window starts after the round's first kills: the trackers
    /// write the round's count with every kill) names the count once. Regression: the kind of
    /// the first part came back as its own second part, "3 kills, 1 kill".
    #[test]
    fn a_count_above_the_marked_kills_names_the_kind_once() {
        let (kill, head) = (old_kill(false), old_kill(true));
        let multi = |count: u32| format!(r#"{{"kind":"multi_kill","count":{count}}}"#);
        let (two, three, five, six) = (multi(2), multi(3), multi(5), multi(6));
        let cases: [(&[&str], &str); 6] = [
            (&[kill, &three], "3 kills"),
            (&[kill, &two], "2 kills"),
            (&[kill, kill, &two, &three], "3 kills"),
            (&[kill, &five, &six], "6 kills"),
            (&[head, &three], "3 kills, 1 headshot"),
            (&[head, kill, &three], "3 kills, 1 headshot"),
        ];
        for (markers, title) in cases {
            let json = markers.join(",");
            assert_eq!(old(&json).as_deref(), Some(title), "{json}");
        }
        // The same with a game's own kinds: the rule names none.
        let known = kinds::declared(&EVENTS);
        let markers = [marker("objective"), valued("spree", 4)];
        let title = event_title(&markers, &describe(&markers, &known), ClipKind::Auto);
        assert_eq!(title.as_deref(), Some("4 objectives"));
    }

    /// The rule names no kind: a game's own kinds read by their own words, with the same
    /// counting, the same second part and the same named streak value.
    #[test]
    fn a_title_reads_any_declared_kind_by_its_own_words() {
        let known = kinds::declared(&EVENTS);
        let title = |markers: &[ClipMarker]| {
            event_title(markers, &describe(markers, &known), ClipKind::Auto)
        };
        let (objective, capture) = (marker("objective"), marker("capture"));
        let alone = std::slice::from_ref(&objective);
        assert_eq!(title(alone).as_deref(), Some("1 objective"), "a streak counts it");
        assert_eq!(title(std::slice::from_ref(&capture)).as_deref(), Some("Capture"));
        let mixed = [objective.clone(), capture.clone(), objective.clone(), objective.clone()];
        assert_eq!(title(&mixed).as_deref(), Some("4 objectives, 1 capture"));
        // A streak is counted from the moments: three of them are its named value, with no
        // marker of the streak's kind in the clip.
        let three = [objective.clone(), capture.clone(), objective.clone()];
        assert_eq!(title(&three).as_deref(), Some("Hat-trick"), "counted from the moments");
        // An older file holds the streak's own count, and the name follows that one.
        let spree = [objective.clone(), valued("spree", 3)];
        assert_eq!(title(&spree).as_deref(), Some("Hat-trick"), "the streak's named value");
        let apart = [objective.clone(), objective.clone(), objective.clone(), valued("spree", 2)];
        assert_eq!(title(&apart).as_deref(), Some("3 objectives"), "two streaks, not one of 3");
        let more = [capture, valued("spree", 4), marker("bookmark")];
        assert_eq!(title(&more).as_deref(), Some("4 objectives, 1 capture"));
        // Without the streak among the game's kinds a single event is named, not counted.
        let lone = kinds::declared(&[&OBJECTIVE]);
        let markers = [objective];
        let lone = event_title(&markers, &describe(&markers, &lone), ClipKind::Auto);
        assert_eq!(lone.as_deref(), Some("Objective"));
    }

    /// A streak's named value stands for counted moments only in an auto clip, the one round or
    /// fight the trigger policy grouped. Regression: five kills of two CS2 rounds (three, then
    /// two) in a manual clip, a recording or an edit read "Ace"; they read "5 kills", and five
    /// kills of one round in an auto clip still read "Ace". A count an older file stores names
    /// the streak in any clip, as it did.
    #[test]
    fn only_an_auto_clips_counted_moments_are_named_as_a_streak() {
        let kills = vec![marker("kill"); 5];
        let kinds = describe(&kills, &[]);
        let title = |clip| event_title(&kills, &kinds, clip);
        assert_eq!(title(ClipKind::Auto).as_deref(), Some("Ace"), "one round");
        for clip in [ClipKind::Manual, ClipKind::Recording, ClipKind::Export] {
            assert_eq!(title(clip).as_deref(), Some("5 kills"), "{clip:?}");
        }
        let stored = list(r#"{"kind":"kill"},{"kind":"multi_kill","count":5}"#);
        let read = event_title(&stored, &describe(&stored, &[]), ClipKind::Manual);
        assert_eq!(read.as_deref(), Some("Ace"), "an older file's stored count");
    }

    /// A title stays short whatever the counts, and a marker whose kind has no entry names
    /// nothing instead of failing.
    #[test]
    fn a_title_has_two_parts_at_most_and_skips_a_kind_without_an_entry() {
        let worst = [valued("clutch", 255), valued("multi_kill", 255), marker("match_win")];
        let title = event_title(&worst, &describe(&worst, &[]), ClipKind::Auto).unwrap();
        assert_eq!(title, "Clutch 1v255, 255 kills");
        let unknown = [marker("dance"), at("kill", 2)];
        let title = event_title(&unknown, &describe(&unknown, &[]), ClipKind::Auto);
        assert_eq!(title.as_deref(), Some("1 kill"));
        assert_eq!(event_title(&unknown, &[], ClipKind::Auto), None, "no entries, no words");
    }
}
