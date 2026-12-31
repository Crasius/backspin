//! The other add-ons that one names, as its author reads of them: what they are called, whom it
//! stands with and does not name, and a circle in which nobody comes first.
//!
//! Known are the add-ons in the author's own project and those on this PC, installed or shipped.

use std::collections::{BTreeMap, BTreeSet};

use backspin_contract::package::{Other, Package, Setup};
use backspin_contract::place::Place;

use crate::Result;

/// What the add-ons of the author's project are called, by their ids.
pub(crate) type Names = BTreeMap<String, String>;

/// Who the app is, where an add-on would stand.
const BACKSPIN: &str = "backspin";

/// Puts in what the others are called, for a user who does not have them.
pub(crate) fn name(setup: &mut Setup, beside: &Names) {
    let mut others: Vec<&mut Other> =
        setup.needs_addons.iter_mut().chain(&mut setup.goes_with).collect();
    others.retain(|own| own.name.is_empty());
    for own in &mut others {
        own.name = beside.get(&own.addon).cloned().unwrap_or_default();
    }
    others.retain(|own| own.name.is_empty());
    if others.is_empty() {
        return;
    }
    let here = on_this_pc();
    for own in others {
        let known = here.iter().find(|package| package.id == own.addon);
        own.name = known.map_or_default(|package| package.name.clone());
    }
}

/// What it needs and what it goes well with, a line for each.
pub(crate) fn told(setup: &Setup) -> Vec<String> {
    let line = |own: &Other| format!("{} {}, {}", own.name(), own.from, own.why);
    let needs = setup.needs_addons.iter().map(|own| format!("  needs {}", line(own)));
    let interfaces = setup.needs.iter().map(|own| format!("  needs the interface {own}"));
    let with = setup.goes_with.iter().map(|own| format!("  with  {}", line(own)));
    needs.chain(interfaces).chain(with).collect()
}

/// A line for each other add-on it stands with and does not name, and for each it names whose name
/// nobody here knows.
pub(crate) fn hints(own: &Package) -> Vec<String> {
    let (id, setup) = (&own.id, &own.setup);
    let places = setup.contributions.iter().filter_map(|own| {
        let (addon, name, verb) = place_of_another(&own.place)?;
        Some((addon, format!("`{}` {verb} {name}", own.id)))
    });
    let topics = setup.listens.iter();
    let topics = topics.filter_map(|own| Some((own.split_once('/')?.0, format!("it hears {own}"))));
    let mut met = BTreeSet::from([own.id.clone(), BACKSPIN.to_owned()]);
    let is_unsaid = |(addon, _): &(&str, String)| {
        met.insert((*addon).to_owned()) && setup.other(addon).is_none()
    };
    let unsaid = places.chain(topics).filter(is_unsaid).map(|(addon, does)| {
        format!(
            "  look  {does}. Say app.needs(\"{addon}\", ..) or app.goes_with(\"{addon}\", ..), or \
             nobody learns why it is missing"
        )
    });
    let nameless = setup.others().filter(|own| own.name.is_empty()).map(|own| {
        format!(
            "  look  the name of the add-on `{0}` is not known here, so a user without it reads `{0}`. \
             Install it in the Backspin of this PC, or name it with yours: `cargo backspin pack {1} {0}`",
            own.addon, id
        )
    });
    unsaid.chain(nameless).collect()
}

/// The add-on another one stands in or gives to, and the words for that.
fn place_of_another(place: &Place) -> Option<(&str, &str, &'static str)> {
    match place {
        Place::Region(name) => Some((name.split_once('/')?.0, name, "stands in")),
        Place::Point(point) => Some((point.title().split_once('.')?.0, &point.name, "gives to")),
        _ => None,
    }
}

/// Refuses `own` when it needs, by however many others, itself. `together` are the packages made
/// with it, which count before those on this PC.
pub(crate) fn no_circle(own: &Package, together: &[&Package], beside: &Names) -> Result {
    if own.setup.needs_addons.is_empty() {
        return Ok(());
    }
    // One of the author's own on this PC may be older than its code is by now.
    let mut here = on_this_pc();
    here.retain(|package| !beside.contains_key(&package.id));
    let all: Vec<_> = together.iter().copied().chain(&here).collect();
    circle(own, &all).map_or(Ok(()), |circle| {
        Err(format!(
            "{} needs {}: none of them can come first. Let one say app.goes_with(..) and ask \
             app::has(..)",
            own.id,
            circle.join(", which needs ")
        ))
    })
}

