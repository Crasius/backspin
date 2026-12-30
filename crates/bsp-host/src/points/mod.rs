//! The points add-ons read, and who gives to each (`backspin_contract::point`). It is told what
//! happens and says what is to be done ([`Step`]); the core does it.
//!
//! - **One question for all who read the same.** Each that gives is asked once for a point and what
//!   that is about, as a view of its own, however many read it. Its answer belongs to that view, so
//!   one for something else never gets here.
//! - **Everybody is told all of it**, whenever something comes, changes or goes.
//! - **A circle is never closed** ([`chain`]). Whoever reads a point to give to another one says so,
//!   and what about; a reading that would lead back to where it began is refused. Else each answer
//!   would have the other one made anew, for ever. The same point about something else is another
//!   one, as a clip that lies in a clip, so a chain also has an end.
//! - **What is too much is left out**, with a line for its author, and is not kept: an answer over the
//!   bounds of one, and what is over what its add-on or all of them may have in one list. Each
//!   add-on has a part there that nobody else gets, whether it has answered or not ([`Budget`]). Who
//!   was left out is asked again once there is room.
//! - **Nobody is asked without end.** An add-on that gives to many points or often to one is asked
//!   for so many of them at once and no more ([`VIEWS`]).
//! - **Who is another one from now on, or gone, gives nothing any more** ([`Points::gone`]): the next
//!   package of an add-on is asked anew, by its own setup, and never hears what the one before it
//!   was asked.

mod chain;

use std::collections::{BTreeSet, VecDeque};

use backspin_contract::Blob;
use backspin_contract::limits::budget::{Budget, Over, Share};
use backspin_contract::message::ViewId;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::package::Package;
use backspin_contract::place::Place;
use backspin_contract::point::{
    ALL_BYTES, ALL_ELEMENTS, BYTES, ELEMENTS, Gift, OPEN, Point, Within, elements,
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
/// The lines for authors that are not said a second time (our own bound); what is older is.
const SAID: usize = 256;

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
    /// What it reads this one for, when it gives that to another point.
    pub within: Option<Within>,
}

/// Every reading there is; `R` names whoever reads.
pub struct Points<R> {
    readings: Vec<Reading<R>>,
    /// How many views were asked for.
    views: u64,
    /// The lines that were said last ([`SAID`]).
    said: VecDeque<(String, String)>,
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
    within: Option<Within>,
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
        Self { readings: Vec::new(), views: 0, said: VecDeque::new() }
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
        let problem = point.problem().or_else(|| {
            let within = within.as_ref()?;
            self.closes((&point.name, &about.0), (&within.point, &within.about.0))
        });
        if let Some(text) = problem {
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

    /// `addon` ended and is started again. What it gave went with it; its views are open still, and
    /// the next start hears of them.
    pub fn starts_again(&mut self, addon: &str) -> Vec<Step<R>> {
        let mut steps = Vec::new();
        for at in 0..self.readings.len() {
            let Some(own) = self.readings.get_mut(at) else { continue };
            let mut is_its = false;
            for own in own.givers.iter_mut().filter(|own| own.addon == addon) {
                own.gives = Gives::OnItsWay;
                is_its = true;
            }
            if is_its {
                self.tell(at, &mut steps);
            }
        }
        steps
    }

    /// `addon` is off, does not run any more or is another package from now on: all it was asked for
    /// is over. Whether it gives something again says [`Self::there_are`].
    pub fn gone(&mut self, addon: &str) -> Vec<Step<R>> {
        let mut steps = Vec::new();
        for at in 0..self.readings.len() {
            let Some(own) = self.readings.get_mut(at) else { continue };
            let gone = own.givers.extract_if(.., |own| own.addon == addon);
            let count = steps.len();
            steps.extend(gone.map(|own| Step::Close { addon: own.addon, view: own.view }));
            if steps.len() > count {
                self.tell(at, &mut steps);
            }
        }
        steps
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
        let line = (addon, text);
        if self.said.contains(&line) {
            return;
        }
        if self.said.len() == SAID {
            self.said.pop_front();
        }
        self.said.push_back(line.clone());
        let (addon, text) = line;
        steps.push(Step::Say { addon, text });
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
mod tests;
