//! The rules of a collection: which clips it shows by itself, "all clips with an ace in the last
//! 90 days". Rules of different fields must all hold; of the values of one field any is enough,
//! except where the user asked for all of the tags.
//!
//! They read as one sentence ([`Rules::sentence`]) and are edited value by value
//! ([`Rules::switch`]). On the disk they keep the shape the collections file of earlier Backspins
//! has, so that is read as it is.

use backspin::contract::place::WallFilter;
use backspin::prelude::*;

/// See the module.
#[data]
#[derive(Default)]
#[serde(default)]
pub struct Rules {
    pub games: Vec<String>,
    pub events: Vec<MomentRule>,
    pub tags: Option<TagRule>,
    pub saved_as: Vec<SavedAs>,
    pub favourite: Option<bool>,
    pub facets: Vec<Facet>,
    pub created: Option<Created>,
    pub duration: Option<Length>,
    /// In the title, in small letters.
    pub title: Option<String>,
    pub places: Vec<Kept>,
}

/// At least so many of a kind of moment.
#[data]
pub struct MomentRule {
    pub kind: String,
    #[serde(default)]
    pub at_least: u32,
}

#[data]
#[serde(rename_all = "snake_case")]
pub enum TagRule {
    AnyOf(Vec<String>),
    AllOf(Vec<String>),
}

#[data]
#[derive(Copy)]
#[serde(rename_all = "snake_case")]
pub enum SavedAs {
    Manual,
    Auto,
    Recording,
    Export,
}

/// What the game said of its session: its `mode`, `map` or `scenario`.
#[data]
pub struct Facet {
    pub kind: String,
    pub value: String,
}

#[data]
#[derive(Copy)]
#[serde(rename_all = "snake_case")]
pub enum Created {
    /// From the one on and before the other.
    Between {
        from: Option<Time>,
        until: Option<Time>,
    },
    LastDays(u32),
}

/// In steps of 100 ns, both ends included.
#[data]
#[derive(Copy)]
pub struct Length {
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
}

#[data]
#[derive(Copy)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    ThisPcOnly,
    AlsoCopied,
    OnlyCopy,
}

/// One part of the sentence.
#[data]
#[derive(Copy, Eq)]
pub enum Part {
    Games,
    Moments,
    Tags,
    SavedAs,
    Favourite,
    Created,
    Kept,
    Session,
    Length,
    Title,
}

const DAY: Span = mins(24 * 60);
const TICKS_IN_A_MILLISECOND: i64 = 10_000;

impl Part {
    /// In the order of the sentence.
    const ALL: [Self; 10] = [
        Self::Games,
        Self::Moments,
        Self::Tags,
        Self::SavedAs,
        Self::Favourite,
        Self::Created,
        Self::Kept,
        Self::Session,
        Self::Length,
        Self::Title,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Games => "Game",
            Self::Moments => "Moment",
            Self::Tags => "Tag",
            Self::SavedAs => "Saved as",
            Self::Favourite => "Favourite",
            Self::Created => "Date",
            Self::Kept => "Where",
            Self::Session => "Session",
            Self::Length => "Length",
            Self::Title => "Title",
        }
    }

    /// The words before its value.
    fn lead(self) -> &'static str {
        match self {
            Self::Games => "from",
            Self::Moments => "with",
            Self::Tags => "tagged",
            Self::SavedAs => "saved as",
            Self::Favourite => "that are",
            Self::Created => "in the",
            Self::Kept => "kept",
            Self::Session => "on",
            Self::Length => "lasting",
            Self::Title => "named",
        }
    }
}

/// A value a rule can have, for the list the user picks from.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub key: String,
    pub label: String,
    pub is_on: bool,
}

/// What the library has to offer for rules, the most used first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    /// Ids and names.
    pub games: Vec<(String, String)>,
    /// Kinds of moments and their names.
    pub moments: Vec<(String, String)>,
    pub tags: Vec<String>,
}

