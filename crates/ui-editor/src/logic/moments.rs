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
//! - **What add-ons tell** ([`with_told`]). A mark of the same kind at the same time as one of the
//!   clip's moments names it and may bring a detail for the preview; so does one about a kill's
//!   count, which is no moment here. Every other mark is a moment like the clip's own, in every
//!   list, for every key, under its own icon.
//! - **Groups.** Moments at one time are one group ([`groups`]): one place for the full-screen pill's
//!   "Moment 2 of 3", one preview label ("Kill, round won"). On the strip moments share a plate as soon
//!   as they are too close for two (`filmstrip::plates`).

use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::place::{Content, Mark as Told};
use backspin_contract::view::{Node, Tone as TheirTone};
use bsp_i18n::{inside, t};
use bsp_model::clip::ClipMarker;
use bsp_model::clip::kinds::{self, MarkerKind};
use bsp_model::time::TimeSpan;
use ui_theme::theme::icons;
use ui_view::Added;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::filmstrip::Sign;
use ui_widgets::controls::filmstrip::plates::OWN_WEIGHT;
use ui_widgets::markers::Mark;

use super::timecode;

/// How far before a moment the Viewer lands (our own number).
pub const LEAD_IN: TimeSpan = TimeSpan::from_secs(2);
/// How far past the playhead L's next landing must lie (our own number: two frames at 60 fps).
pub const LEAD: TimeSpan = TimeSpan::from_millis(33);
/// How far before the playhead J's landing must lie (our own number).
pub const BACK: TimeSpan = TimeSpan::from_millis(750);

/// The most marks one contribution brings onto a clip's time; the rest is left out.
pub const MOST_TOLD: usize = 400;

/// What a contribution shows for the open clip, and whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Tells {
    pub added: Rc<Added>,
    pub content: Arc<Content>,
}

impl Tells {
    /// Its marks, as many as fit ([`MOST_TOLD`]).
    pub fn marks(&self) -> &[Told] {
        match &*self.content {
            Content::Marks(marks) => marks.get(..MOST_TOLD).unwrap_or(marks),
            _ => &[],
        }
    }
}

/// What an add-on shows about a moment under its preview: the place of a mark in what it told.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub tells: Tells,
    place: usize,
}

impl Detail {
    pub fn node(&self) -> Option<&Node> {
        self.tells.marks().get(self.place)?.detail.as_ref()
    }
}

/// One moment of a clip with its words, made once per clip (UR-02).
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub at: TimeSpan,
    /// Where it ends, for one that goes on.
    pub until: Option<TimeSpan>,
    /// Its kind's id.
    pub kind: String,
    /// What stands for it on the filmstrip: its kind's mark, or an add-on's icon.
    pub sign: Sign,
    /// How much it matters where little fits (`filmstrip::Tick::weight`).
    pub weight: u8,
    /// What add-ons show about it.
    pub details: Vec<Detail>,
    /// "Kill", "Headshot", "Round won".
    pub label: String,
    /// "0:12".
    pub time: String,
    /// What a click does, for screen readers: "Jump to the kill at 0:12".
    pub name: String,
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
            let name = jump(&label, &time);
            Moment {
                at: marker.at,
                until: None,
                kind: marker.kind.clone(),
                sign: Sign::Mark(kinds::mark_of(kinds, &marker.kind)),
                weight: OWN_WEIGHT,
                details: Vec::new(),
                label,
                time,
                name,
            }
        })
        .collect();
    moments.sort_by_key(|moment| moment.at);
    moments
}

/// "Jump to the kill at 0:12".
fn jump(label: &str, time: &str) -> String {
    t!("moments.jump", moment = inside(label), time = time)
}

/// The clip's own `moments` with what add-ons tell about them and beside them, in time order
/// (module doc, What add-ons tell).
pub fn with_told(mut moments: Vec<Moment>, kinds: &[MarkerKind], told: &[Tells]) -> Vec<Moment> {
    let mut others = Vec::new();
    for tells in told {
        let mut named = vec![false; moments.len()];
        for (place, mark) in tells.marks().iter().enumerate() {
            let own = moments
                .iter()
                .zip(&named)
                .position(|(own, named)| !named && is_about(kinds, own, mark));
            let detail = mark.detail.is_some().then(|| Detail { tells: tells.clone(), place });
            match own.and_then(|own| Some((moments.get_mut(own)?, named.get_mut(own)?))) {
                Some((own, named)) => {
                    *named = true;
                    name(own, mark);
                    own.details.extend(detail);
                }
                None => others.push(of_mark(kinds, mark, detail)),
            }
        }
    }
    moments.append(&mut others);
    moments.sort_by_key(|moment| moment.at);
    moments
}

/// Whether `mark` tells more about `own`: the same kind at the same time, or a kill's count at the
/// time of its kill. The add-on has the time in whole milliseconds.
fn is_about(kinds: &[MarkerKind], own: &Moment, mark: &Told) -> bool {
    let theirs = &mark.moment;
    let is_then = (own.at.as_millis() - theirs.at.0).abs() <= 1;
    is_then && (own.kind == theirs.kind || !kinds::is_moment(kinds, &theirs.kind))
}

fn name(own: &mut Moment, mark: &Told) {
    if !mark.moment.label.is_empty() {
        own.label.clone_from(&mark.moment.label);
        own.name = jump(&own.label, &own.time);
    }
    own.until = until(mark).or(own.until);
    own.weight = own.weight.max(mark.moment.weight);
}

