//! The points add-ons read, and who gives to each (`backspin_contract::point`). It is told what
//! happens and says what is to be done ([`Step`]); the core does it.
//!
//! - **One question for all who read the same.** Each that gives is asked once for a point and what
//!   that is about, as a view of its own, however many read it. Its answer belongs to that view, so
//!   one for something else never gets here.
//! - **Everybody is told all of it**, whenever something comes, changes or goes.
//! - **A circle is never closed.** Whoever reads a point to give to another one says so; a reading
//!   that would lead back to where it began is refused. Else each answer would have the other one
//!   made anew, for ever.
//! - **What is too much is left out**, with a line for its author, and is not kept: an answer over the
//!   bounds of one, and what is over what its add-on or all of them may have in one list. Each
//!   add-on has a part there that nobody else gets, whether it has answered or not ([`Budget`]). Who
//!   was left out is asked again once there is room.
//! - **Nobody is asked without end.** An add-on that gives to many points or often to one is asked
//!   for so many of them at once and no more ([`VIEWS`]).

use std::collections::BTreeSet;

use backspin_contract::Blob;
use backspin_contract::limits::budget::{Budget, Over, Share};
use backspin_contract::message::ViewId;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::package::Package;
use backspin_contract::place::Place;
use backspin_contract::point::{
    ALL_BYTES, ALL_ELEMENTS, BYTES, ELEMENTS, Gift, OPEN, Point, elements,
};

/// The numbers of the views that are asked for a point begin here; those of windows never get so
/// far.
const FIRST: u64 = 1 << 62;

/// Whether what an add-on shows there is for a point and not for a window.
pub const fn is_for_a_point(view: ViewId) -> bool {
    view.0 >= FIRST
}

/// The most views that are open for all points together, and for those one add-on gives (our own
/// bounds).
const VIEWS: Share = Share::new(1_024, usize::MAX);
const VIEWS_OF_ONE: Share = Share::new(256, usize::MAX);
/// What one list has at most, and what of it is from one add-on.
const LIST: Share = Share::new(ALL_ELEMENTS, ALL_BYTES);
const LIST_OF_ONE: Share = Share::new(ELEMENTS, BYTES);

/// What is to be done.
#[derive(Debug, PartialEq)]
pub enum Step<R> {
    /// The add-on is asked what it gives, as the view `view`.
    Ask { addon: String, contribution: String, view: ViewId, about: Blob },
    /// Nobody wants to know it any more.
    Close { addon: String, view: ViewId },
    /// These hear what there is now.
    Tell { readers: Vec<R>, gifts: Vec<Gift> },
    /// A line for the author of `addon`.
    Say { addon: String, text: String },
}

/// What an add-on wants to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub point: Point,
    pub about: Blob,
    /// The point it reads this one for, when it gives to that.
    pub within: String,
}

/// Every reading there is; `R` names whoever reads.
pub struct Points<R> {
    readings: Vec<Reading<R>>,
    /// How many views were asked for.
    views: u64,
    /// The lines that were said already.
    said: BTreeSet<(String, String)>,
}

struct Reading<R> {
    point: Point,
    about: Blob,
    readers: Vec<Reader<R>>,
    givers: Vec<Giver>,
    /// Somebody who gives to it is not asked, for want of room.
    is_short: bool,
}

struct Reader<R> {
    key: R,
    addon: String,
    within: String,
}

struct Giver {
    addon: String,
    contribution: String,
    /// As the user knows the add-on.
    called: String,
    view: ViewId,
    gives: Gives,
}

enum Gives {
    OnItsWay,
    Value(Blob),
    /// It stopped, or what it gave is too much for one.
    Nothing,
    /// There was no room for so much beside the others.
    LeftOut(Share),
}

impl Giver {
    /// It is asked, as a view of its own.
    fn asked<R>(&mut self, views: &mut u64, about: &Blob) -> Step<R> {
        *views += 1;
        self.view = ViewId(FIRST + *views);
        self.gives = Gives::OnItsWay;
        let (addon, contribution) = (self.addon.clone(), self.contribution.clone());
        Step::Ask { addon, contribution, view: self.view, about: about.clone() }
    }

