//! The kinds of a clip's markers, as the clip's own file describes them (`Sidecar::kinds`): one
//! [`MarkerKind`] per id its markers use, with its words, its mark, the kinds it counts as, its
//! weight and, for a streak, the kind it counts. The recorder writes them from the game's
//! declarations when it cuts the clip ([`declared`], [`describe`]); from then on titles, the
//! library's filter and ranking, the editor's moments and the marker painter read the clip's own
//! entries and no declaration. A clip keeps its words when its game later renames or drops a kind,
//! as it keeps its game's name.
//!
//! - **In English, said in the language in use** (module [`super::words`]): the fields hold the
//!   words as the file keeps them; a surface shows [`MarkerKind::one`], [`MarkerKind::many`],
//!   [`MarkerKind::title`] and [`MarkerKind::label`].
//! - **Which entries a clip holds** ([`describe`]): one per id its markers use; one per id such
//!   an entry names (the kinds it counts as, the kind a streak counts); and the streaks over
//!   those kinds, since a kind a streak counts reads with its count ("1 kill", [`super::title`]).
//! - **`counts_as` is flattened** when the entry is made: every kind it counts as, the nearest
//!   first (a one-tap's are `headshot`, then `kill`). A reader looks each id up once
//!   ([`ancestors`]) and never follows one entry's list into another's, so a hand-edited file
//!   whose lists name themselves, each other or nothing at all cannot make it loop: an id without
//!   an entry is skipped.
//! - **Files without entries.** A sidecar from before version 6 holds none, and an add-on's
//!   raw patch raises a version without adding any; reading such a file fills them in memory
//!   from the legacy table (`super::legacy`), so the next typed write stores them.
//! - **Files of a newer build.** An entry this build cannot read is skipped when the list
//!   loads, as an unknown facet is; its markers then read as a kind without words
//!   ([`label_of`], [`mark_of`]).

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

use super::legacy;
use super::marker::ClipMarker;
use super::words;
use crate::event::{BOOKMARK, EventDef, Mark, Role, ValueWords};

/// The id of the kill streak in files from before version 6. The library's filter of those
/// builds kept a multi-kill by its count alone (`{"kills": 3}`); read today, that is this kind
/// with that value.
pub const OLD_KILL_STREAK: &str = legacy::MULTI_KILL;

/// One kind of a clip's markers (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkerKind {
    /// The id its markers carry as `kind`.
    pub id: String,
    /// One event: a moment's label ("Kill", "Round won").
    pub one: String,
    /// Several: a filter's row ("Kills", "Round wins").
    pub many: String,
    /// The word in a clip's title, in lower case ("kill", "round won").
    pub title: String,
    /// How a marker's value reads; `None` for a kind whose markers carry none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<ValueText>,
    /// Its look on the filmstrip.
    pub mark: Mark,
    /// The ids of the kinds it counts as, the nearest first (module doc).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counts_as: Vec<String>,
    /// Its place in titles and in the day's ranking; 0 never names a clip.
    pub weight: u8,
    /// For a streak: the id of the kind it counts. Its markers carry that count as their value
    /// and are no moments of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak_of: Option<String>,
}