/// The ids from the first one `own` needs to itself.
fn circle<'a>(own: &'a Package, all: &[&'a Package]) -> Option<Vec<&'a str>> {
    let (mut paths, mut met) = (vec![(own, Vec::new())], BTreeSet::new());
    while let Some((last, path)) = paths.pop() {
        for need in &last.setup.needs_addons {
            let path = [&path[..], &[need.addon.as_str()]].concat();
            if need.addon == own.id {
                return Some(path);
            }
            let next = all.iter().find(|package| package.id == need.addon);
            if let Some(next) = next.filter(|_| met.insert(&need.addon)) {
                paths.push((next, path));
            }
        }
    }
    None
}

/// The add-ons on this PC, where the setup of Backspin puts it and in the user's own folder.
#[cfg(windows)]
fn on_this_pc() -> Vec<Package> {
    let Ok(paths) = bsp_store::AppPaths::for_user() else { return Vec::new() };
    let programs = bsp_store::default_install_dir().unwrap_or_default();
    let found = bsp_store::packages::find(&paths, &programs).into_iter();
    found.filter(|own| own.problem.is_none()).map(|own| own.package).collect()
}

/// No Backspin runs where the release is packed.
#[cfg(not(windows))]
fn on_this_pc() -> Vec<Package> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use backspin_contract::place::Contribution;
    use backspin_contract::place::point::Point;

    use super::*;

    fn other(addon: &str, name: &str) -> Other {
        let [addon, name, from, why] = [addon, name, "1.2", "to show notes"].map(str::to_owned);
        Other { addon, name, from, why }
    }

    fn package(id: &str, needs: &[&str]) -> Package {
        let needs_addons = needs.iter().map(|own| other(own, "")).collect();
        let setup = Setup { needs_addons, ..Setup::default() };
        Package { id: id.to_owned(), setup, ..Package::default() }
    }

    #[test]
    fn the_others_have_their_names_and_reasons() {
        let mut own = package("match-notes", &["riot"]).setup;
        own.goes_with.push(other("organise", "Collections"));
        own.needs.push("backspin.tags/1".to_owned());
        let names = Names::from([("riot".to_owned(), "Riot Games".to_owned())]);
        name(&mut own, &names);
        assert_eq!(
            told(&own),
            [
                "  needs Riot Games 1.2, to show notes",
                "  needs the interface backspin.tags/1",
                "  with  Collections 1.2, to show notes",
            ]
        );
    }

    #[test]
    fn whom_it_stands_with_and_does_not_name_is_told_once() {
        let point = Point { name: "timeline.marks/1".to_owned(), ..Point::default() };
        let region = |name: &str| Place::Region(name.to_owned());
        let places = [
            ("mine", region("notes/list")),
            ("app", region("backspin/player")),
            ("beside", region("league/match")),
            ("again", region("league/week")),
            ("marks", Place::Point(point)),
            ("known", region("riot/match")),
        ];
        let mut own = package("notes", &["riot"]);
        own.setup.needs_addons[0].name = "Riot Games".to_owned();
        own.setup.contributions =
            places.map(|(id, place)| Contribution::new(id, place, "")).to_vec();
        own.setup.listens = ["valorant/won", "league/won"].map(str::to_owned).to_vec();
        let said = hints(&own);
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(said[0].contains("`beside` stands in league/match"), "{said:?}");
        assert!(said[0].contains("app.needs(\"league\", ..)"), "{said:?}");
        assert!(said[1].contains("`marks` gives to timeline.marks/1"), "{said:?}");
        assert!(said[2].contains("it hears valorant/won"), "{said:?}");
    }

    #[test]
    fn a_name_nobody_here_knows_is_told() {
        let said = hints(&package("notes", &["nobody-has-this"]));
        assert!(said.len() == 1 && said[0].contains("a user without it reads"), "{said:?}");
    }

    #[test]
    fn a_circle_of_needs_is_found_with_everybody_in_it() {
        let (a, b, c) = (package("a", &["b"]), package("b", &["d", "c"]), package("c", &["a"]));
        // It needs one in the circle and is not in it.
        let outside = package("outside", &["a"]);
        let all = [&a, &b, &c, &outside];
        assert_eq!(circle(&a, &all), Some(vec!["b", "c", "a"]));
        assert_eq!(circle(&c, &all), Some(vec!["a", "b", "c"]));
        assert_eq!(circle(&outside, &all), None);
        let itself = package("a", &["a"]);
        assert_eq!(circle(&itself, &[&itself]), Some(vec!["a"]));
    }
}
