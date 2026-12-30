//! The app's own areas: every part of Backspin that an add-on can stand beside, around or instead
//! of ([`crate::place::Stands`]), in one list.
//!
//! An area is a [`Place::Region`] like the ones add-ons open to each other. Its name says whose it
//! is and where it lies: `backspin/player/timeline` is a part of `backspin/player`. A new area is a
//! new line here and nothing else. What no add-on may ever cover is not in the list: the window's
//! caption, the gear, the state of the recorder and its alerts, the sidebar of the settings, the
//! Add-ons page, and every question about deleting, consent and signing in.

use crate::place::{Contribution, Place, Stands};

/// Whose the app's areas are. No package can have this id.
pub const OWNER: &str = "backspin";

/// What an area is about, which is what an add-on in it is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gives {
    /// [`crate::place::Subject::None`]
    Nothing,
    /// [`crate::place::Subject::Game`]
    Game,
    /// [`crate::place::Subject::Clip`]
    Clip,
    /// [`crate::place::Subject::Clips`]
    Clips,
    /// [`crate::place::Subject::Wall`]
    Wall,
}

/// Where in an area stands what add-ons put beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
    /// At the end of its line.
    InLine,
}

/// An area of the app, and what an add-on can do with it. Every one can be wrapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppArea {
    pub name: &'static str,
    /// What the user calls it, in English: `the player`.
    pub said: &'static str,
    pub gives: Gives,
    /// Where something can stand beside it; `None` where it cannot.
    pub beside: Option<Side>,
    pub is_replaced: bool,
    /// Whether it takes the room there is, as a picture does. The others are as high as they are.
    pub fills: bool,
    /// Whether this Backspin draws it. What stands in one it does not draw yet is not shown.
    pub is_drawn: bool,
    /// The places of the app that lie in it: who adds to one of them stands in this area.
    pub holds: &'static [Place],
}

impl AppArea {
    const fn new(name: &'static str, said: &'static str, gives: Gives) -> Self {
        let (is_replaced, fills, is_drawn) = (true, false, false);
        let (beside, holds) = (None, &[] as &[Place]);
        Self { name, said, gives, beside, is_replaced, fills, is_drawn, holds }
    }

    const fn beside(mut self, side: Side) -> Self {
        self.beside = Some(side);
        self
    }

    const fn never_replaced(mut self) -> Self {
        self.is_replaced = false;
        self
    }

    const fn fills(mut self) -> Self {
        self.fills = true;
        self
    }

    const fn holds(mut self, places: &'static [Place]) -> Self {
        self.holds = places;
        self
    }

    const fn drawn(mut self) -> Self {
        self.is_drawn = true;
        self
    }

    /// Whether an add-on can stand so in it.
    pub const fn takes(&self, stands: Stands) -> bool {
        match stands {
            Stands::Beside => self.beside.is_some(),
            Stands::Around => true,
            Stands::Instead => self.is_replaced,
            Stands::Newer => false,
        }
    }

    /// The areas that lie in it, those in them too.
    pub fn inside(&self) -> impl Iterator<Item = &'static Self> + use<> {
        let name = self.name;
        ALL.iter().filter(move |own| is_inside(own.name, name))
    }
}

/// Whether the area `name` lies in `outer`: `league/match/below` in `league/match`.
pub fn is_inside(name: &str, outer: &str) -> bool {
    name.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/'))
}

/// The area of the app called `name`.
pub fn named(name: &str) -> Option<&'static AppArea> {
    ALL.iter().find(|own| own.name == name)
}

/// Whether `name` is one of the app's, whether there is one called so or not.
pub fn is_the_apps(name: &str) -> bool {
    is_inside(name, OWNER)
}