impl MarkerKind {
    /// The entry of the declared kind `def` of a game whose kinds are `events`.
    pub fn of_def(def: &EventDef, events: &[&'static EventDef]) -> Self {
        Self {
            id: def.id.to_owned(),
            one: def.words.one.source().to_owned(),
            many: def.words.many.source().to_owned(),
            title: def.words.title.source().to_owned(),
            value: def.value.as_ref().map(ValueText::of_words),
            mark: def.mark,
            counts_as: def.ancestors(events).map(|ancestor| ancestor.id.to_owned()).collect(),
            weight: def.weight,
            streak_of: match def.role {
                Role::Moment => None,
                Role::Streak { of, .. } => Some(of.to_owned()),
            },
        }
    }

    /// Whether its markers are a streak's counts and no moments (module doc of
    /// [`crate::event`]'s definitions, Three notions).
    pub fn is_streak(&self) -> bool {
        self.streak_of.is_some()
    }

    /// What a marker of this kind with `value` reads as: its value's words where the kind has
    /// them ("3K", "Ace", "Clutch 1v2"), else the kind's one word ("Kill").
    pub fn label(&self, value: u32) -> String {
        let Some(words) = &self.value else { return self.one().to_owned() };
        if let Some(name) = self.value_name(value) {
            return name.to_owned();
        }
        let pattern = |_, value: Option<ValueWords>| value.map(|value| value.pattern);
        words::of_kind(&self.id, &words.pattern, pattern).replace("{n}", &value.to_string())
    }

    /// The name `value` has of its own ("Ace").
    pub fn value_name(&self, value: u32) -> Option<&str> {
        let named = self.value.as_ref()?.named.iter().find(|named| named.value == value)?;
        let said = |_, words: Option<ValueWords>| {
            let declared = words.map_or(&[][..], |words| words.named);
            declared.iter().filter(move |(named, _)| *named == value).map(|(_, name)| *name)
        };
        Some(words::of_kind(&self.id, &named.name, said))
    }

    /// Its one word, in the language in use.
    pub fn one(&self) -> &str {
        words::of_kind(&self.id, &self.one, |words, _| [words.one])
    }

    /// Its word for several, in the language in use.
    pub fn many(&self) -> &str {
        words::of_kind(&self.id, &self.many, |words, _| [words.many])
    }

    /// Its word inside a title, in the language in use.
    pub fn title(&self) -> &str {
        words::of_kind(&self.id, &self.title, |words, _| [words.title])
    }
}

/// How a marker's value reads: a streak's count as "3K", five as "Ace".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueText {
    /// The words of a value without a name of its own; `{n}` stands for the value.
    pub pattern: String,
    /// The values with a name of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<NamedValue>,
}

/// One value with a name of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedValue {
    pub value: u32,
    pub name: String,
}

impl ValueText {
    fn of_words(words: &ValueWords) -> Self {
        let named = words.named.iter();
        Self {
            pattern: words.pattern.source().to_owned(),
            named: named
                .map(|&(value, name)| NamedValue { value, name: name.source().to_owned() })
                .collect(),
        }
    }
}

/// The entry of `id` among `kinds`.
pub fn find<'a>(kinds: &'a [MarkerKind], id: &str) -> Option<&'a MarkerKind> {
    kinds.iter().find(|kind| kind.id == id)
}

/// The kinds `kind` counts as among `kinds`, the nearest first: each id of its list looked up
/// once, without itself, a second mention or an id `kinds` does not hold (module doc).
pub fn ancestors<'a>(
    kinds: &'a [MarkerKind],
    kind: &'a MarkerKind,
) -> impl Iterator<Item = &'a MarkerKind> + 'a {
    let listed = kind.counts_as.iter().enumerate();
    listed.filter_map(move |(place, id)| {
        let is_new = *id != kind.id && !kind.counts_as.iter().take(place).any(|seen| seen == id);
        find(kinds, id).filter(|_| is_new)
    })
}

/// Whether `kind` is `id` or counts as it.
pub fn counts_as(kinds: &[MarkerKind], kind: &MarkerKind, id: &str) -> bool {
    kind.id == id || ancestors(kinds, kind).any(|ancestor| ancestor.id == id)
}

/// The kinds the event behind a marker of `kind` counts for among `kinds`, the nearest first:
/// a moment's own kind and the kinds that one counts as; for a streak's count the kind it
/// counts and what that one counts as, never the streak itself.
pub fn counted_for<'a>(
    kinds: &'a [MarkerKind],
    kind: &'a MarkerKind,
) -> impl Iterator<Item = &'a MarkerKind> + 'a {
    let nearest = match &kind.streak_of {
        Some(counted) => find(kinds, counted),
        None => Some(kind),
    };
    nearest
        .into_iter()
        .flat_map(move |nearest| std::iter::once(nearest).chain(ancestors(kinds, nearest)))
}

/// Whether a marker of `id` is a moment of its clip: every marker but a streak's count, which
/// stands at the time of the event it counted and is no second moment beside it. A kind without
/// an entry is a moment.
pub fn is_moment(kinds: &[MarkerKind], id: &str) -> bool {
    find(kinds, id).is_none_or(|kind| !kind.is_streak())
}

/// What `marker` reads as: its own words, else its kind's ([`MarkerKind::label`]); the id itself
/// for a kind without an entry.
pub fn label_of(kinds: &[MarkerKind], marker: &ClipMarker) -> String {
    if let Some(own) = &marker.label {
        return own.clone();
    }
    find(kinds, &marker.kind).map_or_else(|| marker.kind.clone(), |kind| kind.label(marker.value))
}

/// The entry the files from before version 6 read the kind `id` with, for a surface that has
/// to name a kind no clip at hand describes (the library's chip of a kept filter over a wall
/// without such a clip). `None` for an id those files never named.
pub fn of_older_files(id: &str) -> Option<MarkerKind> {
    legacy::kind(id)
}

