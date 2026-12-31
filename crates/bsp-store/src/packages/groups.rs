//! What an add-on is for ([`Group`]), as the app's Add-ons page and the setup sort them. It is read from
//! what the add-on brings, so no author picks a word and none can stand in the wrong place.

use backspin_contract::package::Setup;
use backspin_contract::place::Place;
use bsp_i18n::t;

/// The groups, in the order they stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// It brings a game.
    Games,
    /// It draws over the picture of a clip.
    Overlays,
    /// It keeps clips elsewhere.
    Storages,
    /// It works on the wall of clips or on the details of one.
    Library,
    More,
}

/// Where an add-on for the library stands.
const LIBRARY_PLACES: [Place; 8] = [
    Place::Wall,
    Place::WallHead,
    Place::WallTool,
    Place::Rail,
    Place::Card,
    Place::ClipMenu,
    Place::GroupMenu,
    Place::Details,
];

impl Group {
    pub fn of(setup: &Setup) -> Self {
        let is_in =
            |places: &[Place]| setup.contributions.iter().any(|c| places.contains(&c.place));
        if !setup.games.is_empty() {
            Self::Games
        } else if setup.is_storage() {
            Self::Storages
        } else if is_in(&[Place::Overlay]) {
            Self::Overlays
        } else if is_in(&LIBRARY_PLACES) {
            Self::Library
        } else {
            Self::More
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Games => t!("group.games"),
            Self::Overlays => t!("group.overlays"),
            Self::Storages => t!("group.storages"),
            Self::Library => t!("group.library"),
            Self::More => t!("group.more"),
        }
    }
}

/// What taking out a storage means for the `count` clips whose only copy lies there.
pub fn only_there(count: u32) -> String {
    t!("group.only_there", count)
}