/// Every area of the app: each before those that lie in it.
pub const ALL: &[AppArea] = &[
    // The player.
    AppArea::new("backspin/player", "the player", Gives::Clip).fills().drawn(),
    AppArea::new("backspin/player/picture", "the player's picture", Gives::Clip)
        .never_replaced()
        .fills()
        .holds(&[Place::Overlay])
        .drawn(),
    AppArea::new("backspin/player/timeline", "the player's timeline", Gives::Clip)
        .beside(Side::Below)
        .holds(&[Place::Moments, Place::Lane])
        .drawn(),
    AppArea::new("backspin/player/controls", "the player's controls", Gives::Clip)
        .beside(Side::InLine)
        .drawn(),
    AppArea::new("backspin/player/details", "the details beside the player", Gives::Clip)
        .beside(Side::Below)
        .fills()
        .holds(&[Place::PlayerDetails, Place::PlayerPanel])
        .drawn(),
    AppArea::new("backspin/player/actions", "the buttons below the details", Gives::Clip)
        .beside(Side::InLine)
        .never_replaced()
        .drawn(),
    // Trim.
    AppArea::new("backspin/trim", "the Trim page", Gives::Clip).fills(),
    AppArea::new("backspin/trim/picture", "the picture on the Trim page", Gives::Clip)
        .never_replaced()
        .fills()
        .holds(&[Place::Overlay]),
    AppArea::new("backspin/trim/timeline", "the timeline on the Trim page", Gives::Clip)
        .beside(Side::Below)
        .holds(&[Place::Moments, Place::Lane]),
    AppArea::new("backspin/trim/controls", "the controls on the Trim page", Gives::Clip)
        .beside(Side::InLine),
    AppArea::new("backspin/trim/details", "the details on the Trim page", Gives::Clip)
        .beside(Side::Below)
        .fills(),
    // Full screen.
    AppArea::new("backspin/full-screen/controls", "the controls in full screen", Gives::Clip)
        .beside(Side::InLine)
        .never_replaced(),
    AppArea::new("backspin/full-screen/title", "the title in full screen", Gives::Clip)
        .beside(Side::InLine)
        .never_replaced(),
    AppArea::new("backspin/full-screen/end", "the end of a clip in full screen", Gives::Clip)
        .beside(Side::Below),
    // The library.
    AppArea::new("backspin/library", "the library", Gives::Wall)
        .fills()
        .holds(&[Place::ShownHead])
        .drawn(),
    AppArea::new("backspin/library/clips", "the clips of the library", Gives::Wall)
        .beside(Side::Above)
        .fills()
        .holds(&[Place::WallHead])
        .drawn(),
    AppArea::new("backspin/library/rail", "the list beside the library", Gives::Wall)
        .beside(Side::Below)
        .fills()
        .holds(&[Place::Rail])
        .drawn(),
    AppArea::new("backspin/library/details", "the details beside the library", Gives::Clip)
        .beside(Side::Below)
        .fills()
        .holds(&[Place::Details])
        .drawn(),
    AppArea::new("backspin/library/empty", "the empty library", Gives::Nothing)
        .beside(Side::Below)
        .fills()
        .drawn(),
    AppArea::new("backspin/library/filters", "the filters of the library", Gives::Wall)
        .beside(Side::InLine)
        .holds(&[Place::WallTool])
        .never_replaced()
        .drawn(),
    AppArea::new("backspin/library/selection", "the bar for selected clips", Gives::Clips)
        .beside(Side::InLine)
        .never_replaced()
        .drawn(),
    // Settings.
    AppArea::new("backspin/quick", "the quick settings", Gives::Nothing)
        .holds(&[Place::Quick])
        .drawn(),
    settings("backspin/settings/recording", "the settings page Recording"),
    settings("backspin/settings/audio", "the settings page Audio"),
    settings("backspin/settings/keys", "the settings page Keys"),
    AppArea::new("backspin/settings/games", "the settings page of a game", Gives::Game)
        .beside(Side::Below)
        .holds(&[Place::GameSettings])
        .drawn(),
    settings("backspin/settings/storage", "the settings page Storage"),
    settings("backspin/settings/export", "the settings page Export"),
    settings("backspin/settings/general", "the settings page General"),
    settings("backspin/settings/about", "the settings page About"),
    // After a clip was saved.
    AppArea::new("backspin/saved", "the note about a saved clip", Gives::Clip)
        .drawn()
        .beside(Side::Below)
        .never_replaced(),
];

const fn settings(name: &'static str, said: &'static str) -> AppArea {
    AppArea::new(name, said, Gives::Nothing).beside(Side::Below).drawn()
}

/// Whether this version has what `own` stands in and knows how it stands there. A newer one may have
/// more areas, and may let add-ons do more with those there are.
pub(crate) fn is_known(own: &Contribution) -> bool {
    let is_there = |name: &str| named(name).is_some_and(|own_area| own_area.takes(own.stands));
    match &own.place {
        Place::Region(name) if is_the_apps(name) => is_there(name),
        _ => own.stands != Stands::Newer,
    }
}

/// Why `own` cannot stand where it says it does.
pub(crate) fn problem(own: &Contribution) -> Option<String> {
    let id = &own.id;
    let Place::Region(name) = &own.place else {
        return (own.stands != Stands::Beside).then(|| {
            let place = crate::name_of(&own.place);
            format!("`{id}`: only an area is wrapped or replaced, and the place `{place}` is none")
        });
    };
    if own.stands == Stands::Newer {
        return Some(format!("`{id}` stands in `{name}` as only a newer Backspin knows"));
    }
    if !name.contains('/') {
        return Some(format!(
            "`{name}` is no place of another add-on: write its id before it, `<add-on>/{name}`"
        ));
    }
    if own.stands != Stands::Beside && own.title.trim().is_empty() {
        return Some(format!("`{id}`: say what it is in a few words, the user picks it by them"));
    }
    if !is_the_apps(name) {
        return None;
    }
    let Some(area) = named(name) else {
        let near = nearest(name);
        return Some(format!("Backspin has no area `{name}`; the nearest is `{near}`"));
    };
    (!area.takes(own.stands)).then(|| instead(area, own.stands))
}