impl Known {
    pub fn of(clips: &[Clip]) -> Self {
        let games = clips.iter().filter(|clip| !clip.game.is_empty());
        let games = games.map(|clip| (clip.game.as_str(), clip.game_name.as_str()));
        // A streak only counts others, so it is no kind to ask for.
        let moments = clips.iter().flat_map(|clip| &clip.moments).filter(|own| own.count == 0);
        let moments = moments.map(|own| (own.kind.as_str(), own.label.as_str()));
        Self { games: by_use(games), moments: by_use(moments), tags: crate::tags::in_use(clips) }
    }
}

/// Each key once with its first name that is none of the empty ones, the most frequent first.
fn by_use<'a>(all: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<(String, String)> {
    let mut found: Vec<(&str, &str, usize)> = Vec::new();
    for (key, name) in all {
        match found.iter_mut().find(|(own, _, _)| *own == key) {
            Some((_, own, count)) => {
                *count += 1;
                if own.is_empty() {
                    *own = name;
                }
            }
            None => found.push((key, name, 1)),
        }
    }
    found.sort_by_key(|(_, _, count)| std::cmp::Reverse(*count));
    let named = |(key, name, _): (&str, &str, usize)| {
        (key.to_owned(), if name.is_empty() { key } else { name }.to_owned())
    };
    found.into_iter().map(named).collect()
}

fn name_of(known: &[(String, String)], key: &str) -> String {
    known.iter().find(|(own, _)| own == key).map_or(key, |(_, name)| name).to_owned()
}

const SAVED_AS: [(SavedAs, &str, &str); 4] = [
    (SavedAs::Manual, "Clip", "a clip"),
    (SavedAs::Auto, "Auto clip", "an auto clip"),
    (SavedAs::Recording, "Recording", "a recording"),
    (SavedAs::Export, "Edit", "an edit"),
];
const KEPT: [(Kept, &str, &str); 3] = [
    (Kept::ThisPcOnly, "Only on this PC", "only on this PC"),
    (Kept::AlsoCopied, "Also in the cloud", "also in the cloud"),
    (Kept::OnlyCopy, "Only in the cloud", "only in the cloud"),
];
const LAST_DAYS: [u32; 4] = [7, 30, 90, 365];

impl Rules {
    /// What the user narrowed the wall by.
    pub fn of_wall(filter: WallFilter) -> Self {
        let kept = filter.kept.map(|kept| match (kept.is_here, kept.has_copy) {
            (true, false) => Kept::ThisPcOnly,
            (true, true) => Kept::AlsoCopied,
            (false, _) => Kept::OnlyCopy,
        });
        let facets = filter.session.into_iter().map(|(kind, value)| Facet { kind, value });
        let moment = filter.moment.map(|own| MomentRule { kind: own.kind, at_least: own.at_least });
        Self {
            games: filter.game.into_iter().collect(),
            events: moment.into_iter().collect(),
            tags: filter.tag.map(|tag| TagRule::AnyOf(vec![tag])),
            saved_as: filter.origin.and_then(saved_as).into_iter().collect(),
            favourite: filter.only_favourites.then_some(true),
            facets: facets.collect(),
            places: kept.into_iter().collect(),
            ..Self::default()
        }
    }

    pub fn fits(&self, clip: &Clip, now: Time) -> bool {
        let any = |is_free: bool, fits: bool| is_free || fits;
        any(self.games.is_empty(), self.games.contains(&clip.game))
            && any(
                self.saved_as.is_empty(),
                saved_as(clip.origin).is_some_and(|own| self.saved_as.contains(&own)),
            )
            && any(self.places.is_empty(), self.places.contains(&kept(clip)))
            && any(self.events.is_empty(), self.events.iter().any(|rule| rule.fits(clip)))
            && self.favourite.is_none_or(|wanted| wanted == clip.favourite)
            && self.tags.as_ref().is_none_or(|rule| rule.fits(&clip.tags))
            && self.created.is_none_or(|rule| rule.fits(clip.created, now))
            && self.duration.is_none_or(|rule| rule.fits(clip.length))
            && self.title.as_ref().is_none_or(|text| clip.title.to_lowercase().contains(text))
            && self.facets.iter().all(|asked| {
                let held = clip.session.get(&asked.kind);
                let mut same_kind = self.facets.iter().filter(|own| own.kind == asked.kind);
                same_kind.any(|own| held == Some(&own.value))
            })
    }

