//! "Uninstall" on the Add-ons page (`super::list`): the question, and what a yes does.
//!
//! - **The question** says how many clips live only at the add-on's targets, since those play no
//!   more without it. Nothing is deleted there, and the add-on's settings and keys stay on this PC
//!   for a later install.
//! - **A yes** uninstalls the package beside the app (`bsp_store::addons::uninstall`), switches the
//!   add-on off, which ends its program wherever it was started, and takes it off the page. The
//!   recorder goes on as it is. What Windows still holds of the package goes at the app's next
//!   start (`bsp_store::addons::sweep`).

use bsp_i18n::t;
use bsp_model::addon::AddonId;
use bsp_store::library::view::storage_by_target;
use egui::{Context, Id};
use ui_theme::toasts::{ToastAction, WaysOut};
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use crate::app::App;

/// The question that stands.
pub struct Asking {
    /// The add-on's place in the host's list, which stays while the question stands.
    at: usize,
    name: String,
    lines: Vec<String>,
    is_new: bool,
}

/// Asks about the add-on at `at` of the host's list.
pub fn ask(app: &mut App, at: usize) {
    let Some(found) = app.addons.listed().get(at) else { return };
    let id = found.id().map(str::to_owned);
    let name = super::list::name_of(found);
    let library = &app.library;
    let only_there: u32 = storage_by_target(library.entries(), |entry| library.is_here(entry.id))
        .iter()
        .filter(|place| Some(place.addon.as_str()) == id.as_deref())
        .map(|place| place.only_there.count)
        .sum();
    let alone = (only_there > 0).then(|| t!("uninstall.only_there", count = only_there));
    let lines = alone.into_iter().chain([t!("uninstall.stays").to_owned()]).collect();
    app.addons_kept.uninstalling = Some(Asking { at, name, lines, is_new: true });
}

/// Draws the question while one stands, and carries out a yes.
pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut asking) = app.addons_kept.uninstalling.take() else { return };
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
            app.addons_kept.uninstalling = Some(asking);
        }
        Answer::Yes => uninstall(app, ctx, &asking),
        Answer::No => {}
    }
}

fn uninstall(app: &mut App, ctx: &Context, asking: &Asking) {
    let now = ctx.input(|input| input.time);
    match app.addons.uninstall(asking.at) {
        Ok(gone) => {
            app.history.forget_addon(asking.at);
            if let Some(id) = gone.id().and_then(AddonId::new) {
                app.settings.set_addon(id, false, now);
            }
            app.addons.follow(&app.settings.settings().addons);
            app.background.spawner().spawn(move || bsp_store::addons::sweep_package(&gone.folder));
            app.toasts.success(now, t!("uninstall.done", name = &asking.name), None);
        }
        Err(error) => {
            let sentence = t!("uninstall.failed", name = &asking.name, error = error.to_string());
            let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), sentence.clone()));
            app.toasts.error(now, sentence, ways);
        }
    }
}
