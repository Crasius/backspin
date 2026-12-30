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
//! - **What is too much is left out**, with a line for its author: an answer over the bounds of one,
//!   and those behind the place where all together are over theirs.

use std::collections::BTreeSet;

use backspin_contract::Blob;
use backspin_contract::message::ViewId;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::package::Package;
use backspin_contract::place::Place;
use backspin_contract::point::{
    ALL_BYTES, ALL_ELEMENTS, BYTES, ELEMENTS, Gift, OPEN, Point, elements,
};

/// What is to be done.
#[derive(Debug, PartialEq)]
pub enum Step<R> {
    /// The add-on is asked what it gives, as the view `view`.
    Ask { addon: String, contribution: String, view: ViewId, about: Blob },
    /// Nobody wants to know it any more.
    Close { addon: String, view: ViewId },
    /// This one hears what there is now.
    Tell { reader: R, gifts: Vec<Gift> },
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
    /// The lines that were said already.
    said: BTreeSet<(String, String)>,
}

struct Reading<R> {
    point: Point,
    about: Blob,
    readers: Vec<Reader<R>>,
    givers: Vec<Giver>,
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
    /// It stopped, or what it gave is too much.
    Nothing,
}

impl<R> Default for Points<R> {
    fn default() -> Self {
        Self { readings: Vec::new(), said: BTreeSet::new() }
    }
}

