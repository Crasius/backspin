//! The pages of the setup's window (module `ui`): the dialog's parts of `ui-widgets` (title,
//! lines, foot) and the settings card with its rows, on the page colour, 24 in from the window's
//! edges. Each page has one primary action at the foot's right end; Uninstall, the destructive
//! one, stands apart at the left end of the maintenance page's foot and asks first.

use egui::{Align, Layout, Margin, Ui, UiBuilder, Vec2, vec2};
use ui_theme::theme::{self, tokens};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field::text_field;
use ui_widgets::controls::slider::progress_bar;
use ui_widgets::controls::toggles::{switch, switch_disabled};
use ui_widgets::layout::{dialog, panel};

use super::{Page, Setup, Work};
use crate::install::Progress;

/// The window's size (our own: the card of three add-ons and the foot without scrolling).
pub const SIZE: Vec2 = vec2(560.0, 600.0);
/// The padding around a page.
const PAD: i8 = 24;
/// The folder field's width in its row.
const FIELD_WIDTH: f32 = 330.0;

/// Draws the current page into `ui` and acts on its buttons.
pub fn show(setup: &mut Setup, ui: &mut Ui) {
    setup.receive();
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(ui.max_rect(), 0, palette.frame);
    let inner = ui.max_rect() - Margin::same(PAD);
    let mut page =
        ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    page.spacing_mut().item_spacing = vec2(0.0, 0.0);
    match setup.page.clone() {
        Page::Loading => {
            dialog::title(&mut page, "Backspin Setup");
            dialog::text(&mut page, "Reading the setup…");
        }
        Page::Broken(reason) => broken(setup, &mut page, &reason),
        Page::Choose => choose(setup, &mut page),
        Page::ConfirmUninstall => confirm_uninstall(setup, &mut page),
        Page::Working(work, progress) => working(&mut page, work, progress),
        Page::Done(work) => done(setup, &mut page, work),
        Page::Failed(work, reason) => failed(setup, &mut page, work, &reason),
    }
}

fn broken(setup: &mut Setup, ui: &mut Ui, reason: &str) {
    dialog::title(ui, "This setup cannot install");
    dialog::text(ui, reason);
    dialog::text(ui, "Download the setup again.");
    if foot_close(ui) {
        setup.wants_close = true;
    }
}

fn choose(setup: &mut Setup, ui: &mut Ui) {
    let version = env!("CARGO_PKG_VERSION");
    let existing = setup.existing().cloned();
    match &existing {
        None => {
            dialog::title(ui, "Install Backspin");
            dialog::text(ui, &format!("Version {version}, for your Windows account only."));
        }
        Some(found) => {
            dialog::title(ui, "Backspin is installed");
            let installed = found.version.as_deref().unwrap_or("unknown");
            let line = if installed == version {
                format!("Version {version}. Switch add-ons on or off and apply.")
            } else {
                format!("Version {installed}. Apply updates it to {version}.")
            };
            dialog::text(ui, &line);
        }
    }
    dialog::gap(ui);
    panel::card(ui, None, |ui, rows| {
        if let Some(found) = &existing {
            let folder = found.dir.display().to_string();
            rows.setting(ui, ("Folder", Some(&folder)), |_| {});
        } else {
            rows.setting(ui, ("Folder", None), |ui| {
                let size = vec2(FIELD_WIDTH.min(ui.available_width()), tokens::FIELD_HEIGHT);
                text_field(ui, &mut setup.dir_text, ("Install folder", "Install folder"), size);
            });
        }
    });
    dialog::gap(ui);
    addons_card(setup, ui);
    let is_installed = existing.is_some();
    let (apply, uninstall) = dialog::foot(ui, |ui| {
        let words = if is_installed { "Apply" } else { "Install" };
        let enabled = !setup.dir_text.trim().is_empty();
        let apply = ui.add_enabled_ui(enabled, |ui| Button::primary(words).show(ui)).inner;
        let uninstall = is_installed
            && ui
                .with_layout(Layout::left_to_right(Align::Center), |ui| {
                    Button::danger("Uninstall").outlined().show(ui)
                })
                .inner
                .clicked();
        (apply.clicked(), uninstall)
    });
    if apply {
        setup.start_install();
    } else if uninstall {
        setup.page = Page::ConfirmUninstall;
    }
}