    /// What it takes of the list.
    fn takes(&self) -> Option<Share> {
        let own = match &self.gives {
            Gives::Nothing => return None,
            Gives::OnItsWay => Share::new(1, 0),
            Gives::Value(own) => Share::new(elements(own), own.0.len()),
            Gives::LeftOut(own) => *own,
        };
        Some(own)
    }
}

impl<R> Default for Points<R> {
    fn default() -> Self {
        Self { readings: Vec::new(), views: 0, said: BTreeSet::new() }
    }
}

impl<R: Clone + PartialEq> Points<R> {
    /// `addon` reads something, by the name `key`. `on` are the add-ons that are on, in the user's
    /// order.
    pub fn reads(
        &mut self,
        (key, addon): (R, &str),
        asked: Asked,
        on: &[Package],
    ) -> Result<Vec<Step<R>>, Fault> {
        let readers = self.readings.iter().flat_map(|own| &own.readers);
        if readers.filter(|own| own.addon == addon).count() >= OPEN {
            let text = format!("It reads {OPEN} points already");
            return Err(Fault { kind: FaultKind::Busy, text });
        }
        let Asked { point, about, within } = asked;
        if !within.is_empty() && self.leads(&point.name, &within) {
            let text = format!(
                "`{}` is read to give to `{within}`, which is read to give to `{}`: it would go \
                 round for ever",
                point.name, point.name
            );
            return Err(Fault { kind: FaultKind::NotAllowed, text });
        }
        let mut steps = Vec::new();
        let is_it = |own: &Reading<R>| own.point == point && own.about == about;
        let at = self.readings.iter().position(is_it).unwrap_or_else(|| {
            let (readers, givers) = (Vec::new(), Vec::new());
            self.readings.push(Reading { point, about, readers, givers, is_short: false });
            self.readings.len() - 1
        });
        let Some(own) = self.readings.get_mut(at) else { return Ok(steps) };
        let is_new = own.readers.is_empty();
        own.readers.push(Reader { key: key.clone(), addon: addon.to_owned(), within });
        if is_new {
            self.gather(at, on, &mut steps);
        }
        let gifts = self.gifts(at, &mut steps);
        steps.push(Step::Tell { readers: vec![key], gifts });
        Ok(in_order(steps))
    }

    /// Whether the point `from` is given to by somebody who reads `to` for it, however many lie
    /// between.
    fn leads(&self, from: &str, to: &str) -> bool {
        let mut seen = BTreeSet::from([from]);
        let mut next = vec![from];
        while let Some(own) = next.pop() {
            if own == to {
                return true;
            }
            let reads = self
                .readings
                .iter()
                .filter(|reading| reading.readers.iter().any(|reader| reader.within == own));
            next.extend(reads.map(|own| own.point.name.as_str()).filter(|own| seen.insert(own)));
        }
        false
    }

    /// Whether nobody reads anything.
    pub const fn is_idle(&self) -> bool {
        self.readings.is_empty()
    }

    /// Whether somebody is not asked for want of room ([`Self::there_are`] asks as many as there is
    /// room for).
    pub fn is_short(&self) -> bool {
        self.readings.iter().any(|own| own.is_short)
    }

    /// `key` reads nothing any more.
    pub fn leaves(&mut self, key: &R) -> Vec<Step<R>> {
        for own in &mut self.readings {
            own.readers.retain(|own| own.key != *key);
        }
        let gone = self.readings.extract_if(.., |own| own.readers.is_empty());
        let givers = gone.flat_map(|own| own.givers);
        givers.map(|own| Step::Close { addon: own.addon, view: own.view }).collect()
    }

    /// Other add-ons are on, or are called something else.
    pub fn there_are(&mut self, on: &[Package]) -> Vec<Step<R>> {
        let mut steps = Vec::new();
        for at in 0..self.readings.len() {
            if self.gather(at, on, &mut steps) {
                self.tell(at, &mut steps);
            }
        }
        in_order(steps)
    }

