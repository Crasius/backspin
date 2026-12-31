//! What add-ons add to the open clip: moments on its time ([`crate::logic::moments`], What add-ons
//! tell), lanes under the filmstrip ([`super::lanes`]), panels beside the player and parts of the
//! clip's details there ([`super::viewer`]). Their layers over the picture are the input overlay's
//! parts ([`super::overlay`]). What stands around and instead of the player's own parts is the
//! areas' ([`super::areas`]).
//!
//! The stage asks for all of it in every frame it draws, which is what keeps it open at the host
//! (`ui_view::places`, Asking is showing). Nothing here waits, and nothing makes room for a thing
//! that is not there: a lane and a panel stand once they have content. While the answer about the
//! next clip is on its way they stand if they stood for the clip before, so that going from clip to
//! clip moves nothing.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use ui_view::{Added, Painter, Places};

use super::Mode;
use super::session::Session;
use crate::logic::moments::Tells;

/// The most lanes of add-ons under the filmstrip.
pub(super) const MOST_LANES: usize = 3;

/// One contribution's name over restarts: its add-on and its own id.
pub(super) type Name = (String, String);

pub(super) fn name_of(added: &Added) -> Name {
    (added.addon.clone(), added.contribution.id.clone())
}

/// The clip `id` as a subject at the host.
pub(super) fn about(id: ClipId) -> About {
    About::Clip(clip::ClipId(id.as_u128()))
}

/// Something of an add-on that has a room of its own here.
pub(super) struct Stands {
    pub added: Rc<Added>,
    /// What it shows; `None` while the answer is on its way.
    pub content: Option<Arc<Content>>,
}

/// What stands around the open clip this frame.
#[derive(Default)]
pub(super) struct Here {
    /// The clip.
    pub about: About,
    /// Its game.
    pub game: String,
    pub lanes: Vec<Stands>,
    pub panels: Vec<Stands>,
    /// Parts of the clip's details.
    pub details: Vec<Stands>,
    /// The same without panels and parts, for the details while those stand somewhere else.
    bare: Option<Box<Self>>,
}

impl Here {
    /// What the app's own details show in what `painter` draws: without the panels and parts that an
    /// add-on put among the others of its own details.
    pub fn in_details(&self, painter: &Painter<'_>) -> &Self {
        match &self.bare {
            Some(bare) if painter.has_moved(DETAILS) => bare,
            _ => self,
        }
    }
}

/// What the stage remembers of them.
#[derive(Default)]
pub(super) struct Adds {
    /// Those that had content when they answered last.
    stood: HashSet<Name>,
    /// The panel the user chose; `None` is the clip's own details.
    pub panel: Option<Name>,
    /// The parts of the clip's details.
    pub details: super::viewer::Parts,
    /// A view goes with the time of the page's player ([`super::steered`]).
    pub is_followed: bool,
    /// Where the user holds that player's playhead in a view.
    pub held_at: Option<TimeSpan>,
}

/// Where add-ons add something beside or under an open clip.
pub const ADDED: [Place; 4] =
    [Place::Moments, Place::Lane, Place::PlayerPanel, Place::PlayerDetails];

/// The Viewer as an area add-ons stand in (`super::viewer::areas`), and the details in it.
pub(super) const PLAYER: &str = "backspin/player";
pub(super) const DETAILS: &str = "backspin/player/details";
/// Trim as one (`super::trim::areas`).
pub(super) const TRIM: &str = "backspin/trim";
/// Both. What stands in full screen is closed with the page it covers.
pub const PAGES: [&str; 2] = [PLAYER, TRIM];

impl Adds {
    /// Asks for everything add-ons add to the clip of `session` on `mode`'s page.
    pub fn ask(&mut self, places: &Places, session: &mut Session, mode: Mode) -> Here {
        let id = session.entry.id;
        let game = session.entry.sidecar.game.as_str().to_owned();
        let told = places.at(&Place::Moments, Some(&game)).into_iter().filter_map(|added| {
            let content = places.show(&added, about(id))?;
            Some(Tells { added, content })
        });
        session.hear(told.collect());
        // Among others in what replaced the details, who arranges them asks: one behind a tab is not.
        let has_moved = places.has_moved(DETAILS, Some(&game), &about(id));
        let mut standing = |place: &Place| -> Vec<Stands> {
            let all = places.at(place, Some(&game)).into_iter();
            if has_moved && *place != Place::Lane {
                return all.map(|added| Stands { added, content: None }).collect();
            }
            all.filter_map(|added| self.stands(added.clone(), places.show(&added, about(id))))
                .collect()
        };
        let mut lanes = standing(&Place::Lane);
        lanes.truncate(MOST_LANES);
        let is_viewer = mode == Mode::Viewer;
        let panels = if is_viewer { standing(&Place::PlayerPanel) } else { Vec::new() };
        // They stay on the way to the trim and back.
        let mut details = standing(&Place::PlayerDetails);
        if !is_viewer {
            details.clear();
        }
        let bare = Here { about: about(id), game: game.clone(), ..Here::default() };
        let bare = Some(Box::new(bare));
        let here = Here { about: about(id), game, lanes, panels, details, bare };
        self.details.follow(&here);
        here
    }

    /// `added` with what it shows, while it has a room (module doc).
    fn stands(&mut self, added: Rc<Added>, content: Option<Arc<Content>>) -> Option<Stands> {
        let name = name_of(&added);
        let has_room = match content.as_deref() {
            None => self.stood.contains(&name),
            Some(Content::Marks(marks)) => !marks.is_empty(),
            Some(Content::View(node)) => !node.kind.is_nothing(),
            Some(_) => false,
        };
        if content.is_some() {
            if has_room {
                self.stood.insert(name);
            } else {
                self.stood.remove(&name);
            }
        }
        has_room.then_some(Stands { added, content })
    }
}