/// The mark of the kind `id`; [`Mark::Plain`] for a kind without an entry.
pub fn mark_of(kinds: &[MarkerKind], id: &str) -> Mark {
    find(kinds, id).map_or(Mark::Plain, |kind| kind.mark)
}

/// The entries of every kind a game with the declared kinds `events` can mark a clip with: its
/// own and the base's bookmark.
pub fn declared(events: &[&'static EventDef]) -> Vec<MarkerKind> {
    let own = events.iter().map(|def| MarkerKind::of_def(def, events));
    own.chain(std::iter::once(MarkerKind::of_def(&BOOKMARK, &[]))).collect()
}

/// The entries a clip with `markers` holds (module doc, Which entries a clip holds), taken from
/// `known` (a game's [`declared`] kinds, or the entries of the clip it was cut from) and, for an
/// id `known` does not hold, from the legacy table. An id neither holds gets no entry.
pub fn describe(markers: &[ClipMarker], known: &[MarkerKind]) -> Vec<MarkerKind> {
    let mut kinds = Vec::new();
    complete(&mut kinds, markers, known);
    kinds
}

/// Adds to `kinds` the entries `markers` need and `kinds` lacks ([`describe`]). `kinds`' own
/// entries stay as they are and in their order.
pub(super) fn complete(kinds: &mut Vec<MarkerKind>, markers: &[ClipMarker], known: &[MarkerKind]) {
    let mut added = Added { kinds, from_known: Vec::new(), known };
    let first = added.kinds.len();
    for marker in markers {
        added.add(&marker.kind);
    }
    // Each entry added here is visited once and adds only ids not yet held, so a ring of ids
    // ends when every id of it is held.
    let mut next = first;
    while let Some(kind) = added.kinds.get(next) {
        let named: Vec<String> = kind.counts_as.iter().chain(&kind.streak_of).cloned().collect();
        let counted = kind.id.clone();
        for id in named {
            added.add(&id);
        }
        // The streaks over a kind come from where the kind's own entry came from.
        let is_known = added.from_known.get(next - first).copied().unwrap_or(false);
        let streaks: Vec<String> = if is_known {
            let over = known.iter().filter(|kind| kind.streak_of.as_deref() == Some(&*counted));
            over.map(|streak| streak.id.clone()).collect()
        } else {
            legacy::streaks_of(&counted).map(str::to_owned).collect()
        };
        for streak in streaks {
            added.add(&streak);
        }
        next += 1;
    }
}

/// The entries [`complete`] adds to a list, each with where it came from.
struct Added<'a> {
    kinds: &'a mut Vec<MarkerKind>,
    /// Per added entry, in order: whether `known` gave it; else the legacy table did.
    from_known: Vec<bool>,
    known: &'a [MarkerKind],
}

impl Added<'_> {
    /// Adds the entry of `id`, from `known` or else from the legacy table, unless the list
    /// holds one.
    fn add(&mut self, id: &str) {
        if find(self.kinds, id).is_some() {
            return;
        }
        let known = find(self.known, id).cloned();
        let is_known = known.is_some();
        if let Some(kind) = known.or_else(|| legacy::kind(id)) {
            self.kinds.push(kind);
            self.from_known.push(is_known);
        }
    }
}

