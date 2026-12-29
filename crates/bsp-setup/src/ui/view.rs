//! The pages of the setup's window (module `ui`): the dialog's parts of `ui-widgets` (title,
//! lines, foot) and the settings card with its rows, on the page colour, 24 in from the window's
//! edges. Each page has one primary action at the foot's right end; Uninstall, the destructive
//! one, stands apart at the left end of the maintenance page's foot and asks first.

use bsp_i18n::t;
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
            dialog::text(&mut page, t!("window.reading"));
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
    dialog::title(ui, t!("broken.title"));
    dialog::text(ui, reason);
    dialog::text(ui, t!("broken.again"));
    if foot_close(ui) {
        setup.wants_close = true;
    }
}

fn choose(setup: &mut Setup, ui: &mut Ui) {
    let version = env!("CARGO_PKG_VERSION");
    let existing = setup.existing().cloned();
    match &existing {
        None => {
            dialog::title(ui, t!("choose.install_title"));
            dialog::text(ui, &t!("choose.version", version));
        }
        Some(found) => {
            dialog::title(ui, t!("choose.installed_title"));
            let installed = found.version.as_deref().unwrap_or(t!("choose.unknown"));
            let line = if installed == version {
                t!("choose.same", version)
            } else {
                t!("choose.update", installed, version)
            };
            dialog::text(ui, &line);
        }
    }
    dialog::gap(ui);
    panel::card(ui, None, |ui, rows| {
        if let Some(found) = &existing {
            let folder = found.dir.display().to_string();
            rows.setting(ui, (t!("choose.folder"), Some(&folder)), |_| {});
        } else {
            rows.setting(ui, (t!("choose.folder"), None), |ui| {
                let size = vec2(FIELD_WIDTH.min(ui.available_width()), tokens::FIELD_HEIGHT);
                let name = t!("choose.install_folder");
                text_field(ui, &mut setup.dir_text, (name, name), size);
            });
        }
    });
    dialog::gap(ui);
    addons_card(setup, ui);
    let is_installed = existing.is_some();
    let (apply, uninstall) = dialog::foot(ui, |ui| {
        let words = if is_installed { t!("choose.apply") } else { t!("choose.install") };
        let enabled = !setup.dir_text.trim().is_empty();
        let apply = ui.add_enabled_ui(enabled, |ui| Button::primary(words).show(ui)).inner;
        let uninstall = is_installed
            && ui
                .with_layout(Layout::left_to_right(Align::Center), |ui| {
                    Button::danger(t!("choose.uninstall")).outlined().show(ui)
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
    panel::card(ui, Some(t!("choose.what")), |ui, rows| {
        rows.setting(ui, ("Backspin", Some(t!("choose.base"))), |ui| {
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
    dialog::title(ui, t!("uninstall.title"));
    dialog::text(ui, &t!("uninstall.removes", folder));
    dialog::text(ui, t!("uninstall.stays"));
    let (yes, no) = dialog::foot(ui, |ui| {
        let yes = Button::danger(t!("choose.uninstall")).show(ui).clicked();
        let no = Button::secondary(t!("uninstall.cancel")).show(ui).clicked();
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
        dialog::title(ui, t!("done.removed"));
        dialog::text(ui, t!("done.still_there"));
        if foot_close(ui) {
            setup.wants_close = true;
        }
        return;
    }
    let is_new = work == Work::Install;
    let title = if is_new { t!("done.installed") } else { t!("done.changed") };
    dialog::title(ui, title);
    dialog::text(ui, t!("done.find"));
    let (start, close) = dialog::foot(ui, |ui| {
        let start = Button::primary(t!("done.start")).show(ui).clicked();
        let close = Button::secondary(t!("window.close")).show(ui).clicked();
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
        Work::Uninstall => t!("failed.not_removed"),
        Work::Install | Work::Change => t!("failed.not_finished"),
    };
    dialog::title(ui, title);
    dialog::text(ui, reason);
    let (back, close) = dialog::foot(ui, |ui| {
        let back = Button::primary(t!("failed.back")).show(ui).clicked();
        let close = Button::secondary(t!("window.close")).show(ui).clicked();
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
        Work::Install => t!("working.install"),
        Work::Change => t!("working.change"),
        Work::Uninstall => t!("working.uninstall"),
    };
    let (step, fraction) = match progress {
        Progress::Stopping => (t!("working.closing"), None),
        Progress::Copying(fraction) => (t!("working.copying"), Some(fraction)),
        Progress::Finishing => (t!("working.finishing"), None),
    };
    dialog::title(ui, title);
    dialog::text(ui, step);
    dialog::gap(ui);
    let width = ui.available_width();
    progress_bar(ui, fraction, width, title);
}

/// A foot with Close alone; whether it was clicked.
fn foot_close(ui: &mut Ui) -> bool {
    dialog::foot(ui, |ui| Button::primary(t!("window.close")).show(ui).clicked())
}
