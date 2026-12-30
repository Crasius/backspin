//! Who stands in an area of the app or in a region of an add-on, and whose way of showing it the
//! user picked.
//!
//! - **One replacement for each area** ([`Pick`]). Switching an add-on on picks it for the areas
//!   nobody has, as they are at that moment; whoever comes later waits, and an update takes nothing.
//!   One for a single game stands before one for all.
//! - **An area nobody stands in costs one look** into a map ([`Places::here`]).
//! - **What an add-on has not answered yet** stands as it was about the subject before, for
//!   [`STANDS`] and without taking input: a user who steps through clips sees one layout. After that,
//!   and at once when the add-on stopped, the area is as it was without it ([`Places::stands_now`]).

use std::collections::HashMap;
use std::rc::Rc;

use backspin_contract::area;
use backspin_contract::link::{About, Condition};
use backspin_contract::place::{Content, Place, Stands};
use serde::{Deserialize, Serialize};

use super::{Added, KEEP_FRAMES, Places};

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

    fn is_of(&self, added: &Added) -> bool {
        (&*self.addon, &*self.contribution) == (&*added.addon, &*added.contribution.id)
    }
}

/// Everybody in one region, for all games.
#[derive(Debug, Default)]
pub(crate) struct Here {
    pub beside: Vec<Rc<Added>>,
    /// The innermost first.
    pub around: Vec<Rc<Added>>,
    /// Only those the user picked.
    pub instead: Vec<Rc<Added>>,
}

/// What a contribution shows in an area in this frame.
pub(crate) struct Seen {
    pub content: Rc<Content>,
    /// What it is about: the clip before, while it rests.
    pub about: About,
    /// It takes no input: the add-on has not answered about this one yet.
    pub is_resting: bool,
}

/// What a contribution showed in the last frame.
pub(super) struct Last {
    about: About,
    content: Rc<Content>,
    /// Since when it stands without an answer.
    since: Option<f64>,
    pub(super) frame: u64,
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
        let all = all.into_iter().map(|(name, here)| (name, Rc::new(here)));
        self.regions.replace(all.collect());
    }

    /// Who stands in the region `name`; `None` where nobody does.
    pub(crate) fn here(&self, name: &str) -> Option<Rc<Here>> {
        self.regions.borrow().get(name).cloned()
    }

    /// The names of `area` and of those in it, as far as somebody stands in them. One look into the
    /// map for all of them, and nothing is allocated while nobody does.
    pub(crate) fn taken(&self, area: &str) -> Vec<String> {
        let regions = self.regions.borrow();
        let own = regions.keys().filter(|name| *name == area || area::is_inside(name, area));
        own.cloned().collect()
    }

    /// The regions in which somebody stands and which lie in `outer`.
    pub(crate) fn inside(&self, outer: &str) -> Vec<(String, Rc<Here>)> {
        let regions = self.regions.borrow();
        let inside = regions.iter().filter(|(name, _)| area::is_inside(name, outer));
        let mut inside: Vec<_> = inside.map(|(name, own)| (name.clone(), Rc::clone(own))).collect();
        inside.sort_by(|one, other| one.0.cmp(&other.0));
        inside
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

    /// The add-on `id` was switched on: it gets each area there is now that nobody has.
    pub(super) fn takes_free_areas(&self, id: &str) {
        let own: Vec<Pick> = {
            let added = self.added.borrow();
            added.iter().filter(|own| own.addon == id).filter_map(|own| Pick::of(own)).collect()
        };
        for pick in own.into_iter().filter(|pick| self.is_open(&pick.area)) {
            if !self.is_taken(&pick) {
                self.pick(pick);
            }
        }
    }

    /// Its areas are free once it is off.
    pub(super) fn leaves_its_areas(&self, id: &str) {
        let picks = self.picks();
        if picks.iter().any(|own| own.addon == id) {
            self.set_picks(picks.iter().filter(|own| own.addon != id).cloned().collect());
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
        let mut others = picks
            .iter()
            .filter(|own| own.area == pick.area && (own.game.is_none() || own.game == pick.game));
        others.any(|own| added.iter().any(|added| own.is_of(added)))
    }

    /// What `added` shows about `about` now; `None` where the area is as it was without it.
    pub(crate) fn stands_now(&self, added: &Added, about: &About, now: f64) -> Option<Seen> {
        let content = self.show(added, about.clone());
        let key = (added.addon.clone(), added.contribution.id.clone());
        let mut last = self.last.borrow_mut();
        if self.around().is_host_gone || self.is_stopped(&added.addon) {
            last.remove(&key);
            return None;
        }
        let frame = self.frame.get();
        if let Some(content) = content.filter(|_| self.hears(added, about)) {
            if *content == Content::Nothing {
                last.remove(&key);
                return None;
            }
            let (own, kept) = (about.clone(), Rc::clone(&content));
            last.insert(key, Last { about: own, content: kept, since: None, frame });
            return Some(Seen { content, about: about.clone(), is_resting: false });
        }
        let was = last.get_mut(&key).filter(|own| own.frame + 1 >= frame)?;
        was.frame = frame;
        let since = *was.since.get_or_insert(now);
        let (content, about) = (Rc::clone(&was.content), was.about.clone());
        (now - since < STANDS).then_some(Seen { content, about, is_resting: true })
    }

    /// Forgets what was not shown for a while.
    pub(super) fn forget_areas(&self) {
        let frame = self.frame.get();
        self.last.borrow_mut().retain(|_, own| own.frame + KEEP_FRAMES >= frame);
    }

    /// Whether the add-on is on and does not run: it crashed, or it cannot run at all.
    fn is_stopped(&self, addon: &str) -> bool {
        let addons = self.addons.borrow();
        let own = addons.iter().find(|own| own.package.id == addon);
        own.is_none_or(|own| {
            matches!(
                own.condition,
                Condition::Stopped(_) | Condition::Paused(_) | Condition::Cannot(_)
            )
        })
    }
}
