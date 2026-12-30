//! Who stands in an area of the app or in a region of an add-on, and whose way of showing it the
//! user picked.
//!
//! - **One replacement for each area** ([`Pick`]). Switching an add-on on picks it for the areas
//!   nobody has, as they are at that moment; whoever comes later waits, and an update takes nothing.
//!   One for a single game stands before one for all.
//! - **An area that becomes free goes to the next one that waits for it**, in the user's order of the
//!   add-ons: its holder was switched off, left or has nothing for it any more. The app's own stands
//!   there only where nobody waits. An area does not change hands while its holder is on, and the one
//!   before it that comes back waits like any other.
//! - **A pick is for exactly what the user saw**: the area, the game, the add-on and the
//!   contribution. When an update makes something else of the contribution, the pick is not in force,
//!   and once the host's own list says so it goes.
//! - **An area nobody stands in costs one look** into a map ([`Places::here`]), and one into which
//!   areas lie in it ([`Places::taken`]), however many add-ons stand elsewhere.
//! - **What an add-on has not answered yet** stands as it was about the subject before, in the same
//!   place, for [`STANDS`] and without taking input: a user who steps through clips sees one layout.
//!   After that, and at once when the add-on stopped, the area is as it was without it
//!   ([`Places::stands_now`]). What a run of an add-on showed ends with that run.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use backspin_contract::area;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Place, Stands};
use backspin_contract::view::Kind;
use bsp_view::Id;
use serde::{Deserialize, Serialize};

use super::open::Key;
use super::shows::is_stopped;
use super::{Added, Places};
use crate::areas::{Composition, Level, is_for};
use crate::limits::Size;

/// How long the view about the clip before stands while the add-on has not answered, in seconds.
pub(crate) const STANDS: f64 = 0.25;

/// The replacement the user picked for an area; the app keeps it ([`Places::set_picks`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pick {
    /// `backspin/player`
    pub area: String,
    /// The game whose clips it is for; without one it is for all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    pub addon: String,
    /// The id of the contribution.
    pub contribution: String,
}

impl Pick {
    /// The one that picks `added`, where it replaces something.
    pub fn of(added: &Added) -> Option<Self> {
        let own = &added.contribution;
        let Place::Region(area) = &own.place else { return None };
        (own.stands == Stands::Instead).then(|| Self {
            area: area.clone(),
            game: own.game.clone(),
            addon: added.addon.clone(),
            contribution: own.id.clone(),
        })
    }

    /// Whether it picks `added`, as that is now.
    fn is_of(&self, added: &Added) -> bool {
        let own = &added.contribution;
        let is_there = matches!(&own.place, Place::Region(area) if *area == self.area);
        is_there
            && own.stands == Stands::Instead
            && own.game == self.game
            && (&*self.addon, &*self.contribution) == (&*added.addon, &*own.id)
    }

    /// Whether `other` cannot have its area while this one holds: it is for that game or for all.
    fn is_before(&self, other: &Self) -> bool {
        self.area == other.area && (self.game.is_none() || self.game == other.game)
    }
}

/// Everybody in one region, for all games.
#[derive(Debug, Default)]
pub struct Here {
    pub(crate) beside: Vec<Rc<Added>>,
    /// The innermost first.
    pub(crate) around: Vec<Rc<Added>>,
    /// Only those the user picked.
    pub(crate) instead: Vec<Rc<Added>>,
}

impl Here {
    fn each(&self) -> impl Iterator<Item = &Rc<Added>> {
        self.beside.iter().chain(&self.around).chain(&self.instead)
    }
}

/// Regions somebody stands in, by their names.
pub(super) type Within = Rc<Vec<(String, Rc<Here>)>>;

/// Whoever stands in an area and in those that lie in it, whatever game that is for.
#[derive(Clone, Debug, Default)]
pub struct Taken(Option<Within>);

impl Taken {
    /// Whether nobody stands in any of them, for whatever game.
    pub const fn is_free(&self) -> bool {
        self.0.is_none()
    }

