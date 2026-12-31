//! What the app and its places say to each other: the ways the app gives them to the host and to
//! what is kept, and what they hand it: who added something, and what an add-on asks for.

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost, ToHost, Whose};
use backspin_contract::op::Op;
use backspin_contract::place::Contribution;
use egui::{Id, Rect};

/// The way to the host.
pub trait Link {
    /// Queues a message; it never waits.
    fn send(&self, message: ToHost);
    /// The next message from the host, if one is there.
    fn receive(&self) -> Option<FromHost>;
}

/// What views showed when the app ran last, so the first frame is whole.
pub trait Kept {
    fn load(&self, key: &str) -> Option<Vec<u8>>;
    /// Keeps `content` for the next start; an empty one throws away what was kept.
    fn keep(&self, key: &str, content: &[u8]);
}

/// Something an add-on adds, with whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub addon: String,
    pub addon_name: String,
    /// The package it is of ([`AddonState::stamp`](backspin_contract::link::AddonState::stamp)).
    pub stamp: u64,
    pub contribution: Contribution,
}

impl Added {
    /// Its name for a pick later on, about this.
    pub fn whose(&self, about: About) -> Whose {
        let (addon, contribution) = (self.addon.clone(), self.contribution.id.clone());
        Whose { addon, stamp: self.stamp, contribution, about, job: None }
    }
}

/// Where on the screen something of an add-on was picked ([`super::Places::picked_at`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picked {
    pub rect: Rect,
    /// What gets the focus back when what opens there closes.
    pub from: Option<Id>,
}

/// Whom a setting is for: every clip, or those of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For<'a> {
    All,
    Game(&'a str),
}

/// Something only the app can do, asked by an add-on; [`super::Places::answer`] ends it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub ask: u64,
    pub addon: String,
    pub what: Wanted,
}

/// What an add-on waits for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    Op(Op),
    /// Whether these clips may go to an address, once for each address.
    ToSend {
        clips: Vec<ClipId>,
        bytes: u64,
        to: String,
        /// Whether the add-on heard the user's sound or saw their keys by now.
        knows_user: bool,
    },
}
