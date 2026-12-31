//! What an add-on that is on lacks of the others it needs: one answer for the host, the app and the
//! recorder ([`resting`]).
//!
//! - **An add-on says which others it needs** (`Setup::needs_addons`), each from a version on
//!   (`Other::fits`), and which interfaces (`Setup::needs`), whoever provides them. While one of
//!   them does not work, the add-on **rests**: the user's switch stays on, what it saved stays, and
//!   nothing of it starts or counts until the lack is gone.
//! - **Why** it rests is what the last one in the chain lacks: that is what the user can do something
//!   about.
//! - **A circle** rests as a whole. Which of them came first is no reason to let that one work.
//! - **What a switch or a new version would do** ([`along`], [`stopped_by`],
//!   [`stopped_by_version`]) is the same look at packages that stand the other way.

use std::collections::{BTreeMap, BTreeSet};

use backspin_contract::link::NewVersion;
use backspin_contract::package::{Fit, Lack, Other, Package, Rests};
use bsp_i18n::t;

use super::{Choices, Found};

/// The interfaces that are Backspin's own: only an add-on of ours provides one.
const OUR_INTERFACES: &str = "backspin.";

/// An add-on as it stands on this PC.
#[derive(Clone, Copy, Debug)]
pub struct Stands<'a> {
    pub package: &'a Package,
    /// Whether it can be used here at all ([`Found::problem`]).
    pub is_usable: bool,
    /// The user's switch.
    pub is_on: bool,
    pub is_ours: bool,
}

impl<'a> Stands<'a> {
    pub fn of(found: &'a Found, choices: &Choices) -> Self {
        Self {
            package: &found.package,
            is_usable: found.problem.is_none(),
            is_on: choices.is_on(found),
            is_ours: found.is_ours,
        }
    }

    fn id(&self) -> &'a str {
        &self.package.id
    }

    /// Whether it answers `interface` when it works.
    fn provides(&self, interface: &str) -> bool {
        self.is_usable
            && self.package.setup.provides.iter().any(|own| own == interface)
            && may_provide(self.is_ours, interface)
    }
}

/// Whether an add-on, one of ours or a stranger's, counts as a provider of `interface`.
pub fn may_provide(is_ours: bool, interface: &str) -> bool {
    is_ours || !interface.starts_with(OUR_INTERFACES)
}

/// Those that are on and rest, by their ids (module doc).
pub fn resting(all: &[Stands<'_>]) -> BTreeMap<String, Rests> {
    let look = Look::of(all);
    let resting = all.iter().filter(|own| own.is_on && own.is_usable && !look.works(own.id()));
    resting.filter_map(|own| Some((own.id().to_owned(), look.why(own)?))).collect()
}

/// The add-ons that have to be on too for `id` to work, each as the lack it mends and in the order
/// they are found, and what is in its way then that no switch mends.
pub fn along(all: &[Stands<'_>], id: &str) -> (Vec<Rests>, Option<Rests>) {
    let (mut all, mut along) = (all.to_vec(), Vec::new());
    let mut next = id.to_owned();
    // Each round switches one more on.
    loop {
        for own in all.iter_mut().filter(|own| own.id() == next) {
            own.is_on = true;
        }
        let Some(rests) = resting(&all).remove(id) else { return (along, None) };
        let Some(mended_by) = rests.lack.mended_by() else { return (along, Some(rests)) };
        mended_by.clone_into(&mut next);
        along.push(rests);
    }
}

/// Those that work now and rest once `id` is off or gone.
pub fn stopped_by<'a>(all: &[Stands<'a>], id: &str) -> Vec<&'a Package> {
    let mut then = all.to_vec();
    for own in then.iter_mut().filter(|own| own.id() == id) {
        own.is_on = false;
    }
    stopped(all, &then, id)
}

/// Those that work now and rest once `new` is in the place of the version before it.
pub fn stopped_by_version<'a>(all: &[Stands<'a>], new: &NewVersion) -> Vec<&'a Package> {
    let Some(here) = all.iter().find(|own| own.id() == new.addon) else { return Vec::new() };
    let mut package = here.package.clone();
    package.version.clone_from(&new.version);
    package.setup.needs_addons.clone_from(&new.needs);
    let updated = Stands { package: &package, ..*here };
    let then = all.iter().map(|own| if own.id() == new.addon { updated } else { *own });
    stopped(all, &then.collect::<Vec<_>>(), &new.addon)
}

/// Those of `all` that work and no more `then`, but for `id` itself.
fn stopped<'a>(all: &[Stands<'a>], then: &[Stands<'_>], id: &str) -> Vec<&'a Package> {
    let (now, then) = (Look::of(all), Look::of(then));
    let stops = all.iter().filter(|own| now.works(own.id()) && !then.works(own.id()));
    stops.filter(|own| own.id() != id).map(|own| own.package).collect()
}

/// Which of all work.
struct Look<'l, 'a> {
    all: &'l [Stands<'a>],
    works: BTreeSet<&'a str>,
}

/// The first thing an add-on lacks.
enum First<'a> {
    Lack(Lack),
    /// This one is there and on, and rests itself.
    Rests(&'a str, Other),
}