    pub fn has(&self, part: Part) -> bool {
        match part {
            Part::Games => !self.games.is_empty(),
            Part::Moments => !self.events.is_empty(),
            Part::Tags => self.tags.is_some(),
            Part::SavedAs => !self.saved_as.is_empty(),
            Part::Favourite => self.favourite.is_some(),
            Part::Created => self.created.is_some(),
            Part::Kept => !self.places.is_empty(),
            Part::Session => !self.facets.is_empty(),
            Part::Length => self.duration.is_some(),
            Part::Title => self.title.is_some(),
        }
    }

    pub fn clear(&mut self, part: Part) {
        match part {
            Part::Games => self.games.clear(),
            Part::Moments => self.events.clear(),
            Part::Tags => self.tags = None,
            Part::SavedAs => self.saved_as.clear(),
            Part::Favourite => self.favourite = None,
            Part::Created => self.created = None,
            Part::Kept => self.places.clear(),
            Part::Session => self.facets.clear(),
            Part::Length => self.duration = None,
            Part::Title => self.title = None,
        }
    }

    /// The rules the user can still add: those a list can offer values for.
    pub fn free(&self, known: &Known) -> Vec<Part> {
        let is_free = |part: &Part| !self.has(*part) && !self.offers(*part, known).is_empty();
        Part::ALL.into_iter().filter(is_free).collect()
    }

    /// The values to pick from; none for a part that can only be taken away.
    pub fn offers(&self, part: Part, known: &Known) -> Vec<Offer> {
        let named = |all: &[(String, String)], held: Vec<&String>| {
            let lost = held.iter().filter(|own| !all.iter().any(|(key, _)| key == **own));
            let lost = lost.map(|own| ((*own).clone(), (*own).clone()));
            let all = all.iter().cloned().chain(lost.collect::<Vec<_>>());
            let offer = |(key, label)| Offer { is_on: held.contains(&&key), key, label };
            all.map(offer).collect()
        };
        match part {
            Part::Games => named(&known.games, self.games.iter().collect()),
            Part::Moments => {
                named(&known.moments, self.events.iter().map(|own| &own.kind).collect())
            }
            Part::Tags => {
                let tags: Vec<_> =
                    known.tags.iter().map(|tag| (tag.clone(), tag.clone())).collect();
                named(&tags, self.tags.iter().flat_map(TagRule::tags).collect())
            }
            Part::SavedAs => offers(&SAVED_AS, |own| self.saved_as.contains(own)),
            Part::Kept => offers(&KEPT, |own| self.places.contains(own)),
            Part::Favourite => [(true, "Starred"), (false, "Not starred")]
                .map(|(key, label)| Offer {
                    key: key.to_string(),
                    label: label.to_owned(),
                    is_on: self.favourite == Some(key),
                })
                .into(),
            Part::Created => LAST_DAYS
                .map(|days| Offer {
                    key: days.to_string(),
                    label: format!("Last {days} days"),
                    is_on: self.created == Some(Created::LastDays(days)),
                })
                .into(),
            Part::Session | Part::Length | Part::Title => Vec::new(),
        }
    }

