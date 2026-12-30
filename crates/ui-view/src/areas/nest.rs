//! What lies around a view: how deep it stands, and how much more may be drawn in it.

use std::cell::Cell;
use std::rc::Rc;

use backspin_contract::place::Place;

use crate::limits;
use crate::places::Added;

/// The regions around a view.
#[derive(Clone)]
pub(crate) struct Nest {
    names: Vec<String>,
    /// How deep all views around it are together.
    levels: usize,
    /// How many nodes the views in regions may still have, in this pass over the page.
    left: Rc<Cell<usize>>,
    /// Whether the outermost view's place never listens to keys: it is on every page.
    is_quiet: bool,
    /// Whether it is the view that began this pass.
    is_first: bool,
}

impl Nest {
    /// Around a view that stands in a place of the app by itself, `levels` deep already.
    pub fn around(added: &Added, levels: usize) -> Self {
        let place = &added.contribution.place;
        let names = match place {
            Place::Region(name) => vec![name.clone()],
            _ => Vec::new(),
        };
        Self { names, is_quiet: *place == Place::Status, ..Self::new(levels) }
    }

    /// Around an area of the app.
    pub fn new(levels: usize) -> Self {
        let left = Rc::new(Cell::new(limits::NESTED));
        Self { names: Vec::new(), levels, left, is_quiet: false, is_first: true }
    }

    pub const fn levels(&self) -> usize {
        self.levels
    }

    pub const fn is_quiet(&self) -> bool {
        self.is_quiet
    }

    /// Around what stands in a view that is `levels` deep itself.
    pub fn deeper(&self, levels: usize) -> Self {
        Self { levels: self.levels + levels, is_first: false, ..self.clone() }
    }

    /// Around what stands in the region `name`; `None` where it lies in itself, or in too many
    /// others.
    pub fn enter(&self, name: &str) -> Option<Self> {
        let is_in_itself = self.names.iter().any(|own| own == name);
        if is_in_itself || self.names.len() >= limits::REGIONS {
            return None;
        }
        let mut own = Self { is_first: false, ..self.clone() };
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

    /// Measuring took as much as drawing takes.
    pub fn is_measured(&self) {
        if self.is_first {
            self.left.set(limits::NESTED);
        }
    }
}