    /// What the add-on shows in `view` now; `None` for what is no value.
    pub fn gave(&mut self, view: ViewId, value: Option<Blob>) -> Vec<Step<R>> {
        let mut steps = Vec::new();
        let Some((at, giver)) = self.giver(|own| own.view == view) else { return steps };
        let is_large =
            value.as_ref().is_some_and(|own| own.0.len() > BYTES || elements(own) > ELEMENTS);
        giver.gives = match value {
            Some(value) if !is_large => Gives::Value(value),
            _ => Gives::Nothing,
        };
        if is_large {
            let addon = giver.addon.clone();
            let text = format!(
                "gives too much, and is left out: at most {ELEMENTS} elements and {} KB",
                BYTES >> 10
            );
            self.say(at, addon, &text, &mut steps);
        }
        self.tell(at, &mut steps);
        in_order(steps)
    }

    /// `addon` ended. What it gave goes with it; when it `is_back` it is asked again.
    pub fn ended(&mut self, addon: &str, is_back: bool) -> Vec<Step<R>> {
        let mut steps = Vec::new();
        for at in 0..self.readings.len() {
            let Some(own) = self.readings.get_mut(at) else { continue };
            let mut is_its = false;
            for own in own.givers.iter_mut().filter(|own| own.addon == addon) {
                own.gives = if is_back { Gives::OnItsWay } else { Gives::Nothing };
                is_its = true;
            }
            if is_its {
                self.tell(at, &mut steps);
            }
        }
        in_order(steps)
    }

    fn giver(&mut self, is_it: impl Fn(&Giver) -> bool) -> Option<(usize, &mut Giver)> {
        let mut all = self.readings.iter_mut().enumerate();
        all.find_map(|(at, own)| Some((at, own.givers.iter_mut().find(|own| is_it(own))?)))
    }

    /// What there is left of the views that may be open.
    fn room(&self, on: &[Package]) -> Budget {
        let mut room = Budget::new(VIEWS, VIEWS_OF_ONE, on.iter().map(|own| own.id.as_str()));
        for own in self.readings.iter().flat_map(|own| &own.givers) {
            // Those that are open stay so.
            let _over = room.take(&own.addon, Share::new(1, 0));
        }
        room
    }

    /// Who gives to the reading at `at` now; whether that is somebody else than before.
    fn gather(&mut self, at: usize, on: &[Package], steps: &mut Vec<Step<R>>) -> bool {
        let mut room = self.room(on);
        let Some(own) = self.readings.get_mut(at) else { return false };
        let mut before = std::mem::take(&mut own.givers);
        let was: Vec<_> = before.iter().map(|own| (own.view, own.called.clone())).collect();
        let (mut others, mut too_many) = (Vec::new(), Vec::new());
        for package in on {
            let mut all: Vec<_> = package.setup.contributions.iter().collect();
            all.sort_by_key(|own| own.order);
            for contribution in all {
                let Place::Point(point) = &contribution.place else { continue };
                if *point != own.point {
                    if point.title() == own.point.title() {
                        others.push((package.id.clone(), point.clone()));
                    }
                    continue;
                }
                let is_it = |own: &Giver| {
                    (&own.addon, &own.contribution) == (&package.id, &contribution.id)
                };
                let giver = before.iter().position(is_it).map(|at| before.remove(at));
                let (addon, called) = (package.id.clone(), package.name.clone());
                if let Some(giver) = giver {
                    own.givers.push(Giver { called, ..giver });
                    continue;
                }
                if room.take(&addon, Share::new(1, 0)).is_err() {
                    too_many.push(addon);
                    continue;
                }
                let (contribution, view) = (contribution.id.clone(), ViewId(FIRST));
                let mut giver = Giver { addon, contribution, called, view, gives: Gives::OnItsWay };
                steps.push(giver.asked(&mut self.views, &own.about));
                own.givers.push(giver);
            }
        }
        let is_other =
            !own.givers.iter().map(|own| (own.view, own.called.clone())).eq(was.iter().cloned());
        let gone = before.into_iter();
        steps.extend(gone.map(|own| Step::Close { addon: own.addon, view: own.view }));
        own.is_short = !too_many.is_empty();
        let (point, readers) = (own.point.clone(), own.readers.iter());
        let readers: BTreeSet<String> = readers.map(|own| own.addon.clone()).collect();
        for (addon, other) in others {
            let text = another(&other, &point);
            for author in readers.iter().chain([&addon]) {
                let text = format!("`{addon}` {text}");
                self.say(at, author.clone(), &text, steps);
            }
        }
        for addon in too_many {
            let text = format!(
                "is not asked for some of it: at most {} views of one add-on and {} of all are \
                 open for points",
                VIEWS_OF_ONE.count, VIEWS.count
            );
            self.say(at, addon, &text, steps);
        }
        is_other
    }