impl<'l, 'a> Look<'l, 'a> {
    /// Nobody works at first, and each that lacks nothing any more does: so a circle never begins.
    fn of(all: &'l [Stands<'a>]) -> Self {
        let mut look = Self { all, works: BTreeSet::new() };
        loop {
            let waits = |own: &&Stands<'_>| own.is_usable && own.is_on && !look.works(own.id());
            let begins = all.iter().filter(waits).filter(|own| look.lacks(own).is_none());
            let begins: Vec<&str> = begins.map(Stands::id).collect();
            if begins.is_empty() {
                return look;
            }
            look.works.extend(begins);
        }
    }

    fn works(&self, id: &str) -> bool {
        self.works.contains(id)
    }

    fn one(&self, id: &str) -> Option<&Stands<'a>> {
        self.all.iter().find(|own| own.id() == id)
    }

    fn lacks(&self, own: &Stands<'a>) -> Option<First<'a>> {
        let setup = &own.package.setup;
        let lacks = setup.needs_addons.iter().find_map(|other| self.lacks_one(other));
        lacks.or_else(|| {
            let mut interfaces = setup.needs.iter().filter(|needs| !own.provides(needs));
            interfaces.find_map(|interface| self.lacks_any(interface))
        })
    }

    fn lacks_one(&self, other: &Other) -> Option<First<'a>> {
        let Some(there) = self.one(&other.addon).filter(|own| own.is_usable) else {
            return Some(First::Lack(Lack::Missing(other.clone())));
        };
        let Package { name, version, .. } = there.package;
        // By the name it has here.
        let named = || Other { name: name.clone(), ..other.clone() };
        match other.fits(version) {
            Fit::Old => Some(First::Lack(Lack::Old(named(), version.clone()))),
            Fit::New => Some(First::Lack(Lack::New(named(), version.clone()))),
            Fit::Yes if self.works(there.id()) => None,
            Fit::Yes if there.is_on => Some(First::Rests(there.id(), named())),
            Fit::Yes => Some(First::Lack(Lack::Off(named()))),
        }
    }

    fn lacks_any(&self, interface: &str) -> Option<First<'a>> {
        let mut here: Vec<_> = self.all.iter().filter(|own| own.provides(interface)).collect();
        if here.iter().any(|own| self.works(own.id())) {
            return None;
        }
        here.sort_by_key(|own| !own.is_ours);
        if let Some(own) = here.iter().find(|own| own.is_on) {
            let Package { id, name, .. } = own.package;
            let other = Other { addon: id.clone(), name: name.clone(), ..Other::default() };
            return Some(First::Rests(own.id(), other));
        }
        let by = here.iter().map(|own| own.id().to_owned()).collect();
        Some(First::Lack(Lack::Unprovided { interface: interface.to_owned(), by }))
    }

    /// Why the add-on `own`, which does not work, rests: along the first lack of each to the last.
    fn why(&self, own: &Stands<'a>) -> Option<Rests> {
        let (mut own, mut passed) = (*own, BTreeSet::from([own.id()]));
        loop {
            let lack = match self.lacks(&own)? {
                First::Lack(lack) => lack,
                First::Rests(id, other) if !passed.insert(id) => Lack::Circle(other),
                First::Rests(id, _) => {
                    own = *self.one(id)?;
                    continue;
                }
            };
            let Package { id, name, .. } = own.package;
            return Some(Rests { addon: id.clone(), name: name.clone(), lack });
        }
    }
}

/// `rests` as the user reads it at the add-on `id`, as [`lack`].
pub fn line(id: &str, rests: &Rests, name: impl Fn(&str) -> Option<String>) -> String {
    match rests.lack {
        Lack::Newer => t!("package.newer").to_owned(),
        _ => t!("rests.line", lack = lack(id, rests, name)),
    }
}

/// What the add-on `id` lacks, as it goes on after a colon: "League of Legends is off". It begins with
/// what the user can do something about, since a row has room for little more. `name` knows the
/// add-ons of this PC by their ids, as they are called in the user's language.
pub fn lack(id: &str, rests: &Rests, name: impl Fn(&str) -> Option<String>) -> String {
    let is_itself = rests.addon == id;
    let own = name(&rests.addon).unwrap_or_else(|| rests.name.clone());
    let own = own.as_str();
    let called = |other: &Other| name(&other.addon).unwrap_or_else(|| other.name().to_owned());
    match &rests.lack {
        Lack::Missing(other) => t!("rests.missing", is_itself, own, other = called(other)),
        Lack::Off(other) => t!("rests.off", is_itself, own, other = called(other)),
        Lack::Old(other, has) => {
            let (from, has) = (other.from.as_str(), has.as_str());
            t!("rests.old", is_itself, own, other = called(other), from, has)
        }
        Lack::New(other, has) => {
            let (from, has) = (other.from.as_str(), has.as_str());
            t!("rests.new", is_itself, own, other = called(other), from, has)
        }
        Lack::Circle(other) => t!("rests.circle", is_itself, own, other = called(other)),
        Lack::Unprovided { interface, by } => match by.first() {
            Some(first) => {
                let other = name(first).unwrap_or_else(|| first.clone());
                t!("rests.off", is_itself, own, other)
            }
            None => t!("rests.nobody", is_itself, own, interface = interface.as_str()),
        },
        Lack::Newer => t!("package.newer").to_owned(),
    }
}

#[cfg(test)]
#[path = "needs_tests.rs"]
mod tests;
