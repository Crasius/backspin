//! The entries of add-ons in the tray's menu (`Place::Tray` of the contract).
//!
//! They come from the packages that are on, so the menu has them without the add-on host, which
//! starts when the user picks one ([`crate::host`]). They stand together before Quit, merged by the
//! groups they name as everywhere in the app (`bsp_groups`). What an entry has to say while no
//! window of Backspin is open comes as a balloon of the icon ([`balloon`]).
//!
//! **A group opens in the menu's place** ([`Pages`]), with a line on top that leads back. A second
//! window beside the menu would have to share the activation and the announcement that keep
//! Windows' overflow flyout open (`crate::platform`, menu), and there is no sure place for it beside
//! a menu that opens at the edge of the screen.
//!
//! The menu does not scroll, so a page has at most [`MOST`] lines of add-ons (our own bound). What
//! is more stands on a page of its own behind the last line, "More".

use std::collections::VecDeque;

use backspin_contract::group::Known;
use backspin_contract::limits::budget::Share;
use backspin_contract::link::Whose;
use backspin_contract::package::Package;
use backspin_contract::place::{Contribution, Place};
use bsp_groups::{Own, Row};
use bsp_i18n::t;

use super::{
    Balloon, Does, MAX_BALLOON_TEXT_UNITS, MAX_BALLOON_TITLE_UNITS, MenuCommand, MenuEntry,
    MenuIcon, MenuItem, clip_utf16, menu_name,
};

/// How many lines of add-ons a page has at most.
pub const MOST: usize = 12;

/// An entry of an add-on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub whose: Whose,
    /// What the user reads.
    pub title: String,
}

/// What the add-ons `on` put into the menu, each with its stamp (`bsp_store::packages`), in the
/// language `tag`.
pub fn entries<'a>(on: impl IntoIterator<Item = (&'a Package, u64)>, tag: &str) -> Vec<Row<Added>> {
    let is_own = |own: &&Contribution| own.place == Place::Tray;
    let has_own =
        |(package, _): &(&Package, u64)| package.setup.contributions.iter().any(|own| is_own(&own));
    let on = on.into_iter().filter(has_own);
    let mut packages: Vec<(Package, u64)> =
        on.map(|(own, stamp)| (own.in_language(tag), stamp)).collect();
    packages.sort_by_key(|(own, _)| own.name.to_lowercase());
    let own = packages.iter().flat_map(|(package, stamp)| {
        let own = package.setup.contributions.iter().filter(is_own);
        own.map(move |own| (package, *stamp, own))
    });
    let merged = bsp_groups::merge(own.map(|(package, stamp, own)| Own {
        addon: &package.id,
        addon_name: &package.name,
        order: own.order,
        group: own.group.as_ref(),
        can_stand_alone: !own.alone.is_empty(),
        size: Share::new(1, own.title.len() + own.alone.len()),
        levels: 0,
        what: Some((package, stamp, own)),
    }));
    for left in &merged.left_out {
        tracing::warn!(addon = left.addon, why = left.why, "an entry or its group is left out");
    }
    merged.rest().into_iter().map(called).collect()
}

/// `row` with the words its entries have where they stand.
fn called(row: Row<(&Package, u64, &Contribution)>) -> Row<Added> {
    match row {
        Row::One { what: (package, stamp, own), is_alone } => {
            let stands_alone = is_alone && !own.alone.is_empty();
            let title = if stands_alone { &own.alone } else { &own.title };
            let (addon, contribution) = (package.id.clone(), own.id.clone());
            let whose = Whose { addon, stamp, contribution, ..Whose::default() };
            Row::One { what: Added { whose, title: title.clone() }, is_alone }
        }
        Row::Group { key, word, icon, rows } => {
            let rows = rows.into_iter().map(called).collect();
            Row::Group { key, word, icon, rows }
        }
    }
}