impl<R: Clone + PartialEq> Points<R> {
    /// `addon` reads something, by the name `key`. `on` are the add-ons that are on, in the user's
    /// order; `next` gives a view a number.
    pub fn reads(
        &mut self,
        (key, addon): (R, &str),
        asked: Asked,
        on: &[Package],
        next: &mut dyn FnMut() -> ViewId,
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
            let givers = Vec::new();
            self.readings.push(Reading { point, about, readers: Vec::new(), givers });
            self.readings.len() - 1
        });
        let Some(own) = self.readings.get_mut(at) else { return Ok(steps) };
        let is_new = own.readers.is_empty();
        own.readers.push(Reader { key: key.clone(), addon: addon.to_owned(), within });
        if is_new {
            self.gather(at, on, next, &mut steps);
        }
        let gifts = self.gifts(at, &mut steps);
        steps.push(Step::Tell { reader: key, gifts });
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
    pub fn there_are(&mut self, on: &[Package], next: &mut dyn FnMut() -> ViewId) -> Vec<Step<R>> {
        let mut steps = Vec::new();
        for at in 0..self.readings.len() {
            if self.gather(at, on, next, &mut steps) {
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
        steps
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
        steps
    }

    fn giver(&mut self, is_it: impl Fn(&Giver) -> bool) -> Option<(usize, &mut Giver)> {
        let mut all = self.readings.iter_mut().enumerate();
        all.find_map(|(at, own)| Some((at, own.givers.iter_mut().find(|own| is_it(own))?)))
    }

    /// Who gives to the reading at `at` now; whether that is somebody else than before.
    fn gather(
        &mut self,
        at: usize,
        on: &[Package],
        next: &mut dyn FnMut() -> ViewId,
        steps: &mut Vec<Step<R>>,
    ) -> bool {
        let Some(own) = self.readings.get_mut(at) else { return false };
        let mut before = std::mem::take(&mut own.givers);
        let was: Vec<_> = before.iter().map(|own| (own.view, own.called.clone())).collect();
        let mut others = Vec::new();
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
                let giver = giver.unwrap_or_else(|| {
                    let (addon, id) = (package.id.clone(), contribution.id.clone());
                    let view = next();
                    steps.push(Step::Ask {
                        addon: addon.clone(),
                        contribution: id.clone(),
                        view,
                        about: own.about.clone(),
                    });
                    let called = String::new();
                    Giver { addon, contribution: id, called, view, gives: Gives::OnItsWay }
                });
                own.givers.push(Giver { called: package.name.clone(), ..giver });
            }
        }
        let is_other =
            !own.givers.iter().map(|own| (own.view, own.called.clone())).eq(was.iter().cloned());
        let gone = before.into_iter();
        steps.extend(gone.map(|own| Step::Close { addon: own.addon, view: own.view }));
        let (point, readers) = (own.point.clone(), own.readers.iter());
        let readers: BTreeSet<String> = readers.map(|own| own.addon.clone()).collect();
        for (addon, other) in others {
            let text = another(&other, &point);
            for author in readers.iter().chain([&addon]) {
                let text = format!("`{addon}` {text}");
                self.say(at, author.clone(), &text, steps);
            }
        }
        is_other
    }

    /// Everybody who reads it hears what there is now.
    fn tell(&mut self, at: usize, steps: &mut Vec<Step<R>>) {
        let gifts = self.gifts(at, steps);
        let Some(own) = self.readings.get(at) else { return };
        let each = own.readers.iter();
        steps.extend(each.map(|own| Step::Tell { reader: own.key.clone(), gifts: gifts.clone() }));
    }

    fn gifts(&mut self, at: usize, steps: &mut Vec<Step<R>>) -> Vec<Gift> {
        let Some(own) = self.readings.get(at) else { return Vec::new() };
        let (mut bytes, mut count) = (0, 0);
        let (mut gifts, mut late) = (Vec::new(), Vec::new());
        for giver in &own.givers {
            let value = match &giver.gives {
                Gives::Nothing => continue,
                Gives::OnItsWay => None,
                Gives::Value(value) => Some(value.clone()),
            };
            bytes += value.as_ref().map_or(0, |own| own.0.len());
            count += value.as_ref().map_or(0, elements);
            if bytes > ALL_BYTES || count > ALL_ELEMENTS {
                late.push(giver.addon.clone());
                continue;
            }
            gifts.push(Gift { addon: giver.called.clone(), value });
        }
        for addon in late {
            let text = format!(
                "is left out, for those before it gave {ALL_ELEMENTS} elements or {} KB already",
                ALL_BYTES >> 10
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

    /// The points under test, which count the views they ask for.
    #[derive(Default)]
    struct Town {
        points: Points<u32>,
        views: u64,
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
            let views = &mut self.views;
            self.points.reads((reader, "league"), asked, &self.on, &mut || {
                *views += 1;
                ViewId(*views)
            })
        }

        fn there_are(&mut self, on: Vec<Package>) -> Vec<Step<u32>> {
            let views = &mut self.views;
            self.on = on;
            self.points.there_are(&self.on, &mut || {
                *views += 1;
                ViewId(*views)
            })
        }

        fn gave(&mut self, view: u64, value: Blob) -> Vec<Step<u32>> {
            self.points.gave(ViewId(view), Some(value))
        }
    }

    /// Whom the add-ons are asked as, and what each reader hears: a name alone while it is on its
    /// way, else with how many elements it gave.
    fn told(steps: &[Step<u32>]) -> (Vec<u64>, Vec<(u32, Vec<String>)>) {
        let asked = steps.iter().filter_map(|own| match own {
            Step::Ask { view, .. } => Some(view.0),
            _ => None,
        });
        let heard = steps.iter().filter_map(|own| match own {
            Step::Tell { reader, gifts } => {
                let gifts = gifts.iter().map(|own| match &own.value {
                    None => own.addon.clone(),
                    Some(value) => format!("{} {}", own.addon, elements(value)),
                });
                Some((*reader, gifts.collect()))
            }
            _ => None,
        });
        (asked.collect(), heard.collect())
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
        let close = Step::Close { addon: "notes".to_owned(), view: ViewId(1) };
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
        assert!(steps.contains(&Step::Close { addon: "tips".to_owned(), view: ViewId(1) }));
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

        for view in 1..=5 {
            town.gave(view, list(ELEMENTS));
        }
        let steps = town.gave(6, list(1));
        assert_eq!(heard(&steps).len(), 5, "the five before it gave all there may be");
        assert_eq!(said(&steps)[0].0, "f");
        assert_eq!(heard(&town.gave(2, list(1))).last().map(String::as_str), Some("F 1"));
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
