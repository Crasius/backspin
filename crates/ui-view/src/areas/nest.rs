//! What lies around a view: which area of the app, how deep it stands, and how much more may be
//! drawn in it.

use std::cell::RefCell;
use std::rc::Rc;

use backspin_contract::place::Place;
use bsp_view::Id;

use crate::limits;
use crate::places::Added;

/// The regions around a view.
#[derive(Clone, Default)]
pub(crate) struct Nest {
    names: Vec<String>,
    /// How deep all views around it are together.
    levels: usize,
    /// The nodes the views in regions have together in this frame.
    taken: Rc<Taken>,
    /// Whether the outermost view's place never listens to keys: it is on every page.
    is_quiet: bool,
    /// The outermost area of the app around it, with which it is closed.
    root: Option<Rc<str>>,
    /// The areas around it whose older parts stand among the others in what replaced them.
    moved: Vec<String>,
}

/// How many nodes the views in regions have, by the place each region stands in: however often it is
/// asked who is there, they count once.
#[derive(Clone, Debug, Default)]
pub(crate) struct Taken(RefCell<Vec<(Id, usize)>>);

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

    /// The same where the app draws `area`; the outermost one stays the root.
    pub fn rooted(mut self, area: &str) -> Self {
        self.root.get_or_insert_with(|| area.into());
        self
    }

    pub fn root(&self) -> Option<&str> {
        self.root.as_deref()
    }

    /// The same for what was in `area` before: what add-ons have in that by an older way stands
    /// elsewhere now.
    pub fn moved(mut self, area: &str) -> Self {
        self.moved.push(area.to_owned());
        self
    }

    pub fn has_moved(&self, area: &str) -> bool {
        self.moved.iter().any(|own| own == area)
    }

    pub const fn is_quiet(&self) -> bool {
        self.is_quiet
    }

    /// Around what stands in a view that is `levels` deep itself.
    pub fn deeper(&self, levels: usize) -> Self {
        Self { levels: self.levels + levels, ..self.clone() }
    }

    /// The same for what is not drawn among the others but over them, one at a time.
    pub fn over(&self) -> Self {
        Self { taken: Rc::default(), ..self.clone() }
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

    /// It is found out who stands at the place `id`, for the first time in this frame or again.
    pub fn starts(&self, id: Id) {
        self.taken.0.borrow_mut().retain(|(own, _)| *own != id);
    }

    /// Whether a view of this size has room at the place `id`; it has taken it then.
    pub fn takes(&self, id: Id, size: limits::Size) -> bool {
        let mut taken = self.taken.0.borrow_mut();
        let all: usize = taken.iter().map(|(_, nodes)| nodes).sum();
        let has_room =
            self.levels + size.levels <= limits::LEVELS && all + size.nodes <= limits::NESTED;
        if has_room {
            taken.push((id, size.nodes));
        }
        has_room
    }

    /// What is taken so far.
    pub fn taken(&self) -> Taken {
        Taken::clone(&self.taken)
    }

    /// What was taken since then belongs to a view that is not there after all.
    pub fn is_back_at(&self, before: Taken) {
        self.taken.0.replace(before.0.into_inner());
    }
}