    /// Whether somebody stands in any of them for `game`.
    pub fn is_any(&self, game: Option<&str>) -> bool {
        let mut all = self.0.iter().flat_map(|own| own.iter());
        all.any(|(_, here)| here.each().any(|added| is_for(added, game)))
    }

    /// Whether somebody stands in `area` for `game`.
    pub fn has(&self, area: &str, game: Option<&str>) -> bool {
        let own = self.0.iter().flat_map(|own| own.iter()).find(|(name, _)| name == area);
        own.is_some_and(|(_, here)| here.each().any(|added| is_for(added, game)))
    }
}

/// Where a contribution stands: an area or a region in one view, whichever clip or match that is
/// about at the moment.
pub(crate) struct Standing<'a> {
    pub id: Id,
    /// The outermost area of the app it lies in.
    pub root: Option<&'a str>,
    pub about: &'a About,
    pub now: f64,
}

/// What a contribution shows in an area in this frame.
pub(crate) struct Seen {
    pub content: Rc<Content>,
    /// What it is about: the clip before, while it rests.
    pub about: About,
    pub size: Size,
    /// Since when it takes no input: the add-on has not answered about this one yet.
    pub since: Option<f64>,
}

/// What a contribution showed in the last frame at one place.
pub(super) struct Last {
    addon: String,
    about: About,
    content: Rc<Content>,
    size: Size,
    /// Since when it stands without an answer.
    since: Option<f64>,
    frame: u64,
}

#[expect(clippy::multiple_inherent_impl, reason = "the areas are a topic of their own")]
impl Places {
    /// Puts everybody into their regions, after anything about them changed.
    pub(super) fn settle_areas(&self) {
        let (picks, hidden) = (self.picks.borrow(), self.hidden.borrow());
        let mut all: HashMap<String, Here> = HashMap::new();
        for added in self.added.borrow().iter() {
            let own = &added.contribution;
            let Place::Region(name) = &own.place else { continue };
            if hidden.contains(&format!("{}/{}", added.addon, own.id)) {
                continue;
            }
            let is_picked = || picks.iter().any(|pick| pick.is_of(added));
            let into = |own: &mut Vec<Rc<Added>>| own.push(Rc::clone(added));
            match own.stands {
                Stands::Beside => into(&mut all.entry(name.clone()).or_default().beside),
                Stands::Around => into(&mut all.entry(name.clone()).or_default().around),
                Stands::Instead if is_picked() => {
                    into(&mut all.entry(name.clone()).or_default().instead);
                }
                Stands::Instead | Stands::Newer => {}
            }
        }
        let all: Vec<_> = all.into_iter().map(|(name, here)| (name, Rc::new(here))).collect();
        let mut within: HashMap<String, Vec<(String, Rc<Here>)>> = HashMap::new();
        for (name, here) in &all {
            let ends = name.match_indices('/').map(|(at, _)| at).chain([name.len()]);
            for outer in ends.filter_map(|end| name.get(..end)) {
                let own = within.entry(outer.to_owned()).or_default();
                own.push((name.clone(), Rc::clone(here)));
            }
        }
        let within = within.into_iter().map(|(outer, own)| (outer, Rc::new(own)));
        self.within.replace(within.collect());
        self.regions.replace(all.into_iter().collect());
        self.composed.borrow_mut().clear();
    }

    /// Who stands in the region `name`; `None` where nobody does.
    pub(crate) fn here(&self, name: &str) -> Option<Rc<Here>> {
        self.regions.borrow().get(name).cloned()
    }

    /// Who stands in `area` and in those that lie in it: one look for a page with many of them.
    pub fn taken(&self, area: &str) -> Taken {
        Taken(self.within.borrow().get(area).cloned())
    }

    /// What the area at the place `id` is composed of in this frame where it is `width` wide, once
    /// somebody asked.
    pub(crate) fn composition(&self, id: Id, width: f32) -> Option<Rc<Composition>> {
        self.composed.borrow().get(&(id, width.to_bits())).cloned()
    }

    pub(crate) fn compose(&self, id: Id, width: f32, own: Rc<Composition>) {
        self.composed.borrow_mut().insert((id, width.to_bits()), own);
    }