    /// Takes a value of [`Rules::offers`] in, or out again.
    pub fn switch(&mut self, part: Part, key: &str) {
        match part {
            Part::Games => switch(&mut self.games, key.to_owned()),
            Part::Moments => match self.events.iter().position(|own| own.kind == key) {
                Some(at) => drop(self.events.remove(at)),
                None => self.events.push(MomentRule { kind: key.to_owned(), at_least: 1 }),
            },
            Part::Tags => {
                let is_all = self.asks_all_tags();
                let mut tags = self.tags.take().map(TagRule::into_tags).unwrap_or_default();
                switch(&mut tags, key.to_owned());
                self.tags = (!tags.is_empty()).then(|| TagRule::new(tags, is_all));
            }
            Part::SavedAs => switch_known(&mut self.saved_as, &SAVED_AS, key),
            Part::Kept => switch_known(&mut self.places, &KEPT, key),
            Part::Favourite => {
                let wanted = Some(key == "true");
                self.favourite = wanted.filter(|_| self.favourite != wanted);
            }
            Part::Created => {
                let wanted = key.parse().ok().map(Created::LastDays);
                self.created = wanted.filter(|_| self.created != wanted);
            }
            Part::Session | Part::Length | Part::Title => {}
        }
    }

    pub fn set_at_least(&mut self, kind: &str, count: u32) {
        if let Some(rule) = self.events.iter_mut().find(|own| own.kind == kind) {
            rule.at_least = count.max(1);
        }
    }

    pub fn asks_all_tags(&self) -> bool {
        matches!(self.tags, Some(TagRule::AllOf(_)))
    }

    pub fn ask_all_tags(&mut self, is_all: bool) {
        self.tags = self.tags.take().map(|own| TagRule::new(own.into_tags(), is_all));
    }

    /// The parts that are set, each with the words before its value and the value:
    /// `with` `an ace`, `in the` `last 90 days`.
    pub fn sentence(&self, known: &Known) -> Vec<(Part, &'static str, String)> {
        let set = Part::ALL.into_iter().filter(|part| self.has(*part));
        set.map(|part| (part, part.lead(), self.value(part, known))).collect()
    }

    fn value(&self, part: Part, known: &Known) -> String {
        match part {
            Part::Games => list("or", self.games.iter().map(|game| name_of(&known.games, game))),
            Part::Moments => list("or", self.events.iter().map(|rule| rule.words(known))),
            Part::Tags => {
                let word = if self.asks_all_tags() { "and" } else { "or" };
                list(word, self.tags.iter().flat_map(TagRule::tags).cloned())
            }
            Part::SavedAs => words(&SAVED_AS, &self.saved_as),
            Part::Kept => words(&KEPT, &self.places),
            Part::Favourite => {
                if self.favourite == Some(false) { "not starred" } else { "starred" }.to_owned()
            }
            Part::Created => match self.created {
                Some(Created::LastDays(1)) => "last day".to_owned(),
                Some(Created::LastDays(days)) => format!("last {days} days"),
                _ => "set dates".to_owned(),
            },
            Part::Session => list("or", self.facets.iter().map(|own| own.value.clone())),
            Part::Length => {
                let secs = |ticks: i64| ticks / TICKS_IN_A_MILLISECOND / 1000;
                match self.duration.map(|own| (own.min, own.max)) {
                    Some((Some(min), Some(max))) => format!("{} to {} s", secs(min), secs(max)),
                    Some((Some(min), None)) => format!("at least {} s", secs(min)),
                    Some((None, Some(max))) => format!("at most {} s", secs(max)),
                    _ => String::new(),
                }
            }
            Part::Title => format!("“{}”", self.title.as_deref().unwrap_or_default()),
        }
    }
}

impl MomentRule {
    fn fits(&self, clip: &Clip) -> bool {
        let is_it = |own: &&Moment| own.kind == self.kind || own.counts_as.contains(&self.kind);
        let own = clip.moments.iter().filter(is_it);
        // A streak says how many there were, also of those that have no moment of their own.
        let (single, streaks): (Vec<_>, Vec<_>) = own.partition(|own| own.count == 0);
        let most = streaks.iter().map(|own| own.count as usize).max().unwrap_or(0);
        single.len().max(most) >= self.at_least.max(1) as usize
    }

    /// `an ace`, `3 × kill`
    fn words(&self, known: &Known) -> String {
        let name = name_of(&known.moments, &self.kind).to_lowercase();
        let has_vowel = name.starts_with(['a', 'e', 'i', 'o', 'u']);
        match self.at_least {
            0 | 1 => format!("{} {name}", if has_vowel { "an" } else { "a" }),
            count => format!("{count} × {name}"),
        }
    }
}

