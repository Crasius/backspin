//! "Uninstall" on the Add-ons page (`super::list`): the question, and what a yes does.
//!
//! - **The question** says how many clips live only at the add-on's storage, since those play no
//!   more without it, and which add-ons rest without it. Nothing is deleted there, and the add-on's
//!   settings and keys stay on this PC for a later install.
//! - **A yes** has the host switch the add-on off and take its package off this PC
//!   (`bsp_store::packages::uninstall`). Once the host's list is without it, it is off the page and
//!   the sidebar, and a toast says so; a package that does not go stays as it is, and the toast
//!   says why. The recorder goes on as it is.

use backspin_contract::link::ToHost;
use bsp_i18n::t;
use bsp_store::library::view::storage_by_target;
use bsp_store::packages::groups::only_there as only_copies;
use bsp_store::packages::name_in_sidecars;
use egui::{Context, Id};
use ui_theme::toasts::{ToastAction, WaysOut};
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use super::others;
use crate::app::App;
use crate::app::nav::Page;

/// What is being uninstalled.
#[derive(Default)]
pub struct Uninstalls {
    asking: Option<Asking>,
    /// The add-ons the host was told to take out and still lists, each with its name.
    going: Vec<(String, String)>,
}

/// The question that stands.
struct Asking {
    id: String,
    name: String,
    lines: Vec<String>,
    is_new: bool,
}

impl Uninstalls {
    /// Whether the question stands over the page.
    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    /// Takes out what the host said of the add-on `id` when it was to go: its name.
    pub fn take_failed(&mut self, id: &str) -> Option<String> {
        let at = self.going.iter().position(|(own, _)| own == id)?;
        Some(self.going.remove(at).1)
    }

    /// The host is gone, and nobody hears of what it was doing.
    pub fn forget(&mut self) {
        self.going.clear();
    }
}

/// Asks about the add-on `id`.
pub fn ask(app: &mut App, id: &str) {
    let addons = app.host.places.addons();
    let Some(addon) = addons.iter().find(|own| own.package.id == id) else { return };
    let library = &app.library;
    let there = name_in_sidecars(id);
    let only_there: u32 = storage_by_target(library.entries(), |entry| library.is_here(entry.id))
        .iter()
        .filter(|place| place.addon.as_str() == there)
        .map(|place| place.only_there.count)
        .sum();
    let alone = (only_there > 0).then(|| only_copies(only_there));
    // The setup has only what came with Backspin.
    let comes_back = addon.is_ours && app.host.setup.is_some();
    let stays =
        if comes_back { t!("uninstall.stays") } else { t!("uninstall.stays_without_setup") };
    let rests = others::rest_without(&addons, id);
    let lines = alone.into_iter().chain(rests).chain([stays.to_owned()]).collect();
    let (id, name) = (id.to_owned(), addon.package.name.clone());
    app.host.uninstalls.asking = Some(Asking { id, name, lines, is_new: true });
}

/// Draws the question while one stands, and carries out a yes.
pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut asking) = app.host.uninstalls.asking.take() else { return };
    let title = t!("uninstall.title", name = &asking.name);
    let question = Question {
        id: Id::unique("uninstall add-on question"),
        title: &title,
        lines: &asking.lines.iter().map(String::as_str).collect::<Vec<_>>(),
        yes: t!("addons.uninstall"),
        is_destructive: true,
        focus: Focus::No,
        is_new: asking.is_new,
    };
    match dialog::ask(ctx, &question) {
        Answer::Open => {
            asking.is_new = false;
            app.host.uninstalls.asking = Some(asking);
        }
        Answer::Yes => {
            app.host.places.send(ToHost::Remove { addon: asking.id.clone() });
            app.host.uninstalls.going.push((asking.id, asking.name));
            ctx.request_repaint();
        }
        Answer::No => {}
    }
}

/// Every pass: says which of them are gone.
pub fn follow(app: &mut App, now: f64) {
    if app.host.uninstalls.going.is_empty() || !app.host.places.is_known() {
        return;
    }
    let addons = app.host.places.addons();
    let is_there = |id: &str| addons.iter().any(|own| own.package.id == id);
    let going = std::mem::take(&mut app.host.uninstalls.going);
    let (going, gone) = going.into_iter().partition(|(id, _)| is_there(id));
    app.host.uninstalls.going = going;
    for (id, name) in gone {
        let host = &app.host;
        app.history.forget(|page| match page {
            Page::OwnSettings(slot) | Page::OneAddon(slot) => host.name_of(*slot).0 == id,
            _ => false,
        });
        app.toasts.success(now, t!("uninstall.done", name), None);
    }
}

/// The toast of an add-on that did not go, for the reason `why`.
pub fn failed(app: &mut App, now: f64, (name, why): (&str, &str)) {
    let sentence = t!("uninstall.failed", name, error = why);
    let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), sentence.clone()));
    app.toasts.error(now, sentence, ways);
}