fn until(mark: &Told) -> Option<TimeSpan> {
    let moment = &mark.moment;
    (moment.length.0 > 0)
        .then(|| TimeSpan::from_millis(moment.at.0.saturating_add(moment.length.0)))
}

fn of_mark(kinds: &[MarkerKind], mark: &Told, detail: Option<Detail>) -> Moment {
    let theirs = &mark.moment;
    let at = TimeSpan::from_millis(theirs.at.0);
    let time = timecode::clock(at);
    Moment {
        at,
        until: until(mark),
        kind: theirs.kind.clone(),
        sign: sign_of(kinds, mark),
        weight: theirs.weight,
        details: detail.into_iter().collect(),
        name: jump(&theirs.label, &time),
        label: theirs.label.clone(),
        time,
    }
}

/// What stands for an add-on's mark: its icon in its tone, else the mark of its kind, else a dot.
pub fn sign_of(kinds: &[MarkerKind], mark: &Told) -> Sign {
    let theirs = &mark.moment;
    // It took the sign over from a moment of the clip.
    if let Some(mark) = theirs.icon.as_ref().and_then(|icon| Mark::of_icon(&icon.0)) {
        return Sign::Mark(mark);
    }
    let icon = theirs.icon.as_ref().and_then(|icon| icons::Icon::named(&icon.0));
    let tone = match theirs.tone {
        TheirTone::Neutral => Tone::Neutral,
        TheirTone::Accent => Tone::Accent,
        TheirTone::Good => Tone::Success,
        TheirTone::Warning => Tone::Warning,
        TheirTone::Bad => Tone::Error,
    };
    match (icon, kinds::mark_of(kinds, &theirs.kind)) {
        (Some(icon), _) => Sign::Icon(icon, tone),
        (None, Mark::Plain) => Sign::Icon(icons::RECORD, tone),
        (None, mark) => Sign::Mark(mark),
    }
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
                words.push_str(&inside(&moment.label));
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
    use crate::logic::export::tests::marker;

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
        let signs: Vec<_> = moments.iter().map(|moment| moment.sign).collect();
        let marks = [Mark::Diamond, Mark::RingWithDot, Mark::Square].map(Sign::Mark);
        assert_eq!(signs, marks, "their kinds' marks");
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
        let shown: Vec<_> = moments.iter().map(|m| (m.label.as_str(), m.sign)).collect();
        let (trophy, plain) = (Sign::Mark(Mark::Trophy), Sign::Mark(Mark::Plain));
        assert_eq!(shown, [("Capture", trophy), ("unheard_of", plain)]);
        assert_eq!(moments[0].name, "Jump to the capture at 0:01");
        let clutch = listed(&[valued("clutch", 2, 3_000), marker("match_win", 4_000)]);
        let words: Vec<_> = clutch.iter().map(|moment| moment.label.as_str()).collect();
        assert_eq!(words, ["Clutch 1v2", "Match won"], "a value's own words");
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
        let ring = Sign::Mark(Mark::RingWithDot);
        assert!(moments.iter().all(|moment| moment.sign == ring), "its own mark");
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

    /// What an add-on named "Matches" tells.
    fn tells(marks: Vec<Told>) -> Tells {
        let contribution = serde_json::json!({ "id": "kills", "place": "Moments" });
        let added = Added {
            addon: "matches".into(),
            addon_name: "Matches".into(),
            stamp: 0,
            contribution: serde_json::from_value(contribution).unwrap(),
        };
        Tells { added: Rc::new(added), content: Arc::new(Content::Marks(marks)) }
    }

    fn told(kind: &str, label: &str, at: i64) -> Told {
        let moment = backspin_contract::clip::Moment {
            kind: kind.into(),
            label: label.into(),
            at: backspin_contract::clip::Span(at),
            ..Default::default()
        };
        Told { moment, detail: None }
    }

    #[test]
    fn an_add_on_names_the_clips_moments_and_brings_its_own() {
        let markers =
            [marker("kill", 12_400), marker("kill", 17_400), valued("multi_kill", 2, 17_400)];
        let kinds = kinds::describe(&markers, &[]);
        let list = Node::default();
        let about = Told { detail: Some(list.clone()), ..told("kill", "First blood", 12_400) };
        let dragon = Told {
            moment: backspin_contract::clip::Moment {
                icon: Some(backspin_contract::view::Icon::TROPHY),
                length: backspin_contract::clip::Span(3_000),
                ..told("dragon", "Dragon fight", 15_000).moment
            },
            detail: None,
        };
        let from = tells(vec![dragon, about, told("multi_kill", "Double kill", 17_400)]);
        let moments = with_told(of(&markers, &kinds), &kinds, &[from]);
        let words: Vec<_> = moments.iter().map(|m| (m.time.as_str(), m.label.as_str())).collect();
        let expected = [("0:12", "First blood"), ("0:15", "Dragon fight"), ("0:17", "Double kill")];
        assert_eq!(words, expected, "a kill's count names the kill it counts");
        assert_eq!(moments[0].sign, Sign::Mark(Mark::Diamond), "a named kill keeps its mark");
        assert_eq!(moments[0].details[0].node(), Some(&list));
        assert_eq!(moments[1].sign, Sign::Icon(icons::TROPHY, Tone::Neutral));
        let mut taken = told("team_kill", "Team kill", 3_000);
        taken.moment.icon = Some(backspin_contract::view::Icon(Mark::Bullet.icon_name().into()));
        assert_eq!(sign_of(&kinds, &taken), Sign::Mark(Mark::Bullet), "a sign taken over");
        assert_eq!(moments[1].until, Some(s(18_000)));
        assert_eq!(moments[1].name, "Jump to the dragon fight at 0:15");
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