impl TagRule {
    fn new(tags: Vec<String>, is_all: bool) -> Self {
        if is_all { Self::AllOf(tags) } else { Self::AnyOf(tags) }
    }

    fn tags(&self) -> &Vec<String> {
        let (Self::AnyOf(tags) | Self::AllOf(tags)) = self;
        tags
    }

    fn into_tags(self) -> Vec<String> {
        let (Self::AnyOf(tags) | Self::AllOf(tags)) = self;
        tags
    }

    fn fits(&self, held: &[String]) -> bool {
        match self {
            Self::AnyOf(tags) => tags.iter().any(|tag| held.contains(tag)),
            Self::AllOf(tags) => tags.iter().all(|tag| held.contains(tag)),
        }
    }
}

impl Created {
    fn fits(self, created: Time, now: Time) -> bool {
        match self {
            Self::Between { from, until } => {
                from.is_none_or(|from| created >= from) && until.is_none_or(|until| created < until)
            }
            Self::LastDays(days) => created >= now - Span(DAY.0 * i64::from(days)),
        }
    }
}

impl Length {
    fn fits(self, length: Span) -> bool {
        let ticks = length.0.saturating_mul(TICKS_IN_A_MILLISECOND);
        self.min.is_none_or(|min| ticks >= min) && self.max.is_none_or(|max| ticks <= max)
    }
}

fn saved_as(origin: Origin) -> Option<SavedAs> {
    Some(match origin {
        Origin::Hotkey => SavedAs::Manual,
        Origin::Auto => SavedAs::Auto,
        Origin::Recording => SavedAs::Recording,
        Origin::Export => SavedAs::Export,
        Origin::Newer => return None,
    })
}

fn kept(clip: &Clip) -> Kept {
    match (clip.is_here, clip.has_copy) {
        (true, false) => Kept::ThisPcOnly,
        (true, true) => Kept::AlsoCopied,
        (false, _) => Kept::OnlyCopy,
    }
}

/// The fixed choices of a part, by their names.
fn offers<T>(all: &[(T, &str, &str)], is_on: impl Fn(&T) -> bool) -> Vec<Offer> {
    let offer = |(own, label, _): &(T, &str, &str)| {
        let label = (*label).to_owned();
        Offer { key: label.clone(), label, is_on: is_on(own) }
    };
    all.iter().map(offer).collect()
}

fn switch_known<T: Copy + PartialEq>(held: &mut Vec<T>, all: &[(T, &str, &str)], key: &str) {
    if let Some((own, _, _)) = all.iter().find(|(_, label, _)| *label == key) {
        switch(held, *own);
    }
}

fn words<T: PartialEq>(all: &[(T, &str, &str)], held: &[T]) -> String {
    let held = all.iter().filter(|(own, _, _)| held.contains(own));
    list("or", held.map(|(_, _, words)| (*words).to_owned()))
}

fn switch<T: PartialEq>(held: &mut Vec<T>, value: T) {
    match held.iter().position(|own| *own == value) {
        Some(at) => drop(held.remove(at)),
        None => held.push(value),
    }
}

