//! The clips a move has something to say of ([`Lists`]): those that did not go, those that left a file at the
//! place they were at, and those that lie twice where they went. The window that lists them
//! (`super::super::ui::move_list`) has all of them, however many there are.
//!
//! The move's state says only how many (`backspin_contract::moving`). While the window is open the app asks
//! for the clips of each list it does not have yet, one page after another, and again when the state counts
//! more. A list that is shorter than what the app has of it is another one and begins anew.
//!
//! Clips of one list with the same reason stand together under it, so it is read once.

use std::collections::HashMap;

use backspin_contract::clip::ClipId;
use backspin_contract::moving::{MoveAsk, MovePage, MoveState, MoveTells};

/// Clips with one reason.
#[derive(Debug, PartialEq, Eq)]
pub struct Group {
    /// Empty where the list says none.
    pub why: String,
    pub clips: Vec<ClipId>,
}

/// One list, as far as the app has it.
struct List {
    of: MoveTells,
    have: u64,
    groups: Vec<Group>,
    /// The places of the groups by their reason.
    by_why: HashMap<String, usize>,
}

impl List {
    fn new(of: MoveTells) -> Self {
        Self { of, have: 0, groups: Vec::new(), by_why: HashMap::new() }
    }

    fn takes(&mut self, clips: Vec<(ClipId, String)>) {
        for (clip, why) in clips {
            self.have += 1;
            if let Some(group) = self.by_why.get(&why).and_then(|at| self.groups.get_mut(*at)) {
                group.clips.push(clip);
            } else {
                self.by_why.insert(why.clone(), self.groups.len());
                self.groups.push(Group { why, clips: vec![clip] });
            }
        }
    }
}

/// The three lists (module doc).
pub struct Lists {
    own: [List; 3],
    /// What the host was asked for and did not answer yet.
    asked: Option<(MoveTells, u64)>,
    /// How often they changed.
    turns: u64,
}

impl Default for Lists {
    fn default() -> Self {
        let own = [MoveTells::Stayed, MoveTells::Left, MoveTells::Twice].map(List::new);
        Self { own, asked: None, turns: 0 }
    }
}

/// How many clips `state` counts for the list `of`.
const fn count(state: &MoveState, of: MoveTells) -> u64 {
    match of {
        MoveTells::Stayed => state.failed,
        MoveTells::Left => state.left_there,
        MoveTells::Twice => state.twice,
    }
}

/// Whether `state` has something to say of any clip.
pub const fn has_any(state: &MoveState) -> bool {
    state.failed + state.left_there + state.twice > 0
}

impl Lists {
    /// Another state came: what was asked for may never be answered, by a host that is another one now.
    pub const fn heard(&mut self) {
        self.asked = None;
    }

    pub fn takes(&mut self, page: MovePage) {
        self.asked = None;
        let own = self.own.iter_mut().find(|own| own.of == page.of && own.have == page.from);
        if let Some(own) = own.filter(|_| !page.clips.is_empty()) {
            own.takes(page.clips);
            self.turns += 1;
        }
    }

    /// What to ask the host for next, so that everything `state` counts is here.
    pub fn asks(&mut self, state: &MoveState) -> Option<MoveAsk> {
        for own in self.own.iter_mut().filter(|own| own.have > count(state, own.of)) {
            *own = List::new(own.of);
            self.turns += 1;
        }
        if self.asked.is_some() {
            return None;
        }
        let next = self.own.iter().find(|own| own.have < count(state, own.of))?;
        self.asked = Some((next.of, next.have));
        Some(MoveAsk::Tell(next.of, next.have))
    }

    /// The groups of each list.
    pub fn groups(&self) -> impl Iterator<Item = (MoveTells, &[Group])> {
        self.own.iter().map(|own| (own.of, own.groups.as_slice()))
    }

    /// Another number for other clips.
    pub const fn turns(&self) -> u64 {
        self.turns
    }
}
