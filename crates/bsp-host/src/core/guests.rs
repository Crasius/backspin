//! Who has something in the regions of the add-ons and in the app's areas, for whoever arranges them
//! there (`Question::Guests`).

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};

use backspin_contract::area::{self, AppArea};
use backspin_contract::message::{Changed, ToAddon};
use backspin_contract::package::Package;
use backspin_contract::place::{Contribution, Place, Stands};
use backspin_contract::view::Guest;

use super::Core;

/// Those in each region, by its full name; one entry for each contribution of an add-on that is on.
pub(crate) type Guests = BTreeMap<String, Vec<Guest>>;

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for who stands where")]
impl Core {
    /// Those who arrange others hear of it when somebody comes, goes or is called something else.
    pub(super) fn tell_guests(&self) {
        let shared = &self.parts.shared;
        let language = shared.language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let is_there =
            |own: &&super::Own| own.choice.is_on(&own.found) && own.found.problem.is_none();
        let on = self.addons.values().filter(is_there);
        let has_guests = |own: &&super::Own| {
            own.package.setup.contributions.iter().any(|own| stands_in(own).is_some())
        };
        let mut on: Vec<Package> =
            on.filter(has_guests).map(|own| own.package.in_language(&language)).collect();
        // As the app has them.
        on.sort_by_key(|own| own.name.to_lowercase());
        let now = guests(&on);
        let mut told = shared.guests.write().unwrap_or_else(PoisonError::into_inner);
        if **told == now {
            return;
        }
        *told = Arc::new(now);
        drop(told);
        self.everybody_hears(&ToAddon::Changed(Changed::Guests));
    }
}

/// Those the packages `on` bring, in this order.
pub(crate) fn guests(on: &[Package]) -> Guests {
    let mut all = Guests::new();
    for package in on {
        let mut own: Vec<&Contribution> = package.setup.contributions.iter().collect();
        own.sort_by_key(|own| own.order);
        for (own, region) in own.into_iter().filter_map(|own| Some((own, stands_in(own)?))) {
            let guest = Guest {
                name: format!("{}/{}", package.id, own.id),
                title: own.title.clone(),
                icon: own.icon.clone(),
                group: own.group.clone(),
                addon: package.name.clone(),
            };
            all.entry(region.to_owned()).or_default().push(guest);
        }
    }
    all
}

/// The region something stands in beside what is there, by an older place that lies in an area too.
/// What stands around or instead of it is not one of several.
fn stands_in(own: &Contribution) -> Option<&str> {
    match &own.place {
        _ if own.stands != Stands::Beside => None,
        Place::Region(name) => Some(name),
        place => area::ALL.iter().find(|area| shows_there(area, place)).map(|area| area.name),
    }
}

/// Whether a place that shows views lies in `area`.
fn shows_there(area: &AppArea, place: &Place) -> bool {
    matches!(place, Place::Details | Place::PlayerPanel | Place::PlayerDetails)
        && area.holds.contains(place)
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::Setup;

    use super::*;

    fn package(name: &str, contributions: Vec<Contribution>) -> Package {
        let setup = Setup { contributions, ..Setup::default() };
        Package { id: name.to_lowercase(), name: name.to_owned(), setup, ..Package::default() }
    }

    fn beside(id: &str, region: &str, order: i32) -> Contribution {
        let place = Place::Region(region.to_owned());
        Contribution { order, ..Contribution::new(id, place, format!("Their {id}")) }
    }

    #[test]
    fn a_region_has_those_beside_what_is_there_and_an_area_the_older_parts_in_it_too() {
        const DETAILS: &str = "backspin/player/details";
        let own = |stands| Contribution { stands, ..beside("own", DETAILS, 0) };
        let all = guests(&[
            package("Notes", vec![beside("b", "league/match", 2), beside("a", "league/match", 1)]),
            package("Coach", vec![own(Stands::Instead), own(Stands::Around)]),
            package("Tags", vec![Contribution::new("tags", Place::PlayerDetails, "Tags")]),
            package("Tips", vec![beside("tips", "league/match", 0), beside("more", DETAILS, 0)]),
        ]);
        let names = |region: &str| -> Vec<&str> {
            all.get(region).into_iter().flatten().map(|own| own.name.as_str()).collect()
        };
        assert_eq!(names("league/match"), ["notes/a", "notes/b", "tips/tips"]);
        assert_eq!(names(DETAILS), ["tags/tags", "tips/more"]);
        assert_eq!(all.len(), 2);
        let tags = &all[DETAILS][0];
        assert_eq!((tags.title.as_str(), tags.addon.as_str()), ("Tags", "Tags"));
    }
}