    /// The replacements the user picked, as the app kept them.
    pub fn set_picks(&self, picks: Vec<Pick>) {
        self.picks.replace(Rc::new(picks));
        self.settle_areas();
    }

    /// Those that hold now; the same `Rc` until one changes.
    pub fn picks(&self) -> Rc<Vec<Pick>> {
        Rc::clone(&self.picks.borrow())
    }

    /// The user picks a replacement for its area; the one before it goes.
    pub fn pick(&self, pick: Pick) {
        let mut picks = self.picks.borrow().as_ref().clone();
        picks.retain(|own| (&own.area, &own.game) != (&pick.area, &pick.game));
        picks.push(pick);
        self.set_picks(picks);
    }

    /// The user takes the app's own way of showing `area` back, or the owner's of a region; with a
    /// game, for its clips alone.
    pub fn unpick(&self, area: &str, game: Option<&str>) {
        let mut picks = self.picks.borrow().as_ref().clone();
        picks.retain(|own| own.area != area || own.game.as_deref() != game);
        self.set_picks(picks);
    }

    /// The add-on `id` was switched on: it gets each area there is now that nobody has, and those
    /// it opens itself go to the add-ons that waited for them, by the same rule.
    pub(super) fn takes_free_areas(&self, id: &str) {
        let opened: Vec<String> = {
            let addons = self.addons.borrow();
            let own = addons.iter().find(|own| own.package.id == id);
            own.map(|own| own.package.setup.regions.clone()).unwrap_or_default()
        };
        let (own, others): (Vec<_>, Vec<_>) =
            self.wanted().into_iter().partition(|own| own.addon == id);
        let others = others.into_iter().filter(|own| opened.contains(&own.area));
        let taken = self.take_free(own.into_iter().chain(others));
        if self.switched.borrow().contains_key(id) && !taken.is_empty() {
            self.taken_by.borrow_mut().entry(id.to_owned()).or_default().extend(taken);
        }
    }

    /// The replacements there are of add-ons that are on, in the user's order. What the user hid
    /// waits for nothing.
    fn wanted(&self) -> Vec<Pick> {
        let (added, hidden) = (self.added.borrow(), self.hidden.borrow());
        let is_hidden =
            |own: &Added| hidden.contains(&format!("{}/{}", own.addon, own.contribution.id));
        added.iter().filter(|own| !is_hidden(own)).filter_map(|own| Pick::of(own)).collect()
    }

    /// Each of `wanted` has its area from now on where nobody has; those that got one.
    fn take_free(&self, wanted: impl IntoIterator<Item = Pick>) -> Vec<Pick> {
        let mut taken = Vec::new();
        for pick in wanted.into_iter().filter(|pick| self.is_open(&pick.area)) {
            if !self.is_taken(&pick) {
                taken.push(pick.clone());
                self.pick(pick);
            }
        }
        taken
    }

    /// The areas of `freed` go to the next ones that wait for them (module doc).
    fn pass_on(&self, freed: &[Pick]) {
        if freed.is_empty() {
            return;
        }
        let was_waiting = |own: &Pick| {
            freed.iter().any(|before| before.is_before(own) && before.addon != own.addon)
        };
        self.take_free(self.wanted().into_iter().filter(was_waiting));
    }

    /// Switching the add-on `id` on failed: what that took is free again.
    pub(super) fn gives_back_areas(&self, id: &str) {
        let taken = self.taken_by.borrow_mut().remove(id).unwrap_or_default();
        if !taken.is_empty() {
            let picks = self.picks();
            self.set_picks(picks.iter().filter(|own| !taken.contains(own)).cloned().collect());
            // The others stand in areas it would have opened, which are not there now.
            let own: Vec<Pick> = taken.into_iter().filter(|own| own.addon == id).collect();
            self.pass_on(&own);
        }
    }

