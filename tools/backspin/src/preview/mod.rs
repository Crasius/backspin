//! `backspin preview`: the views of an add-on's tests and every building block of the SDK in a window
//! of its own, new on every save.
//!
//! - [`work`] is the other thread: a save, cargo, the views the tests hand over.
//! - [`desk`] is the window: what is chosen, and where everything stands. [`list`] names the views,
//!   [`board`] shows one in every state, [`inspector`] says of a node what its author wants to know.
//! - [`gallery`] answers for the building blocks with their own code, [`told`] says what a hand sends.
//!
//! **At rest nothing runs.** The window draws when a hand moves or the other thread wakes it.

mod board;
mod desk;
mod gallery;
mod inspector;
mod list;
#[cfg(test)]
mod tests;
mod told;
mod work;

use std::sync::Arc;
use std::sync::mpsc::channel;

use bsp_model::settings::Theme;
use bsp_model::time::QpcClock;
use egui::Vec2;

use crate::project::{self, Project};
use crate::{Result, say};
use desk::Desk;
use work::Work;

const TITLE: &str = "Backspin preview";
const SIZE: Vec2 = Vec2::new(1280.0, 800.0);
const LEAST: Vec2 = Vec2::new(900.0, 600.0);

/// Opens the window and stays until it is closed. Where no add-on is in reach it shows the gallery,
/// which stands behind the others too, so it is no add-on here when somebody names it.
pub(crate) fn preview(names: &[String], is_light: bool) -> Result {
    let sdk = project::sdk();
    let mut addons = match project::find(names, false) {
        Ok(own) => own,
        Err(_) if names.is_empty() => Vec::new(),
        Err(error) => return Err(error),
    };
    addons.retain(|own| own.package.id != gallery::ID);
    for own in &addons {
        own.sound()?;
    }
    let work = Work::of(&addons, sdk.as_deref())?;
    let (told, news) = channel();
    say("The preview is open. It shows every save; close it to end.");
    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size(SIZE)
        .with_min_inner_size(LEAST);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let theme = if is_light { Theme::Light } else { Theme::Dark };
    let authors = addons.iter().map(Project::author).collect();
    let pictures = sdk.as_deref().and_then(work::gallery_of);
    let opens = move |cc: &eframe::CreationContext<'_>| {
        let ctx = cc.egui_ctx.clone();
        ui_theme::theme::install(&ctx, theme, false);
        ui_widgets::install(&ctx);
        std::thread::spawn(move || work.runs(&told, &|| ctx.request_repaint()));
        let desk = Desk::new(authors, pictures, news, Arc::new(QpcClock), is_light);
        Ok(Box::new(Window(desk)) as Box<dyn eframe::App>)
    };
    eframe::run_native(TITLE, options, Box::new(opens)).map_err(|error| error.to_string())
}

struct Window(Desk);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.0.show(ui);
    }
}