    /// Everybody who reads it hears what there is now.
    fn tell(&mut self, at: usize, steps: &mut Vec<Step<R>>) {
        let gifts = self.gifts(at, steps);
        let Some(own) = self.readings.get(at) else { return };
        let readers = own.readers.iter().map(|own| own.key.clone()).collect();
        steps.push(Step::Tell { readers, gifts });
    }

    /// What stands in the list at `at`, as far as there is room; what there is none for is not kept.
    fn gifts(&mut self, at: usize, steps: &mut Vec<Step<R>>) -> Vec<Gift> {
        let Some(own) = self.readings.get_mut(at) else { return Vec::new() };
        let whose = own.givers.iter().map(|own| own.addon.as_str());
        let mut room = Budget::new(LIST, LIST_OF_ONE, whose);
        let (mut gifts, mut late) = (Vec::new(), Vec::new());
        for giver in &mut own.givers {
            let Some(takes) = giver.takes() else { continue };
            let named = takes.and(Share::new(0, giver.called.len()));
            if let Err(over) = room.take(&giver.addon, named) {
                late.push((giver.addon.clone(), over));
                giver.gives = Gives::LeftOut(takes);
                continue;
            }
            if let Gives::LeftOut(_) = giver.gives {
                steps.push(Step::Close { addon: giver.addon.clone(), view: giver.view });
                steps.push(giver.asked(&mut self.views, &own.about));
            }
            let value = if let Gives::Value(own) = &giver.gives { Some(own.clone()) } else { None };
            gifts.push(Gift { addon: giver.called.clone(), value });
        }
        for (addon, over) in late {
            let (whose, most) = match over {
                Over::Own(most) => ("one add-on", most),
                Over::All(most) => ("all add-ons", most),
            };
            let text = format!(
                "is left out, for a list has at most {} elements and {} KB of {whose}",
                most.count,
                most.bytes >> 10
            );
            self.say(at, addon, &text, steps);
        }
        gifts
    }

    /// Says a line about the reading at `at` once.
    fn say(&mut self, at: usize, addon: String, text: &str, steps: &mut Vec<Step<R>>) {
        let Some(own) = self.readings.get(at) else { return };
        let text = format!("The point `{}`: {text}", own.point.name);
        if self.said.insert((addon.clone(), text.clone())) {
            steps.push(Step::Say { addon, text });
        }
    }
}

/// Nobody is asked before those who read know that they are: an answer never passes that word.
fn in_order<R>(mut steps: Vec<Step<R>>) -> Vec<Step<R>> {
    steps.sort_by_key(|own| matches!(own, Step::Ask { .. }));
    steps
}

/// How somebody who gives to `own` was built for something else.
fn another(own: &Point, read: &Point) -> String {
    if own.name == read.name {
        return "gives values of another type, and is left out: build both with the same crate that \
                declares the point"
            .to_owned();
    }
    format!("gives to `{}`, and is left out", own.name)
}

#[cfg(test)]
mod tests {
    use backspin_contract::encode;
    use backspin_contract::package::Setup;
    use backspin_contract::place::Contribution;

    use super::*;

    const MARKS: &str = "league.marks/1";

    /// The points under test.
    #[derive(Default)]
    struct Town {
        points: Points<u32>,
        on: Vec<Package>,
    }

    fn point(name: &str) -> Point {
        Point { name: name.to_owned(), shape: 1 }
    }

