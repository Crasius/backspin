//! The sidebar's search (it filters across all pages from the same row definitions): while "Search
//! settings" holds a word, the area beside the sidebar shows every row of the table
//! ([`super`]) whose words hold every word of the query, in the pages' order, each group under
//! its page's and its own name. The rows are the pages' own rows, live: a switch found here
//! switches the setting, and About's Activity opens the activity log. A game page's rows show with
//! Open instead, since they belong to a game (Open shows the page and empties the search). The
//! sidebar keeps the pages that hold a result ([`pages`]). "Move clips" is on no page of the table's:
//! its result opens the storage's page that has it ([`finds_move`]).
//!
//! What add-ons have comes after them: their keys, live as on the page Keys, and what the shell
//! says of the add-ons themselves ([`crate::AddonRow`]) with Open.

use bsp_i18n::{Text, t, text};
use egui::Ui;
use ui_theme::theme::tokens;

use super::{GroupDef, RowDef};
use crate::page::{Action, AddonKey, Page, SettingsPage};
use crate::ui::card::{self, Words};
use crate::ui::{addon_keys, bind, controls, table};

const EMPTY_HINT: Text = text!("search.hint");

/// The pages that hold a row the `query` finds; every page while it is empty.
pub(crate) fn pages(page: &SettingsPage, query: &str) -> Vec<Page> {
    let Some(query) = table::normalized(query) else {
        return Page::ALL.to_vec();
    };
    Page::ALL
        .into_iter()
        .filter(|which| {
            let has_key =
                *which == Page::Keys && page.addon_keys.all.iter().any(|own| is_key(own, &query));
            has_key
                || table::GROUPS.iter().filter(|group| group.page == *which).any(|group| {
                    group.rows.iter().any(|row| table::matches(page, group, row, &query))
                })
        })
        .collect()
}

/// Whether every word of `query` stands in `words`, which are in lower case.
fn holds(words: &str, query: &str) -> bool {
    query.split_whitespace().all(|word| words.contains(word))
}

/// Whether the query finds the key of an add-on: by what it does, whose it is, and as the keys of
/// Backspin's own by their group and page.
fn is_key(own: &AddonKey, query: &str) -> bool {
    let (title, page) = (addon_keys::TITLE, Page::Keys.title());
    let places = [title.get(), title.source(), page.get(), page.source()].join(" ");
    holds(&format!("{} {} {places}", own.label, own.addon).to_lowercase(), query)
}

/// Whether the `query` finds something the shell said of an add-on.
pub(crate) fn finds_addons(page: &SettingsPage, query: &str) -> bool {
    table::normalized(query)
        .is_some_and(|query| page.addon_keys.rows.iter().any(|row| holds(&row.words, &query)))
}

/// Whether the `query` finds "Move clips" (module doc).
pub(crate) fn finds_move(page: &SettingsPage, query: &str) -> bool {
    let row = table::MOVE_CLIPS.rows.first();
    table::normalized(query)
        .zip(row)
        .is_some_and(|(query, row)| table::matches(page, &table::MOVE_CLIPS, row, &query))
}

/// The page head's title while the search holds a word.
pub(crate) const TITLE: Text = text!("search.title");

/// The results of `query` (trimmed and in lower case, not empty), under the page head that says
/// [`TITLE`].
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, query: &str, now: f64) {
    let mut found = false;
    for group in table::GROUPS.iter().chain([&table::MOVE_CLIPS]) {
        let rows: Vec<&RowDef> =
            group.rows.iter().filter(|row| table::matches(page, group, row, query)).collect();
        if rows.is_empty() {
            continue;
        }
        if found {
            ui.add_space(crate::ui::LINE_GAP);
        }
        found = true;
        let title = if rows.iter().any(|row| row.id == table::RowId::Move) {
            group.title.get().to_owned()
        } else {
            format!("{}, {}", group.page.label(), group.title.get())
        };
        card::group(ui, &title, None, |ui, card| {
            for row in rows {
                if group.per_game {
                    open_row(ui, page, card, group, row);
                } else {
                    bind::row(ui, page, card, row, now);
                }
            }
        });
    }
    let has_keys = page.addon_keys.all.iter().any(|own| is_key(own, query));
    if has_keys {
        if found {
            ui.add_space(crate::ui::LINE_GAP);
        }
        let title = format!("{}, {}", Page::Keys.label(), addon_keys::TITLE.get());
        addon_keys::group(ui, page, &title, |own| is_key(own, query));
    }
    let has_rows = finds_addons(page, query);
    if has_rows {
        if found || has_keys {
            ui.add_space(crate::ui::LINE_GAP);
        }
        addons(ui, page, query);
    }
    if !(found || has_keys || has_rows) {
        card::card(ui, None, |ui, card| {
            let words = t!("search.none", query);
            card.row(
                ui,
                Words::new(&words, Some(EMPTY_HINT.get())),
                tokens::SETTINGS_ROW,
                |_, _| (),
            );
        });
    }
}

/// What the shell said of add-ons, as far as the query finds it.
fn addons(ui: &mut Ui, page: &mut SettingsPage, query: &str) {
    let title = addon_keys::TITLE.get();
    let mut opened = None;
    card::group(ui, title, None, |ui, card| {
        for (at, row) in page.addon_keys.rows.iter().enumerate() {
            if !holds(&row.words, query) {
                continue;
            }
            let words = Words::new(&row.label, Some(&row.hint));
            let named = t!("search.open", page = title, row = &row.label);
            // An add-on and a page of its own may have one name.
            let open = ui.push_id(at, |ui| {
                card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| {
                    controls::button(ui, t!("button.open"), &named)
                })
            });
            if open.inner {
                opened = Some(at);
            }
        }
    });
    if let Some(at) = opened {
        page.request(Action::OpenAddon(at));
    }
}

fn open_row(
    ui: &mut Ui,
    page: &mut SettingsPage,
    card: &mut card::Card,
    group: &GroupDef,
    row: &RowDef,
) {
    let label = row.label.text(page).into_owned();
    let hint = row.hint.map(|hint| hint.text(page).into_owned());
    let to = group.page;
    let words = Words::new(&label, hint.as_deref());
    let open = card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| {
        controls::button(ui, t!("button.open"), &t!("search.open", page = to.label(), row = &label))
    });
    if open {
        page.request(Action::Open(to));
    }
}