fn addons_card(setup: &mut Setup, ui: &mut Ui) {
    panel::card(ui, Some("What to install"), |ui, rows| {
        rows.setting(ui, ("Backspin", Some("The recorder and the app. Always installed.")), |ui| {
            switch_disabled(ui, true, "Backspin");
        });
        for row in &mut setup.rows {
            let (name, line) = (row.package.name.clone(), row.package.line.clone());
            rows.setting(ui, (&name, Some(&line)), |ui| {
                switch(ui, &mut row.is_on, &name);
            });
        }
    });
}

fn confirm_uninstall(setup: &mut Setup, ui: &mut Ui) {
    let folder = setup.existing().map(|found| found.dir.display().to_string()).unwrap_or_default();
    dialog::title(ui, "Uninstall Backspin?");
    dialog::text(ui, &format!("Removes the programs and add-ons from {folder}."));
    dialog::text(ui, "Your clips, your library and your settings stay.");
    let (yes, no) = dialog::foot(ui, |ui| {
        let yes = Button::danger("Uninstall").show(ui).clicked();
        let no = Button::secondary("Cancel").show(ui).clicked();
        (yes, no)
    });
    if yes {
        setup.start_uninstall();
    } else if no {
        if setup.asked_uninstall {
            setup.wants_close = true;
        } else {
            setup.page = Page::Choose;
        }
    }
}

fn done(setup: &mut Setup, ui: &mut Ui, work: Work) {
    if work == Work::Uninstall {
        dialog::title(ui, "Backspin was removed");
        dialog::text(ui, "Your clips, your library and your settings are still there.");
        if foot_close(ui) {
            setup.wants_close = true;
        }
        return;
    }
    let title = if work == Work::Install { "Backspin is installed" } else { "Changes applied" };
    dialog::title(ui, title);
    dialog::text(ui, "Find Backspin in the Start menu.");
    let (start, close) = dialog::foot(ui, |ui| {
        let start = Button::primary("Start Backspin").show(ui).clicked();
        let close = Button::secondary("Close").show(ui).clicked();
        (start, close)
    });
    if start {
        setup.start_app();
    } else if close {
        setup.wants_close = true;
    }
}

fn failed(setup: &mut Setup, ui: &mut Ui, work: Work, reason: &str) {
    let title = match work {
        Work::Uninstall => "Backspin could not be removed",
        Work::Install | Work::Change => "The setup could not finish",
    };
    dialog::title(ui, title);
    dialog::text(ui, reason);
    let (back, close) = dialog::foot(ui, |ui| {
        let back = Button::primary("Back").show(ui).clicked();
        let close = Button::secondary("Close").show(ui).clicked();
        (back, close)
    });
    if back {
        setup.page = Page::Choose;
    } else if close {
        setup.wants_close = true;
    }
}

fn working(ui: &mut Ui, work: Work, progress: Progress) {
    let title = match work {
        Work::Install => "Installing Backspin",
        Work::Change => "Applying changes",
        Work::Uninstall => "Removing Backspin",
    };
    let (step, fraction) = match progress {
        Progress::Stopping => ("Closing Backspin…", None),
        Progress::Copying(fraction) => ("Copying files…", Some(fraction)),
        Progress::Finishing => ("Finishing…", None),
    };
    dialog::title(ui, title);
    dialog::text(ui, step);
    dialog::gap(ui);
    let width = ui.available_width();
    progress_bar(ui, fraction, width, title);
}

/// A foot with Close alone; whether it was clicked.
fn foot_close(ui: &mut Ui) -> bool {
    dialog::foot(ui, |ui| Button::primary("Close").show(ui).clicked())
}