/// What an author does where `area` does not take a hand.
fn instead(area: &AppArea, stands: Stands) -> String {
    let name = area.name;
    let outer = name.rsplit_once('/').and_then(|(outer, _)| named(outer));
    match stands {
        Stands::Beside => {
            format!(
                "nothing stands beside `{name}`: wrap it, and put yours beside its `original()`"
            )
        }
        Stands::Instead => match outer.filter(|outer| outer.is_replaced) {
            Some(AppArea { name: outer, .. }) => format!(
                "`{name}` cannot be replaced: wrap it, or replace `{outer}` and put this one into \
                 yours"
            ),
            None => format!("`{name}` cannot be replaced: wrap it"),
        },
        Stands::Around | Stands::Newer => format!("`{name}` cannot be wrapped"),
    }
}

/// The area whose name takes the fewest changes to become `name`.
fn nearest(name: &str) -> &'static str {
    ALL.iter().map(|own| own.name).min_by_key(|own| changes(name, own)).unwrap_or_default()
}

/// How many letters have to be added, taken away or changed to make one word of the other.
fn changes(from: &str, to: &str) -> usize {
    let mut row: Vec<usize> = (0..=to.chars().count()).collect();
    for (at, own) in from.chars().enumerate() {
        let mut before = at;
        let mut left = at + 1;
        for (letter, cell) in to.chars().zip(row.iter_mut().skip(1)) {
            let changed = before + usize::from(letter != own);
            before = *cell;
            left = changed.min(*cell + 1).min(left + 1);
            *cell = left;
        }
        if let Some(first) = row.first_mut() {
            *first = at + 1;
        }
    }
    row.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Setup;

    fn problems(area: &str, stands: Stands) -> Vec<String> {
        let place = Place::Region(area.to_owned());
        let own = Contribution { stands, ..Contribution::new("own", place, "Own") };
        Setup { contributions: vec![own], ..Setup::default() }.problems()
    }

    #[test]
    fn every_name_says_whose_it_is_and_stands_once() {
        for (at, own) in ALL.iter().enumerate() {
            assert!(is_the_apps(own.name), "{}", own.name);
            let before = ALL.iter().take(at);
            assert!(before.clone().all(|other| other.name != own.name), "{} twice", own.name);
            assert!(before.clone().all(|other| !is_inside(other.name, own.name)), "{}", own.name);
        }
    }

    #[test]
    fn the_player_holds_its_five_parts() {
        let player = named("backspin/player").expect("it is an area");
        let inside: Vec<_> =
            player.inside().filter_map(|own| own.name.strip_prefix("backspin/player/")).collect();
        assert_eq!(inside, ["picture", "timeline", "controls", "details", "actions"]);
        assert!(!is_inside("backspin/players", "backspin/player"));
    }

    #[test]
    fn an_area_that_is_none_names_the_nearest() {
        assert_eq!(problems("backspin/player", Stands::Instead), [""; 0]);
        assert_eq!(problems("league/match", Stands::Instead), [""; 0]);
        let told = ["Backspin has no area `backspin/plaier/controls`; the nearest is \
                     `backspin/player/controls`"];
        assert_eq!(problems("backspin/plaier/controls", Stands::Beside), told);
    }

    #[test]
    fn a_hand_an_area_does_not_take_says_what_to_do_instead() {
        let told = ["`backspin/player/picture` cannot be replaced: wrap it, or replace \
                     `backspin/player` and put this one into yours"];
        assert_eq!(problems("backspin/player/picture", Stands::Instead), told);
        let told = ["nothing stands beside `backspin/quick`: wrap it, and put yours beside its \
                     `original()`"];
        assert_eq!(problems("backspin/quick", Stands::Beside), told);
        assert_eq!(problems("backspin/saved", Stands::Instead).len(), 1);
    }

    #[test]
    fn only_an_area_is_wrapped_or_replaced_and_the_user_can_name_what_does_it() {
        let own = |place: Place, title: &str| {
            let own = Contribution::new("own", place, title);
            let contributions = vec![Contribution { stands: Stands::Around, ..own }];
            Setup { contributions, ..Setup::default() }.problems()
        };
        let told = ["`own`: only an area is wrapped or replaced, and the place `Rail` is none"];
        assert_eq!(own(Place::Rail, "Own"), told);
        let player = || Place::Region("backspin/player".to_owned());
        assert_eq!(own(player(), "Own"), [""; 0]);
        assert_eq!(own(player(), " ").len(), 1);
    }
}
