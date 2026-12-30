//! What lies around a view: which area of the app, how deep it stands, and how much more may be
//! drawn in it.

use std::cell::Cell;
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::Place;

use super::Spot;
use crate::limits;
use crate::places::Added;

/// The outermost area of the app around a view, and what that is about. The view's keys work while
/// the area is there, and it is closed with it.
pub(crate) struct Root {
    pub area: String,
    pub about: About,
}

/// The regions around a view.
#[derive(Clone)]
pub(crate) struct Nest {
    names: Vec<String>,
    /// How deep all views around it are together.
    levels: usize,
    /// How many nodes the views in regions may still have in this frame. Each takes them where it
    /// is composed, so once however often it is measured.
    left: Rc<Cell<usize>>,
    /// Whether the outermost view's place never listens to keys: it is on every page.
    is_quiet: bool,
    root: Option<Rc<Root>>,
}

impl Default for Nest {
    fn default() -> Self {
        let left = Rc::new(Cell::new(limits::NESTED));
        Self { names: Vec::new(), levels: 0, left, is_quiet: false, root: None }
    }
}

impl Nest {
    /// Around a view that stands in a place of the app by itself; `outer` lies around that place.
    pub fn around(added: &Added, outer: Option<&Self>) -> Self {
        let place = &added.contribution.place;
        let mut own = outer.cloned().unwrap_or_default();
        if let Place::Region(name) = place {
            own.names.push(name.clone());
        }
        own.is_quiet |= *place == Place::Status;
        own
    }

    /// The same where the app draws the area at `spot`; the outermost one stays the root.
    pub fn rooted(mut self, spot: Spot<'_>) -> Self {
        let root = || Rc::new(Root { area: spot.area.to_owned(), about: spot.about.clone() });
        self.root.get_or_insert_with(root);
        self
    }

    pub const fn root(&self) -> Option<&Rc<Root>> {
        self.root.as_ref()
    }

    pub const fn is_quiet(&self) -> bool {
        self.is_quiet
    }

    /// Around what stands in a view that is `levels` deep itself.
    pub fn deeper(&self, levels: usize) -> Self {
        Self { levels: self.levels + levels, ..self.clone() }
    }

    /// Around what stands in the region `name`; `None` where it lies in itself, or in too many
    /// others.
    pub fn enter(&self, name: &str) -> Option<Self> {
        let is_in_itself = self.names.iter().any(|own| own == name);
        if is_in_itself || self.names.len() >= limits::REGIONS {
            return None;
        }
        let mut own = self.clone();
        own.names.push(name.to_owned());
        Some(own)
    }

    /// Whether a view of this size has room here; it has taken it then.
    pub fn takes(&self, size: limits::Size) -> bool {
        let has_room = self.levels + size.levels <= limits::LEVELS && size.nodes <= self.left.get();
        if has_room {
            self.left.set(self.left.get() - size.nodes);
        }
        has_room
    }
}