    /// An add-on that gives to these points.
    fn package(id: &str, gives: &[Point]) -> Package {
        let place = |at: usize, own: &Point| {
            Contribution::new(format!("{at}"), Place::Point(own.clone()), "")
        };
        let all = gives.iter().enumerate();
        let contributions = all.map(|(at, own)| place(at, own)).collect();
        let setup = Setup { contributions, ..Setup::default() };
        Package { id: id.to_owned(), name: id.to_uppercase(), setup, ..Package::default() }
    }

    fn list(count: usize) -> Blob {
        Blob(encode(&vec![7_u8; count]))
    }

    impl Town {
        fn with(names: &[&str]) -> Self {
            let on = names.iter().map(|own| package(own, &[point(MARKS)])).collect();
            Self { on, ..Self::default() }
        }

        fn reads(&mut self, reader: u32, about: u8) -> Vec<Step<u32>> {
            self.reads_for(reader, (MARKS, about), "").expect("it may read")
        }

        fn reads_for(
            &mut self,
            reader: u32,
            (name, about): (&str, u8),
            within: &str,
        ) -> Result<Vec<Step<u32>>, Fault> {
            let (about, within) = (Blob(vec![about]), within.to_owned());
            let asked = Asked { point: point(name), about, within };
            self.points.reads((reader, "league"), asked, &self.on)
        }

        fn there_are(&mut self, on: Vec<Package>) -> Vec<Step<u32>> {
            self.on = on;
            self.points.there_are(&self.on)
        }

        fn gave(&mut self, own: u64, value: Blob) -> Vec<Step<u32>> {
            self.points.gave(view(own), Some(value))
        }
    }

    /// The view that was asked for as the `own`th.
    const fn view(own: u64) -> ViewId {
        ViewId(FIRST + own)
    }

    /// Whom the add-ons are asked as, the first view as 1, and what each reader hears: a name alone
    /// while it is on its way, else with how many elements it gave.
    fn told(steps: &[Step<u32>]) -> (Vec<u64>, Vec<(u32, Vec<String>)>) {
        let asked = steps.iter().filter_map(|own| match own {
            Step::Ask { view, .. } => Some(view.0 - FIRST),
            _ => None,
        });
        let heard = steps.iter().filter_map(|own| match own {
            Step::Tell { readers, gifts } => {
                let gifts = gifts.iter().map(|own| match &own.value {
                    None => own.addon.clone(),
                    Some(value) => format!("{} {}", own.addon, elements(value)),
                });
                let gifts: Vec<String> = gifts.collect();
                Some(readers.iter().map(move |own| (*own, gifts.clone())))
            }
            _ => None,
        });
        (asked.collect(), heard.flatten().collect())
    }

    fn said(steps: &[Step<u32>]) -> Vec<(&str, &str)> {
        let own = steps.iter().filter_map(|own| match own {
            Step::Say { addon, text } => Some((addon.as_str(), text.as_str())),
            _ => None,
        });
        own.collect()
    }

    fn heard(steps: &[Step<u32>]) -> Vec<String> {
        told(steps).1.into_iter().next_back().map(|(_, own)| own).unwrap_or_default()
    }

    #[test]
    fn everybody_is_asked_once_and_who_answered_does_not_wait_for_the_others() {
        let mut town = Town::with(&["notes", "tips"]);
        let steps = town.reads(1, 7);
        assert_eq!(told(&steps), (vec![1, 2], vec![(1, vec!["NOTES".into(), "TIPS".into()])]));
        assert!(matches!(steps[0], Step::Tell { .. }), "the word goes before the questions");

        assert_eq!(heard(&town.gave(2, list(3))), ["NOTES", "TIPS 3"]);
        let steps = town.reads(2, 7);
        assert_eq!(told(&steps), (vec![], vec![(2, vec!["NOTES".into(), "TIPS 3".into()])]));
        let both = told(&town.gave(1, list(1))).1;
        let all = vec!["NOTES 1".to_owned(), "TIPS 3".to_owned()];
        assert_eq!(both, [(1, all.clone()), (2, all)]);
    }

