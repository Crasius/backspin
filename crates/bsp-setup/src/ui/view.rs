//! The pages of the setup's window (module `ui`): the dialog's parts of `ui-widgets` (title, lines,
//! foot) and the settings card with its rows, on the page colour, 24 in from the window's edges.
//! The add-ons scroll between the folder and the foot, a card for each group. The foot stands on the
//! window's lower edge on every page ([`foot`]), so its buttons do not move from page to page. Each
//! page has one primary action at the foot's right end; Uninstall, the destructive one, stands apart at
//! the left end of the maintenance page's foot and asks first.

use bsp_i18n::t;
use bsp_store::packages::groups::only_there;
use egui::{Align, Id, Layout, Margin, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field::text_field;
use ui_widgets::controls::slider::progress_bar;
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};
use ui_widgets::layout::panel;

use super::{Page, Row, Setup, Work};
use crate::install::Progress;

/// The window's size (our own: what a screen of 768 points in height leaves beside the taskbar).
pub const SIZE: Vec2 = vec2(560.0, 660.0);
/// The padding around a page.
const PAD: i8 = 24;
/// The folder field's width in its row: the usual folder of a name of ten letters is whole in it.
const FIELD_WIDTH: f32 = 390.0;
/// What the rows of a card stand in from its outside: its line and its inner margin.
const CARD_EDGE: f32 = 2.0;

/// What the foot takes of a page's height.
const FOOT: f32 = tokens::SPACE_L + tokens::ROW_CONTROL;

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
        Page::Broken => broken(setup, &mut page, t!("broken.again")),
        Page::Unread(why) => broken(setup, &mut page, &why),
        Page::Choose => choose(setup, &mut page),
        Page::ConfirmUninstall => confirm_uninstall(setup, &mut page),
        Page::Working(work, progress) => working(&mut page, work, progress),
        Page::Done(work) => done(setup, &mut page, work),
        Page::Failed(work, reason) => failed(setup, &mut page, work, &reason),
    }
}

fn broken(setup: &mut Setup, ui: &mut Ui, why: &str) {
    dialog::title(ui, t!("broken.title"));
    dialog::text(ui, why);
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
            dialog::text(ui, &told(setup, t!("choose.version", version)));
        }
        Some(found) => {
            dialog::title(ui, t!("choose.installed_title"));
            let installed = found.version.as_deref().unwrap_or(t!("choose.unknown"));
            let line = if installed == version {
                t!("choose.same", version)
            } else {
                t!("choose.update", installed, version)
            };
            dialog::text(ui, &told(setup, line));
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
    addons(setup, ui);
    let is_installed = existing.is_some();
    let (apply, uninstall) = foot(ui, |ui| {
        let words = if is_installed { t!("choose.apply") } else { t!("choose.install") };
        let enabled = !setup.dir_text.trim().is_empty() && !setup.leaving.is_counting();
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
    ask(setup, ui);
}

/// The line under the title, or what the page waits for in its place.
fn told(setup: &Setup, line: String) -> String {
    if setup.leaving.is_counting() { t!("choose.counting").to_owned() } else { line }
}

/// The add-ons in the room the foot leaves (module doc).
fn addons(setup: &mut Setup, ui: &mut Ui) {
    let room = ui.available_height() - FOOT;
    let mut switched = None;
    let area = ScrollArea::vertical().max_height(room).auto_shrink(false);
    area.show(ui, |ui| {
        let mut at = 0;
        for group in setup.rows.chunk_by(|a, b| a.package.group == b.package.group) {
            let rows = at..at + group.len();
            if at > 0 {
                ui.add_space(tokens::SPACE_L);
            }
            at = rows.end;
            let on = group.iter().filter(|row| row.is_on).count();
            if group_head(ui, group[0].package.group.title(), (on, group.len())) {
                switched = Some((rows.clone(), on < group.len()));
            }
            panel::card(ui, None, |ui, card| {
                for (at, row) in rows.zip(group) {
                    if let Some(is_on) = addon(ui, card, row) {
                        switched = Some((at..at + 1, is_on));
                    }
                }
            });
        }
    });
    if let Some((rows, is_on)) = switched {
        setup.switch(rows, is_on);
    }
}

/// The row of an add-on; what its switch says once it was clicked.
fn addon(ui: &mut Ui, card: &mut panel::Rows, row: &Row) -> Option<bool> {
    let (name, mut is_on) = (row.package.name.as_str(), row.is_on);
    let mut is_clicked = false;
    card.setting(ui, (name, Some(&row.package.line)), |ui| {
        is_clicked = switch(ui, &mut is_on, name).changed();
    });
    is_clicked.then_some(is_on)
}

/// The title of a group, how many of it are `on` when it is not all of them, and its switch over the
/// ones of its rows; whether that was clicked.
fn group_head(ui: &mut Ui, title: &str, (on, all): (usize, usize)) -> bool {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let inner = rect.shrink2(vec2(CARD_EDGE + panel::ROW_PAD_X, 0.0));
    let words = text::line(ui, title, TypeRole::Group.font(), ink, inner.width() / 2.0);
    let at = pos2(inner.left(), inner.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    let layout = Layout::right_to_left(Align::Center);
    let mut controls = ui.new_child(UiBuilder::new().max_rect(inner).layout(layout));
    controls.spacing_mut().item_spacing.x = tokens::SPACE_M;
    let mut is_on = on == all;
    let is_clicked = switch(&mut controls, &mut is_on, title).changed();
    if 0 < on && on < all {
        let count = t!("choose.some", on, all);
        let words = egui::RichText::new(count).font(TypeRole::Small.font()).color(ink);
        controls.label(words);
    }
    is_clicked
}

/// Asks before a storage goes whose clips are nowhere else, with the words of the app.
fn ask(setup: &mut Setup, ui: &Ui) {
    let Some((id, count, is_new)) = setup.leaving.question() else { return };
    let row = setup.rows.iter().find(|row| row.package.id == id);
    let name = row.map_or(id, |row| row.package.name.as_str());
    let (title, line) = (t!("choose.remove", name), only_there(count));
    let question = Question {
        id: Id::unique("storage goes"),
        title: &title,
        lines: &[&line],
        yes: t!("choose.remove_yes"),
        is_destructive: true,
        focus: Focus::No,
        is_new,
    };
    match dialog::ask(ui.ctx(), &question) {
        Answer::Open => {}
        Answer::Yes => setup.answer(true),
        Answer::No => setup.answer(false),
    }
}

fn confirm_uninstall(setup: &mut Setup, ui: &mut Ui) {
    let folder = setup.existing().map_or_default(|found| found.dir.display().to_string());
    dialog::title(ui, t!("uninstall.title"));
    dialog::text(ui, &t!("uninstall.removes", folder));
    dialog::text(ui, t!("uninstall.stays"));
    let (yes, no) = foot(ui, |ui| {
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
    let (start, close) = foot(ui, |ui| {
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
    let (back, close) = foot(ui, |ui| {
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
    foot(ui, |ui| {
        let width = ui.available_width();
        progress_bar(ui, fraction, width, title);
    });
}

/// The foot of a page (module doc), under the room its words leave.
fn foot<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space((ui.available_height() - FOOT).max(0.0));
    dialog::foot(ui, add)
}

/// A foot with Close alone; whether it was clicked.
fn foot_close(ui: &mut Ui) -> bool {
    foot(ui, |ui| Button::primary(t!("window.close")).show(ui).clicked())
}