    /// The host said how they stand: the area of a pick that is not in force goes on to the next one.
    /// Where nobody waits the pick of something an add-on that is on has no more goes. One of an
    /// add-on that is off or not there at the moment stays; so does one for an area this version does
    /// not know, since nobody tells it of what stands there.
    pub(super) fn settle_picks(&self) {
        let idle: Vec<Pick> = {
            let added = self.added.borrow();
            let is_newer = |name: &str| area::is_the_apps(name) && area::named(name).is_none();
            let is_idle = |pick: &&Pick| {
                !is_newer(&pick.area) && !added.iter().any(|added| pick.is_of(added))
            };
            self.picks().iter().filter(is_idle).cloned().collect()
        };
        self.pass_on(&idle);
        let is_on = |id: &str| self.addons().iter().any(|own| own.is_on && own.package.id == id);
        let picks = self.picks();
        let is_kept = |pick: &&Pick| !(idle.contains(pick) && is_on(&pick.addon));
        let kept: Vec<Pick> = picks.iter().filter(is_kept).cloned().collect();
        if kept.len() < picks.len() {
            self.set_picks(kept);
        }
    }

    /// Its areas are free once it is off.
    pub(super) fn leaves_its_areas(&self, id: &str) {
        let (freed, kept): (Vec<_>, Vec<_>) =
            self.picks().iter().cloned().partition(|own| own.addon == id);
        if !freed.is_empty() {
            self.set_picks(kept);
            self.pass_on(&freed);
        }
    }

    /// Whether there is such an area now: one the app draws, or one an add-on that is on opens.
    fn is_open(&self, name: &str) -> bool {
        if area::is_the_apps(name) {
            return area::named(name).is_some_and(|own| own.is_drawn);
        }
        let addons = self.addons();
        let mut opened =
            addons.iter().filter(|own| own.is_on).flat_map(|own| &own.package.setup.regions);
        opened.any(|own| own == name)
    }

    /// Whether another add-on that is on has the area `pick` is for: for that game or for all.
    fn is_taken(&self, pick: &Pick) -> bool {
        let added = self.added.borrow();
        let picks = self.picks.borrow();
        let mut others = picks.iter().filter(|own| own.is_before(pick));
        others.any(|own| added.iter().any(|added| own.is_of(added)))
    }

    /// What `added` shows where it stands now; `None` where the area is as it was without it.
    pub(crate) fn stands_now(&self, added: &Added, at: &Standing<'_>) -> Option<Seen> {
        if self.around().is_host_gone || self.is_stopped(&added.addon) {
            return None;
        }
        let about = at.about;
        let content = self.show(added, about.clone());
        let (size, is_heard) = self.settle_view(added, at);
        if let Some(content) = content.filter(|_| is_heard) {
            let is_there = *content != Content::Nothing;
            return is_there.then(|| Seen { content, about: about.clone(), size, since: None });
        }
        // Another clip or match in the same place. An add-on that starts anew has nothing to say
        // about this one yet, and what it said before is another life's.
        let last = self.last.borrow();
        let was = last.get(&name_at(at.id, added)).filter(|own| own.about != *about)?;
        if was.frame + 1 < self.frame.get() {
            return None;
        }
        let since = was.since.unwrap_or(at.now);
        let (content, about) = (Rc::clone(&was.content), was.about.clone());
        (at.now - since < STANDS).then_some(Seen {
            content,
            about,
            size: was.size,
            since: Some(since),
        })
    }

    /// These in the user's order of the add-ons.
    pub(crate) fn in_order(&self, mut own: Vec<(Rc<Added>, About)>) -> Vec<(Rc<Added>, About)> {
        let all = self.added.borrow();
        let place = |own: &Added| {
            all.iter().position(|added| {
                (&added.addon, &added.contribution.id) == (&own.addon, &own.contribution.id)
            })
        };
        own.sort_by_cached_key(|(added, _)| place(added));
        own
    }

    /// What add-ons have in `area` by an older way stands among the others in what replaced it.
    pub(crate) fn moves(&self, area: &str) {
        self.moved.borrow_mut().insert(area.to_owned(), (self.frame.get(), true));
    }

    /// What add-ons have in `area` by an older way stands where it always did.
    pub(crate) fn stays(&self, area: &str) {
        self.moved.borrow_mut().insert(area.to_owned(), (self.frame.get(), false));
    }