    #[test]
    fn it_ends_with_the_last_that_reads_it_and_a_late_answer_reaches_nobody() {
        let mut town = Town::with(&["notes"]);
        town.reads(1, 7);
        town.reads(2, 7);
        assert_eq!(town.points.leaves(&1), []);
        let close = Step::Close { addon: "notes".to_owned(), view: view(1) };
        assert_eq!(town.points.leaves(&2), [close]);
        assert!(town.points.is_idle());

        // The reader is about another match now, and the answer for the one before comes.
        assert_eq!(told(&town.reads(3, 8)), (vec![2], vec![(3, vec!["NOTES".into()])]));
        assert_eq!(town.gave(1, list(1)), []);
        assert_eq!(heard(&town.gave(2, list(2))), ["NOTES 2"]);
    }

    #[test]
    fn who_comes_and_goes_does_so_in_every_list_and_nobody_else_is_asked_again() {
        let mut town = Town::with(&["tips"]);
        town.reads(1, 7);
        town.gave(1, list(3));
        let both = vec![package("notes", &[point(MARKS)]), package("tips", &[point(MARKS)])];
        let steps = town.there_are(both.clone());
        assert_eq!(told(&steps), (vec![2], vec![(1, vec!["NOTES".into(), "TIPS 3".into()])]));
        assert_eq!(town.there_are(both), [], "nothing is different");

        let steps = town.there_are(vec![package("notes", &[point(MARKS)])]);
        assert_eq!(heard(&steps), ["NOTES"]);
        assert!(steps.contains(&Step::Close { addon: "tips".to_owned(), view: view(1) }));
    }

    #[test]
    fn what_one_that_stopped_gave_goes_with_it_until_it_answers_again() {
        let mut town = Town::with(&["notes", "tips"]);
        town.reads(1, 7);
        town.gave(1, list(1));
        town.gave(2, list(3));
        assert_eq!(heard(&town.points.ended("tips", false)), ["NOTES 1"]);
        assert_eq!(heard(&town.points.ended("tips", true)), ["NOTES 1", "TIPS"]);
        assert_eq!(heard(&town.gave(2, list(4))), ["NOTES 1", "TIPS 4"]);
    }

    #[test]
    fn who_was_built_for_something_else_is_left_out_and_both_authors_read_it_once() {
        let mut town = Town::with(&["notes"]);
        town.on.push(package("old", &[point("league.marks/2")]));
        town.on.push(package("other", &[Point { name: MARKS.to_owned(), shape: 9 }]));
        let steps = town.reads(1, 7);
        assert_eq!(heard(&steps), ["NOTES"]);
        let said = said(&steps);
        let who: Vec<&str> = said.iter().map(|(addon, _)| *addon).collect();
        assert_eq!(who, ["league", "old", "league", "other"]);
        assert!(said[0].1.contains("`old` gives to `league.marks/2`"), "{said:?}");
        assert!(said[2].1.contains("another type"), "{said:?}");
        assert_eq!(self::said(&town.reads(2, 8)), []);
    }

    #[test]
    fn one_that_gives_too_much_and_those_beyond_what_all_may_give_are_left_out() {
        let names = ["a", "b", "c", "d", "e", "f"];
        let mut town = Town::with(&names);
        town.reads(1, 7);
        let steps = town.gave(1, list(ELEMENTS + 1));
        assert_eq!(heard(&steps), ["B", "C", "D", "E", "F"]);
        assert_eq!(said(&steps)[0].0, "a");
        assert_eq!(heard(&town.gave(1, Blob(vec![0; BYTES + 1])))[0], "B");

        for view in 1..=4 {
            town.gave(view, list(ELEMENTS));
        }
        let steps = town.gave(5, list(ELEMENTS));
        assert_eq!(heard(&steps), ["A 2000", "B 2000", "C 2000", "D 2000", "F"]);
        assert_eq!(said(&steps)[0].0, "e", "the others have a part of their own");
        assert_eq!(heard(&town.gave(6, list(800))).last().map(String::as_str), Some("F 800"));

        // Once there is room the one that was left out is asked once more, for nobody kept it.
        let steps = town.gave(2, list(1));
        assert_eq!(told(&steps).0, [7]);
        assert_eq!(heard(&steps), ["A 2000", "B 1", "C 2000", "D 2000", "E", "F 800"]);
        assert!(steps.contains(&Step::Close { addon: "e".to_owned(), view: view(5) }));
        assert_eq!(heard(&town.gave(7, list(ELEMENTS)))[4], "E 2000");
    }

