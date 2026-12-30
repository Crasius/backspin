//! The entries of add-ons in the tray's menu (`Place::Tray` of the contract).
//!
//! They come from the packages that are on, so the menu has them without the add-on host, which
//! starts when the user picks one ([`crate::host`]). They stand together before Quit, those of one
//! add-on below each other, by their own order. What an entry has to say while no window of Backspin
//! is open comes as a balloon of the icon ([`balloon`]). Bound (our own): [`MOST`] entries, because
//! the menu does not scroll; the log names how many are left out.

use backspin_contract::package::Package;
use backspin_contract::place::Place;

use super::{
    Balloon, MAX_BALLOON_TEXT_UNITS, MAX_BALLOON_TITLE_UNITS, MenuCommand, MenuEntry, MenuIcon,
    MenuItem, clip_utf16, menu_name,
};

/// How many entries the menu takes at most.
pub const MOST: usize = 12;

/// An entry of an add-on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub addon: String,
    pub contribution: String,
    /// What the user reads.
    pub title: String,
}

/// What the add-ons `on` put into the menu, in the language `tag`.
pub fn entries<'a>(on: impl IntoIterator<Item = &'a Package>, tag: &str) -> Vec<Added> {
    let is_own =
        |package: &&Package| package.setup.contributions.iter().any(|own| own.place == Place::Tray);
    let mut packages: Vec<Package> =
        on.into_iter().filter(is_own).map(|own| own.in_language(tag)).collect();
    packages.sort_by_key(|own| own.name.to_lowercase());
    let of_one = |package: Package| {
        let mut own = package.setup.contributions;
        own.retain(|own| own.place == Place::Tray);
        own.sort_by_key(|own| own.order);
        own.into_iter().map(move |own| Added {
            addon: package.id.clone(),
            contribution: own.id,
            title: own.title,
        })
    };
    let mut entries: Vec<Added> = packages.into_iter().flat_map(of_one).collect();
    if let Some(more @ 1..) = entries.len().checked_sub(MOST) {
        tracing::warn!("the tray menu leaves out {more} entries of add-ons");
        entries.truncate(MOST);
    }
    entries
}

/// `menu` with the entries of add-ons, as a group of their own before Quit.
pub fn beside(menu: &[MenuEntry], added: &[Added]) -> Vec<MenuEntry> {
    let mut menu = menu.to_vec();
    if added.is_empty() {
        return menu;
    }
    let quit = |entry: &MenuEntry| {
        matches!(entry, MenuEntry::Item(MenuItem { command: MenuCommand::Quit, .. }))
    };
    let at = menu.iter().position(quit).unwrap_or(menu.len());
    let items = added.iter().enumerate().map(|(index, own)| {
        MenuEntry::Item(MenuItem {
            command: MenuCommand::Added(index),
            label: menu_name(&own.title),
            icon: MenuIcon::Added,
            key: None,
            switch: None,
            enabled: true,
            primary: false,
        })
    });
    let group: Vec<MenuEntry> = items.chain([MenuEntry::Separator]).collect();
    menu.splice(at..at, group);
    menu
}

/// What the add-on called `from` says about an entry the user picked.
pub fn balloon(from: &str, text: &str, is_warning: bool) -> Balloon {
    let title = clip_utf16(from, MAX_BALLOON_TITLE_UNITS);
    Balloon { title, text: clip_utf16(text, MAX_BALLOON_TEXT_UNITS), is_warning }
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::Setup;
    use backspin_contract::place::Contribution;
    use bsp_model::control::PipelineStatus;
    use bsp_model::settings::Settings;

    use super::*;
    use crate::tray::TrayView;

    fn package(name: &str, contributions: Vec<Contribution>) -> Package {
        Package {
            id: name.to_lowercase(),
            name: name.to_owned(),
            setup: Setup { contributions, ..Setup::default() },
            ..Package::default()
        }
    }

    fn entry(id: &str, title: &str, order: i32) -> Contribution {
        Contribution { order, ..Contribution::new(id, Place::Tray, title) }
    }

    fn labels(menu: &[MenuEntry]) -> Vec<&str> {
        let mut labels = Vec::new();
        for entry in menu {
            labels.push(match entry {
                MenuEntry::Item(item) => item.label.as_str(),
                MenuEntry::Separator => "-",
            });
        }
        labels
    }

    /// Add-ons by their names, their entries by the order they give, and nothing of another place;
    /// in the user's language, before Quit, each with a command that names it.
    #[test]
    fn entries_of_add_ons_stand_together_before_quit() {
        let mut party = package("Party", vec![entry("on", "Start the party", 0)]);
        let words = [("contributions.on.title".to_owned(), "Party starten".to_owned())];
        party.translations.insert("de".to_owned(), words.into());
        let page = Contribution::new("page", Place::Page, "Page");
        let lamp = package("Lamp", vec![entry("off", "Off", 2), page, entry("on", "On", 1)]);

        let added = entries([&party, &lamp], "de");
        let own = |own: &Added| (own.addon.clone(), own.contribution.clone(), own.title.clone());
        let expected =
            [("lamp", "on", "On"), ("lamp", "off", "Off"), ("party", "on", "Party starten")];
        let expected = expected.map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()));
        assert_eq!(added.iter().map(own).collect::<Vec<_>>(), expected);

        let view = TrayView::new(&PipelineStatus::default(), &[], None, &Settings::default(), &[]);
        let before = labels(&view.menu);
        let menu = beside(&view.menu, &added);
        let [head @ .., quit] = before.as_slice() else { panic!("a menu ends with Quit") };
        let expected = [head, &["On", "Off", "Party starten", "-"], &[*quit]].concat();
        assert_eq!(labels(&menu), expected);
        let commands = menu.iter().filter_map(|entry| match entry {
            MenuEntry::Item(MenuItem { command: MenuCommand::Added(index), .. }) => Some(*index),
            _ => None,
        });
        assert_eq!(commands.collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(beside(&view.menu, &[]), view.menu, "without add-ons nothing is different");
    }

    #[test]
    fn the_menu_takes_no_more_than_it_can_show() {
        let many = (0..20).map(|at| entry(&format!("e{at}"), "Entry", at)).collect();
        assert_eq!(entries([&package("Many", many)], "en").len(), MOST);
    }
}