    /// Whether what add-ons have in `area` by an older way stands among the others in what replaced
    /// it: who asks those for what they show before anything is composed leaves that to whoever
    /// arranges them. As this frame or the last one found out, and where neither drew the area, as
    /// what the replacement for `game` knows about this says.
    pub fn has_moved(&self, area: &str, game: Option<&str>, about: &About) -> bool {
        let found = self.moved.borrow().get(area).copied();
        if let Some((_, has_moved)) = found.filter(|(frame, _)| frame + 1 >= self.frame.get()) {
            return has_moved;
        }
        let Some(here) = self.here(area) else { return false };
        let picked = here.instead.iter().filter(|added| is_for(added, game));
        let picked = picked.min_by_key(|added| added.contribution.game.is_none());
        let known = picked.and_then(|added| self.known(added, about));
        known.is_some_and(|known| match &*known {
            Content::View(node) => node.holds(&Kind::Added),
            _ => false,
        })
    }

    /// Whose tab the user picked last in the area or region `name`.
    pub(crate) fn tab_of(&self, name: &str) -> Option<String> {
        self.tabs.borrow().get(name).cloned()
    }

    pub(crate) fn picks_tab(&self, name: &str, whose: &str) {
        let mut tabs = self.tabs.borrow_mut();
        Rc::make_mut(&mut tabs).insert(name.to_owned(), whose.to_owned());
    }

    /// The tabs the user picked, as the app kept them.
    pub fn set_tabs(&self, tabs: BTreeMap<String, String>) {
        self.tabs.replace(Rc::new(tabs));
    }

    /// Those that hold now, one for an area or region: whose part it is, or `#` and its number for one
    /// of the view itself. The same `Rc` until one changes.
    pub fn tabs(&self) -> Rc<BTreeMap<String, String>> {
        Rc::clone(&self.tabs.borrow())
    }

    /// The view of `level` was drawn at the place `id`.
    pub(crate) fn was_drawn(&self, id: Id, level: &Level) {
        let Seen { content, about, size, since } = &level.seen;
        let own = Last {
            addon: level.added.addon.clone(),
            about: about.clone(),
            content: Rc::clone(content),
            size: *size,
            since: *since,
            frame: self.frame.get(),
        };
        self.last.borrow_mut().insert(name_at(id, &level.added), own);
    }

    /// The run of these add-ons is over, or that of all of them: what they showed about the clip
    /// before is not theirs any more.
    pub(super) fn forgets_last(&self, is_over: impl Fn(&str) -> bool) {
        self.last.borrow_mut().retain(|_, own| !is_over(&own.addon));
    }

    /// The user left the page that is the area `area`: everything in it is closed at once.
    pub fn left_area(&self, area: &str) {
        let is_in = |root: &str| root == area || area::is_inside(root, area);
        let gone: Vec<Key> = {
            let open = self.open.borrow();
            let gone = open.iter().filter(|(_, own)| own.root.as_deref().is_some_and(is_in));
            gone.map(|(key, _)| key.clone()).collect()
        };
        for key in gone {
            self.close(&key);
        }
        self.composed.borrow_mut().clear();
    }

    /// A new frame: what is composed is found out anew.
    pub(super) fn begin_areas(&self) {
        let frame = self.frame.get();
        self.composed.borrow_mut().clear();
        self.last.borrow_mut().retain(|_, own| own.frame + 1 >= frame);
        self.moved.borrow_mut().retain(|_, (own, _)| *own + 1 >= frame);
    }

    /// Whether the add-on is on and does not run: it crashed, or it cannot run at all.
    pub(super) fn is_stopped(&self, addon: &str) -> bool {
        let addons = self.addons.borrow();
        let own = addons.iter().find(|own| own.package.id == addon);
        own.is_none_or(|own| is_stopped(&own.condition))
    }
}

/// What a contribution at a place is remembered by.
fn name_at(id: Id, added: &Added) -> Id {
    id.with((&added.addon, &added.contribution.id))
}