/// Reads a sidecar's `kinds`: the entries this build reads, the first of each id; every other
/// entry is skipped (module doc, Files of a newer build).
pub(super) fn read_list<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<MarkerKind>, D::Error> {
    /// One entry of the list: a kind this build reads, or anything else.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Known(MarkerKind),
        Other(IgnoredAny),
    }
    let mut kinds: Vec<MarkerKind> = Vec::new();
    for entry in Vec::<Entry>::deserialize(deserializer)? {
        if let Entry::Known(kind) = entry
            && find(&kinds, &kind.id).is_none()
        {
            kinds.push(kind);
        }
    }
    Ok(kinds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Sidecar;
    use crate::clip::test_markers::{CAPTURE, EVENTS, OBJECTIVE, happened, marker, valued};

    fn ids(kinds: &[MarkerKind]) -> Vec<&str> {
        kinds.iter().map(|kind| kind.id.as_str()).collect()
    }

    /// What the recorder writes when it cuts a clip: one entry per kind its markers use, per
    /// kind those count as and per streak over them, each with the game's own words and with
    /// every kind it counts as in one flat list.
    #[test]
    fn a_clip_holds_the_declared_entries_its_markers_need_and_no_other() {
        let known = declared(&EVENTS);
        assert_eq!(ids(&known), ["objective", "capture", "spree", "bookmark"]);
        let capture = describe(&[marker("capture")], &known);
        assert_eq!(ids(&capture), ["capture", "objective", "spree"]);
        let entry = find(&capture, "capture").unwrap();
        assert_eq!((entry.one.as_str(), entry.many.as_str()), ("Capture", "Captures"));
        assert_eq!((entry.title.as_str(), entry.mark, entry.weight), ("capture", Mark::Trophy, 31));
        assert_eq!(entry.counts_as, ["objective"]);
        let spree = find(&capture, "spree").unwrap();
        assert_eq!(spree.streak_of.as_deref(), Some("objective"));
        assert_eq!(spree.label(3), "Hat-trick");
        assert_eq!(spree.label(4), "4 in a row");
        assert_eq!(ids(&describe(&[marker("bookmark")], &known)), ["bookmark"]);
        assert_eq!(ids(&describe(&[], &known)), [""; 0]);
        // A streak's own marker brings the kind it counts; an id nobody knows brings nothing.
        let counted = describe(&[valued("spree", 2), marker("dance")], &known);
        assert_eq!(ids(&counted), ["spree", "objective"]);
    }

    /// An id the game does not declare takes the entry older files read with, and with it the
    /// kinds that entry counts as and the streak over them.
    #[test]
    fn an_undeclared_id_takes_its_entry_from_the_legacy_table() {
        let kinds = describe(&[marker("one_tap"), marker("objective")], &declared(&EVENTS));
        assert_eq!(
            ids(&kinds),
            ["one_tap", "objective", "headshot", "kill", "spree", "multi_kill"]
        );
        let tap = find(&kinds, "one_tap").unwrap();
        assert_eq!(tap.counts_as, ["headshot", "kill"], "flattened, the nearest first");
        assert_eq!((tap.mark, tap.weight), (Mark::Bullet, 44));
        let multi = find(&kinds, "multi_kill").unwrap();
        assert_eq!((multi.label(3), multi.label(5)), ("3K".to_owned(), "Ace".to_owned()));
    }

    #[test]
    fn an_event_counts_for_its_kind_and_a_streaks_count_for_the_kind_it_counts() {
        let markers = [marker("one_tap"), valued("multi_kill", 2), marker("assist")];
        let kinds = describe(&markers, &[]);
        let counted = |id: &str| -> Vec<&str> {
            let kind = find(&kinds, id).unwrap();
            counted_for(&kinds, kind).map(|counted| counted.id.as_str()).collect()
        };
        assert_eq!(counted("one_tap"), ["one_tap", "headshot", "kill"]);
        assert_eq!(counted("multi_kill"), ["kill"], "never the streak itself");
        assert_eq!(counted("assist"), ["assist"]);
        let lone = MarkerKind { streak_of: Some("gone".to_owned()), ..kinds[0].clone() };
        assert_eq!(counted_for(&kinds, &lone).count(), 0, "a streak over a kind without an entry");
    }

    /// A sidecar with `markers` and `kinds` as its lists' JSON.
    fn sidecar(version: u32, markers: &str, kinds: &str) -> Sidecar {
        let json = format!(
            r#"{{"version":{version},"id":"00000000000000000000000000000007","game":"cs2",
            "game_name":"Counter-Strike 2","kind":"auto","created":1,"duration":300000000,
            "video":{{"codec":"av1","width":1,"height":1,"frame_rate":{{"num":60,"den":1}},
            "bitrate":1}},"markers":[{markers}]{kinds}}}"#
        );
        serde_json::from_str(&json).unwrap_or_else(|error| panic!("{json}: {error}"))
    }

    const AT: &str = r#""at":10000000,"source":"game_api","confidence":100"#;

    /// A marker is known by its shape: a file whose version an add-on's patch raised still
    /// holds markers of the old shape and no kinds, and reads with both.
    #[test]
    fn a_file_with_a_raised_version_and_markers_of_the_old_shape_reads_with_its_kinds() {
        let markers =
            format!(r#"{{"kind":"kill","headshot":true,{AT}}},{{"kind":"one_tap",{AT}}}"#);
        for version in [1, 5, 6, 7] {
            let read = sidecar(version, &markers, "");
            assert_eq!(read.version, version);
            assert_eq!(read.markers, [marker("one_tap")], "version {version}");
            assert_eq!(ids(&read.kinds), ["one_tap", "headshot", "kill", "multi_kill"]);
            assert_eq!(read.event_title().as_deref(), Some("One-tap"));
            let written = serde_json::to_string(&read).unwrap();
            assert!(written.contains(r#""kinds":[{"id":"one_tap","#), "{written}");
            assert_eq!(serde_json::from_str::<Sidecar>(&written).unwrap(), read);
        }
    }

    /// A hand-edited or damaged list never costs the clip: an entry that names itself, one that
    /// names an id nobody holds, two that name each other, a second entry of an id and an entry
    /// of another shape all load, and every reader ends.
    #[test]
    fn a_kinds_list_with_a_ring_a_dangling_id_and_an_unreadable_entry_loads() {
        let entry = |id: &str, counts_as: &str| {
            format!(
                r#"{{"id":"{id}","one":"{id}","many":"{id}s","title":"{id}","mark":"plus",
                "counts_as":{counts_as},"weight":9}}"#
            )
        };
        let kinds = format!(
            r#","kinds":[{},{},{},{},{},{{"id":"newer","mark":"hexagon"}},"text",7]"#,
            entry("selfish", r#"["selfish"]"#),
            entry("lost", r#"["gone","selfish","gone"]"#),
            entry("ring_a", r#"["ring_b"]"#),
            entry("ring_b", r#"["ring_a"]"#),
            entry("lost", "[]"),
        );
        let markers = ["selfish", "lost", "ring_a", "newer"]
            .map(|id| format!(r#"{{"kind":"{id}",{AT}}}"#))
            .join(",");
        let read = sidecar(6, &markers, &kinds);
        assert_eq!(ids(&read.kinds), ["selfish", "lost", "ring_a", "ring_b"]);
        let lost = find(&read.kinds, "lost").unwrap();
        assert_eq!(ids_of(ancestors(&read.kinds, lost)), ["selfish"], "each id once, known ones");
        let selfish = find(&read.kinds, "selfish").unwrap();
        assert_eq!(ancestors(&read.kinds, selfish).count(), 0, "never itself");
        let ring = find(&read.kinds, "ring_a").unwrap();
        assert_eq!(ids_of(ancestors(&read.kinds, ring)), ["ring_b"], "one step, no chain");
        assert!(counts_as(&read.kinds, ring, "ring_b") && !counts_as(&read.kinds, ring, "lost"));
        assert_eq!(read.event_title().as_deref(), Some("2 selfishs, 1 lost"));
        assert_eq!(read.markers.len(), 4, "the marker of the unreadable kind stays");
        assert_eq!(mark_of(&read.kinds, "newer"), Mark::Plain);
        assert_eq!(label_of(&read.kinds, &marker("newer")), "newer");
        assert!(is_moment(&read.kinds, "newer"));
        assert!(serde_json::from_str::<Sidecar>(&serde_json::to_string(&read).unwrap()).is_ok());
    }

    fn ids_of<'a>(kinds: impl Iterator<Item = &'a MarkerKind>) -> Vec<&'a str> {
        kinds.map(|kind| kind.id.as_str()).collect()
    }

    /// A clip cut from events describes each marker by its event's own definition, the
    /// hotkey's bookmark by the base's, with the streak over a kind from the game's
    /// declarations. An edit that keeps some markers keeps their entries, with the clip's own
    /// words, and drops the entries nothing needs any more.
    #[test]
    fn keeping_some_markers_keeps_their_entries_and_drops_the_rest() {
        let mut clip = sidecar(6, "", "");
        clip.mark(&[happened(&CAPTURE), happened(&OBJECTIVE), happened(&BOOKMARK)], &EVENTS);
        assert_eq!(clip.markers, [marker("capture"), marker("objective"), marker("bookmark")]);
        assert_eq!(ids(&clip.kinds), ["capture", "objective", "bookmark", "spree"]);
        let renamed = clip.kinds.iter_mut().find(|kind| kind.id == "objective").unwrap();
        renamed.many = "Goals".to_owned();
        clip.keep_markers(vec![marker("objective"), marker("objective")]);
        assert_eq!(ids(&clip.kinds), ["objective", "spree"]);
        assert_eq!(
            clip.event_title().as_deref(),
            Some("2 goals"),
            "the clip's words, not a table's"
        );
        clip.keep_markers(Vec::new());
        assert!(clip.kinds.is_empty() && clip.markers.is_empty());
    }
}