/// The menu and the pages its lines open, as they were when the user opened it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pages {
    /// The menu itself, then each other page.
    all: Vec<Vec<MenuEntry>>,
    /// Which of them stands.
    here: usize,
    /// What [`MenuCommand::Added`] counts through.
    entries: Vec<Added>,
}

impl Pages {
    /// `menu` with the entries of add-ons, as a part of their own before Quit.
    pub fn new(menu: &[MenuEntry], added: &[Row<Added>]) -> Self {
        let mut pages = Self { all: vec![menu.to_vec()], here: 0, entries: Vec::new() };
        if added.is_empty() {
            return pages;
        }
        let mut open = VecDeque::new();
        let mut lines = pages.lines((0, added), &mut open);
        lines.push(MenuEntry::Separator);
        let at = menu.iter().position(MenuEntry::is_quit).unwrap_or(menu.len());
        if let Some(own) = pages.all.first_mut() {
            own.splice(at..at, lines);
        }
        while let Some((at, rows)) = open.pop_front() {
            let lines = pages.lines((at, rows), &mut open);
            if let Some(page) = pages.all.get_mut(at) {
                page.extend(lines);
            }
        }
        pages
    }

    /// The lines of the page that stands.
    pub fn here(&self) -> &[MenuEntry] {
        self.all.get(self.here).map(Vec::as_slice).unwrap_or_default()
    }

    /// Lets page `to` stand, which a line of this menu opens or leads back to. Returns the one that
    /// stood before.
    pub fn turn(&mut self, to: usize) -> usize {
        std::mem::replace(&mut self.here, to)
    }

    /// The entry [`MenuCommand::Added`] names.
    pub fn into_entry(self, index: usize) -> Option<Added> {
        self.entries.into_iter().nth(index)
    }

    /// The lines of `rows` on the page `at`. What one of them opens is a page of its own, whose rows
    /// go behind those that are `open` already.
    fn lines<'r>(
        &mut self,
        (at, rows): (usize, &'r [Row<Added>]),
        open: &mut VecDeque<(usize, &'r [Row<Added>])>,
    ) -> Vec<MenuEntry> {
        let count = if rows.len() > MOST { MOST - 1 } else { rows.len() };
        let (shown, more) = rows.split_at(count);
        let mut lines = Vec::with_capacity(count + 1);
        for row in shown {
            let line = match row {
                Row::One { what, .. } => {
                    let command = MenuCommand::Added(self.entries.len());
                    self.entries.push(what.clone());
                    line(Does::Runs(command), &what.title, MenuIcon::Added)
                }
                Row::Group { key, word, rows, .. } => {
                    let known = Known::ALL.into_iter().find(|known| known.key() == key);
                    open.push_back((self.all.len(), rows));
                    self.opens(word, MenuIcon::Group(known), at)
                }
            };
            lines.push(MenuEntry::Item(line));
        }
        if !more.is_empty() {
            open.push_back((self.all.len(), more));
            lines.push(MenuEntry::Item(self.opens(t!("tray.more"), MenuIcon::More, at)));
        }
        lines
    }

    /// The line on the page `from` that opens the next one, which has only its head yet.
    fn opens(&mut self, word: &str, icon: MenuIcon, from: usize) -> MenuItem {
        let back = MenuItem { primary: true, ..line(Does::Back(from), word, MenuIcon::Back) };
        self.all.push(vec![MenuEntry::Item(back), MenuEntry::Separator]);
        line(Does::Opens(self.all.len() - 1), word, icon)
    }
}

fn line(does: Does, label: &str, icon: MenuIcon) -> MenuItem {
    let label = menu_name(label);
    MenuItem { does, label, icon, key: None, switch: None, enabled: true, primary: false }
}

/// What the add-on called `from` says about an entry the user picked.
pub fn balloon(from: &str, text: &str, is_warning: bool) -> Balloon {
    let title = clip_utf16(from, MAX_BALLOON_TITLE_UNITS);
    Balloon { title, text: clip_utf16(text, MAX_BALLOON_TEXT_UNITS), is_warning }
}

#[cfg(test)]
mod tests {
    use backspin_contract::group::{Group, Step};
    use backspin_contract::package::Setup;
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

