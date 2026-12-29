//! What of add-ons the settings' search finds ([`ui_settings::AddonRow`]): every add-on by its name,
//! and of those that are on their settings and their pages in the settings. Their keys are the
//! page Keys' own rows (`super::keys`).

use backspin_contract::link::AddonState;
use backspin_contract::place::Place;
use bsp_i18n::t;
use egui::Context;
use ui_settings::AddonRow;

use super::open_page;
use crate::app::nav::{Move, Page};
use crate::app::{App, actions};

/// Where each row leads: the add-on and the page of its own, none for the add-on's page in the app.
#[derive(Default)]
pub struct Found(Vec<(String, Option<String>)>);

/// Tells the settings what there is to find when the add-ons are new.
pub fn follow(app: &mut App, is_new: bool) {
    if !is_new {
        return;
    }
    let mut rows = Vec::new();
    app.host.found.0.clear();
    for addon in app.host.places.addons().iter() {
        for (row, page) in of(addon) {
            rows.push(row);
            app.host.found.0.push((addon.package.id.clone(), page));
        }
    }
    app.settings.set_addon_rows(rows);
}

/// The rows of `addon`, each with the page of its own it leads to.
fn of(addon: &AddonState) -> Vec<(AddonRow, Option<String>)> {
    let row = |label: &str, hint: &str, words: &[&str]| AddonRow {
        label: label.to_owned(),
        hint: hint.to_owned(),
        words: words.join(" ").to_lowercase(),
    };
    let package = &addon.package;
    let name = package.name.as_str();
    let mut rows = vec![(row(name, &package.description, &[name]), None)];
    if !addon.is_on {
        return rows;
    }
    for own in package.setup.settings.iter().filter(|own| !own.is_hidden) {
        rows.push((row(&own.label, name, &[&own.label, &own.hint, &own.group]), None));
    }
    for page in package.setup.contributions.iter().filter(|own| own.place == Place::Settings) {
        let is_named = !page.title.is_empty() && page.title != name;
        let (label, hint) =
            if is_named { (page.title.as_str(), name) } else { (name, t!("addon.settings")) };
        rows.push((row(label, hint, &[label, name]), Some(page.id.clone())));
    }
    rows
}

/// Opens what the row `at` leads to, and empties the search.
pub fn open(app: &mut App, ctx: &Context, at: usize) {
    let Some((addon, page)) = app.host.found.0.get(at).cloned() else { return };
    app.settings_query.clear();
    if let Some(page) = page {
        return open_page(app, ctx, (&addon, &page));
    }
    let slot = app.host.slot(&addon, "");
    actions::navigate(app, ctx, Move::Open(Page::OneAddon(slot)));
}