    /// Regression: the bounds were those of a registration, so one add-on with five of them filled the
    /// list, and one that was refused took the room of those behind it all the same.
    #[test]
    fn an_add_on_has_one_part_however_often_it_gives() {
        let mut town = Town::with(&["zoo"]);
        town.on.insert(0, package("a", &[point(MARKS), point(MARKS), point(MARKS)]));
        town.reads(1, 7);
        town.gave(1, list(1_500));
        let steps = town.gave(2, list(1_000));
        assert_eq!(heard(&steps), ["A 1500", "A", "ZOO"]);
        assert_eq!(said(&steps).len(), 1, "{steps:?}");
        assert!(said(&steps)[0].1.contains("2000 elements"), "{steps:?}");
        assert_eq!(heard(&town.gave(3, list(499))), ["A 1500", "A 499", "ZOO"]);
        assert_eq!(heard(&town.gave(4, list(ELEMENTS)))[2], "ZOO 2000");
    }

    /// Regression: each subject somebody read had a view for each registration, without an end.
    #[test]
    fn an_add_on_is_asked_for_so_many_things_at_once_and_for_the_rest_when_there_is_room() {
        let own = vec![point(MARKS); 100];
        let mut town =
            Town { on: vec![package("a", &own), package("b", &[point(MARKS)])], ..Town::default() };
        let asked = |steps: &[Step<u32>], whose: &str| {
            let is_it = |own: &&Step<u32>| matches!(own, Step::Ask { addon, .. } if addon == whose);
            steps.iter().filter(is_it).count()
        };
        let steps: Vec<_> = (0..4).map(|about| town.reads(about.into(), about)).collect();
        assert_eq!(steps.iter().map(|own| asked(own, "a")).collect::<Vec<_>>(), [100, 100, 56, 0]);
        assert_eq!(steps.iter().map(|own| asked(own, "b")).collect::<Vec<_>>(), [1; 4]);
        assert_eq!(said(&steps[2])[0].0, "a");
        assert!(town.points.is_short());

        assert_eq!(town.points.leaves(&0).len(), 101);
        let steps = town.there_are(town.on.clone());
        assert_eq!((asked(&steps, "a"), asked(&steps, "b")), (100, 0));
        assert_eq!(told(&steps).1.iter().map(|(own, _)| *own).collect::<Vec<_>>(), [2, 3]);
        town.points.leaves(&1);
        town.there_are(town.on.clone());
        assert!(!town.points.is_short());
    }

    #[test]
    fn a_circle_is_refused_where_it_closes_however_long_it_is() {
        let (gold, items) = ("league.gold/1", "league.items/1");
        let mut town = Town::default();
        // A page reads the marks; who gives them reads the gold, and who gives that the items.
        town.reads(1, 7);
        town.reads_for(2, (gold, 7), MARKS).expect("gold for marks");
        town.reads_for(3, (items, 7), gold).expect("items for gold");
        let refused = town.reads_for(4, (MARKS, 7), items).expect_err("marks for items");
        assert_eq!(refused.kind, FaultKind::NotAllowed);
        assert!(refused.text.contains(MARKS) && refused.text.contains(items), "{refused}");
        assert!(town.reads_for(5, (MARKS, 7), MARKS).is_err(), "nor for itself");
        assert!(town.reads_for(6, (items, 7), MARKS).is_ok(), "two ways to one are none");

        // The circle is open again once nobody reads the items for any of it.
        town.points.leaves(&3);
        town.points.leaves(&6);
        assert!(town.reads_for(7, (MARKS, 8), items).is_ok());
    }

    #[test]
    fn an_add_on_reads_only_so_many_at_once() {
        let mut town = Town::with(&["notes"]);
        for reader in 0..OPEN {
            town.reads(u32::try_from(reader).unwrap_or_default(), 7);
        }
        let refused = town.reads_for(1000, (MARKS, 7), "").expect_err("it is one too many");
        assert_eq!(refused.kind, FaultKind::Busy);
        town.points.leaves(&0);
        town.reads(1000, 7);
    }
}