/// `a, b or c`
pub fn list(word: &str, all: impl Iterator<Item = String>) -> String {
    let mut all: Vec<String> = all.collect();
    match all.pop() {
        Some(last) if all.is_empty() => last,
        Some(last) => format!("{} {word} {last}", all.join(", ")),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use backspin::test::clip;

    use super::*;

    const NOW: Time = Time(1_000 * DAY.0);

    fn moment(kind: &str, counts_as: &[&str], count: u32) -> Moment {
        let counts_as = counts_as.iter().map(|own| (*own).to_owned()).collect();
        Moment { kind: kind.to_owned(), counts_as, count, ..Moment::default() }
    }

    fn at_least(kind: &str, at_least: u32) -> Rules {
        let rule = MomentRule { kind: kind.to_owned(), at_least };
        Rules { events: vec![rule], ..Rules::default() }
    }

    #[test]
    fn a_clip_fits_when_every_rule_holds() {
        let ace = Clip {
            title: "Ace on Mirage".to_owned(),
            tags: vec!["ace".to_owned(), "funny".to_owned()],
            created: NOW - DAY,
            session: [("map".to_owned(), "de_mirage".to_owned())].into(),
            moments: vec![
                moment("headshot", &["kill"], 0),
                moment("kill", &[], 0),
                moment("streak", &["kill"], 5),
            ],
            has_copy: true,
            ..clip("cs2")
        };
        let tags = |all: bool, tags: &[&str]| {
            let tags = tags.iter().map(|tag| (*tag).to_owned()).collect();
            Rules { tags: Some(TagRule::new(tags, all)), ..Rules::default() }
        };
        let facet = |kind: &str, value: &str| Facet { kind: kind.into(), value: value.into() };
        let session = |facets: Vec<Facet>| Rules { facets, ..Rules::default() };
        let length = |min, max| Rules { duration: Some(Length { min, max }), ..Rules::default() };
        let kept = |place| Rules { places: vec![place], ..Rules::default() };
        let created = |created| Rules { created: Some(created), ..Rules::default() };
        let cases = [
            ("any tag", tags(false, &["ace", "sad"]), true),
            ("all tags", tags(true, &["ace", "sad"]), false),
            ("a headshot is a kill", at_least("kill", 2), true),
            ("a streak counts for its kind", at_least("kill", 5), true),
            ("more than the streak", at_least("kill", 6), false),
            ("a kind on its own", at_least("headshot", 2), false),
            ("the last days", created(Created::LastDays(1)), true),
            (
                "an end is not in it",
                created(Created::Between { from: None, until: Some(NOW - DAY) }),
                false,
            ),
            ("30 s, both ends in", length(Some(300_000_000), Some(300_000_000)), true),
            ("too short", length(Some(300_000_001), None), false),
            (
                "one of two maps",
                session(vec![facet("map", "de_nuke"), facet("map", "de_mirage")]),
                true,
            ),
            (
                "a mode it does not know",
                session(vec![facet("map", "de_mirage"), facet("mode", "x")]),
                false,
            ),
            ("also in the cloud", kept(Kept::AlsoCopied), true),
            ("only here", kept(Kept::ThisPcOnly), false),
            ("its title", Rules { title: Some("mirage".into()), ..Rules::default() }, true),
            ("two rules, one fails", Rules { favourite: Some(true), ..at_least("kill", 1) }, false),
        ];
        for (name, rules, fits) in cases {
            assert_eq!(rules.fits(&ace, NOW), fits, "{name}");
        }
    }

    #[test]
    fn the_rules_read_as_one_sentence() {
        let known = Known {
            games: vec![("cs2".into(), "Counter-Strike 2".into())],
            moments: vec![("ace".into(), "Ace".into()), ("kill".into(), "Kill".into())],
            tags: vec!["funny".into()],
        };
        let mut rules = Rules::default();
        rules.switch(Part::Games, "cs2");
        rules.switch(Part::Moments, "ace");
        rules.switch(Part::Moments, "kill");
        rules.set_at_least("kill", 3);
        rules.switch(Part::Created, "90");
        let sentence = rules.sentence(&known);
        let words: Vec<_> =
            sentence.iter().map(|(_, lead, value)| format!("{lead} {value}")).collect();
        assert_eq!(
            words.join(" "),
            "from Counter-Strike 2 with an ace or 3 × kill in the last 90 days"
        );
        assert_eq!(rules.free(&known), [Part::Tags, Part::SavedAs, Part::Favourite, Part::Kept]);

        // What is switched off again leaves no rule behind.
        for (part, key) in [
            (Part::Games, "cs2"),
            (Part::Moments, "ace"),
            (Part::Moments, "kill"),
            (Part::Created, "90"),
        ] {
            rules.switch(part, key);
        }
        assert_eq!(rules, Rules::default());
    }
}