    /// An add-on with one entry in the group `of`, which says `alone` where no other is there.
    fn within(of: Known, name: &str, alone: &str) -> Package {
        let group = Some(Group(vec![Step { key: of.key().to_owned(), ..Step::default() }]));
        package(name, vec![Contribution { group, alone: alone.to_owned(), ..entry("up", name, 0) }])
    }

    fn own_menu() -> Vec<MenuEntry> {
        TrayView::new(&PipelineStatus::default(), &[], None, &Settings::default(), &[]).menu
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

    /// What the lines of the page that stands say between the app's own and Quit.
    fn added(pages: &Pages) -> Vec<&str> {
        let own = own_menu();
        let count = pages.here().len() - own.len();
        labels(pages.here()).into_iter().skip(own.len() - 1).take(count).collect()
    }

    /// What the line called `label` does.
    fn does(pages: &Pages, label: &str) -> Does {
        let is_it =
            |entry: &&MenuEntry| matches!(entry, MenuEntry::Item(own) if own.label == label);
        match pages.here().iter().find(is_it) {
            Some(MenuEntry::Item(own)) => own.does,
            _ => panic!("no {label} in {:?}", labels(pages.here())),
        }
    }

    fn turn(pages: &mut Pages, label: &str) {
        let (Does::Opens(page) | Does::Back(page)) = does(pages, label) else {
            panic!("{label} opens no page")
        };
        pages.turn(page);
    }

    /// The add-on and the entry that a pick of `label` runs.
    fn picked(pages: &Pages, label: &str) -> [String; 2] {
        let Does::Runs(MenuCommand::Added(index)) = does(pages, label) else {
            panic!("{label} runs no add-on")
        };
        let own = pages.clone().into_entry(index).unwrap();
        [own.whose.addon, own.whose.contribution]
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

        let menu = own_menu();
        let pages = Pages::new(&menu, &entries([(&party, 1), (&lamp, 2)], "de"));
        let own = labels(&menu);
        let [head @ .., quit] = own.as_slice() else { panic!("a menu ends with Quit") };
        let expected = [head, &["On", "Off", "Party starten", "-"], &[*quit]].concat();
        assert_eq!(labels(pages.here()), expected);
        assert_eq!(picked(&pages, "On"), ["lamp", "on"]);
        assert_eq!(picked(&pages, "Off"), ["lamp", "off"]);
        assert_eq!(picked(&pages, "Party starten"), ["party", "on"]);
        assert_eq!(Pages::new(&menu, &[]).here(), menu, "without add-ons nothing is different");
    }

    /// Three storages that do not know each other: one line, which opens them in the menu's place;
    /// every pick goes to the one it names. It needs nothing but the packages, so it is there
    /// without the app and without the add-on host.
    #[test]
    fn a_group_of_several_add_ons_is_one_line_that_opens_a_page() {
        let three = [
            within(Known::Uploads, "Backblaze", "Upload to Backblaze"),
            within(Known::Uploads, "NAS", "Copy to the NAS"),
            within(Known::Uploads, "Cloud", "Upload to the cloud"),
        ];
        let lamp = package("Lamp", vec![entry("off", "Lamp off", 0)]);
        let on = [&three[0], &lamp, &three[1], &three[2]];
        let mut pages = Pages::new(&own_menu(), &entries(on.map(|own| (own, 0)), "en"));
        assert_eq!(added(&pages), ["Uploads", "Lamp off", "-"], "where the first of them stands");
        let menu = pages.here().to_vec();

        turn(&mut pages, "Uploads");
        assert_eq!(labels(pages.here()), ["Uploads", "-", "Backblaze", "Cloud", "NAS"]);
        for (label, addon) in [("Backblaze", "backblaze"), ("Cloud", "cloud"), ("NAS", "nas")] {
            assert_eq!(picked(&pages, label), [addon, "up"]);
        }
        turn(&mut pages, "Uploads");
        assert_eq!(pages.here(), menu, "the way back leads to the menu as it was");
        assert_eq!(picked(&pages, "Lamp off"), ["lamp", "off"]);

        // Two of them switched off: the last one says it all itself.
        let pages = Pages::new(&own_menu(), &entries([(&lamp, 0), (&three[1], 0)], "en"));
        assert_eq!(added(&pages), ["Lamp off", "Copy to the NAS", "-"]);
    }

    /// Backspin's own words for a group come in the language in use, whatever the add-ons say.
    #[test]
    fn a_group_backspin_knows_reads_in_the_language_in_use() {
        bsp_i18n::set_language(bsp_i18n::Language::of_tag("de").unwrap());
        let two = [within(Known::Export, "YouTube", ""), within(Known::Export, "Discord", "")];
        let pages = Pages::new(&own_menu(), &entries(two.iter().map(|own| (own, 0)), "de"));
        assert_eq!(added(&pages), ["Exportieren", "-"]);
    }

    /// The menu does not scroll: what is more than a page takes stands behind its last line, and
    /// nothing is lost.
    #[test]
    fn what_is_too_much_for_a_page_stands_under_more() {
        let many = (0..30).map(|at| entry(&format!("e{at}"), &format!("Entry {at}"), at)).collect();
        let mut pages = Pages::new(&own_menu(), &entries([(&package("Many", many), 0)], "en"));
        let mut found = Vec::new();
        for from in [own_menu().len() - 1, 2, 2] {
            let page = labels(pages.here());
            let page: Vec<&str> = page.into_iter().skip(from).filter(|own| *own != "-").collect();
            assert!(page.len() <= MOST + 1, "{page:?}");
            found.extend(
                page.iter().filter(|own| own.starts_with("Entry")).map(|&own| own.to_owned()),
            );
            if page.contains(&"More") {
                let is_page = |entry: &MenuEntry| match entry {
                    MenuEntry::Item(MenuItem { does: Does::Opens(page), .. }) => Some(*page),
                    _ => None,
                };
                let next = pages.here().iter().find_map(is_page).unwrap();
                pages.turn(next);
            }
        }
        let all: Vec<String> = (0..30).map(|at| format!("Entry {at}")).collect();
        assert_eq!(found, all);
        assert_eq!(picked(&pages, "Entry 29"), ["many", "e29"]);
    }

    /// Regression: each "More" was made within the one before it, on the thread of the recorder's
    /// window, however many there were. One add-on alone never gets that many lines now.
    #[test]
    fn thousands_of_entries_neither_nest_the_pages_nor_take_the_others_place() {
        let what = |at: usize| {
            let whose = Whose { contribution: at.to_string(), ..Whose::default() };
            Row::One { what: Added { whose, title: format!("Entry {at}") }, is_alone: true }
        };
        let rows: Vec<_> = (0..100_000).map(what).collect();
        let small = std::thread::Builder::new().stack_size(256 << 10);
        let pages = small.spawn(move || Pages::new(&own_menu(), &rows)).unwrap().join().unwrap();
        assert_eq!(pages.entries.len(), 100_000);
        assert_eq!(pages.all.len(), 100_000_usize.div_ceil(MOST - 1));
        assert_eq!(pages.entries.last().unwrap().title, "Entry 99999");

        let many = (0..5_000).map(|at| entry(&format!("e{at}"), "Entry", at)).collect();
        let (many, last) = (package("A lot", many), package("Last", vec![entry("on", "On", 0)]));
        let rows = entries([(&many, 0), (&last, 0)], "en");
        assert_eq!(rows.len(), 501, "as much as one add-on may have, and the other one");
        assert!(matches!(rows.last(), Some(Row::One { what, .. }) if what.title == "On"));
    }
}
