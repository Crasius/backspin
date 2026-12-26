//! The licences dialog, the app's wide dialog (`ui_widgets::layout::dialog`):
//!
//! - **The list** (Third-party software's Open): every package once, by name, with its
//!   licence (`crate::about::notices`), virtualised in rows of 40 under a search field that
//!   has the focus as it opens. The search finds packages by the starts of the words of their
//!   name and their licence ("mpl" finds the MPL-2.0 ones), the count stands in the field, and
//!   a search that finds none says what to try. Copy all puts the whole notices file on the clipboard; Close, Escape and a click
//!   on the veil close the dialog. Enter on a focused package opens it.
//! - **One package's licence** in the same dialog: its name, its licences, where its
//!   source is and which programs hold it, then the text as the notices file has it. Back and
//!   Escape return to the list with the search and the scroll as they were and the focus in the
//!   search; Copy puts the text on the clipboard.
//! - **The app's own licence** (the Backspin row's View) opens that frame directly with
//!   `LICENSE`'s text, without Back: Escape closes it.
//!
//! The list and the text keep the window's room for the rest of the dialog: at most 360 high
//! (the activity log's list), less in a low window.

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{Align, Id, Key, Layout, Rect, ScrollArea, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::layout::{dialog, row};

use super::OWN_LICENCE;
use crate::about::notices::Package;
use crate::page::SettingsPage;
use crate::ui::card;

pub(crate) const TITLE: Text = text!("licences.title");
/// The Close button's name for screen readers, apart from the window's own Close.
pub(crate) const CLOSE: Text = text!("licences.close");
pub(crate) const SEARCH: Text = text!("licences.search");
const EMPTY_HINT: Text = text!("licences.search_hint");
/// The most the list and the text take (the activity log's list), the fewest rows in a low
/// window, and what the rest of the dialog takes of the window's height (our own numbers: the
/// title, its line, the field or the source lines, the foot and the frame).
const LIST_HEIGHT: f32 = 360.0;
const FEWEST_ROWS: f32 = 3.0;
const BESIDE_LIST: f32 = 240.0;
/// The list rows (`.pk`): 40 high, 16 in, the licence 170 wide.
const ROW: f32 = tokens::LIST_ROW;
const INSET: f32 = tokens::SPACE_L;
const LICENCE_WIDTH: f32 = 170.0;
/// The gap between the field or the source lines and the list or the text (`margin-top: 10px`).
const BODY_GAP: f32 = tokens::GAP_10;
/// The source lines' label column (`.meta`: 96 wide).
const META_LABEL: f32 = 96.0;

/// What the dialog shows (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    #[default]
    Closed,
    List,
    /// The package at this place of the notices' packages.
    Package(usize),
    /// The app's own licence.
    Own,
}

/// The dialog's state (module doc): what it shows, its search, and whether it opened this frame.
#[derive(Debug, Default)]
pub(crate) struct Licences {
    shown: Shown,
    query: String,
    is_new: bool,
}

impl Licences {
    /// The list, with an empty search that has the focus.
    pub(crate) fn open_list(&mut self) {
        self.shown = Shown::List;
        self.query.clear();
        self.is_new = true;
    }

    /// The app's own licence.
    pub(crate) fn open_own(&mut self) {
        self.shown = Shown::Own;
        self.is_new = true;
    }
}

/// What the user did in the dialog this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Stay,
    Close,
    Back,
    Open(usize),
}

/// Draws the dialog while it stands open (module doc).
pub(crate) fn show(ui: &Ui, page: &mut SettingsPage) {
    let shown = page.view.licences.shown;
    if shown == Shown::Closed {
        return;
    }
    let is_new = std::mem::take(&mut page.view.licences.is_new);
    let escape = ui.input(|input| input.key_pressed(Key::Escape));
    let room = ui.ctx().content_rect().height() - BESIDE_LIST;
    let height = room.clamp(FEWEST_ROWS * ROW, LIST_HEIGHT);
    let id = Id::unique("ui-settings licences");
    let modal = dialog::show(ui.ctx(), id, dialog::WIDE, |ui| match shown {
        Shown::Package(at) => package(ui, page, Some(at), (height, is_new)),
        Shown::Own => package(ui, page, None, (height, is_new)),
        Shown::List | Shown::Closed => list(ui, page, (height, is_new)),
    });
    let next = match (modal.inner, shown) {
        (Next::Stay, Shown::Package(_)) if escape => Next::Back,
        (Next::Stay, _) if modal.should_close() => Next::Close,
        (next, _) => next,
    };
    let licences = &mut page.view.licences;
    match next {
        Next::Stay => {}
        Next::Close => licences.shown = Shown::Closed,
        Next::Back => {
            licences.shown = Shown::List;
            licences.is_new = true;
        }
        Next::Open(at) => {
            licences.shown = Shown::Package(at);
            licences.is_new = true;
        }
    }
}

/// The list (module doc), `height` high.
fn list(ui: &mut Ui, page: &mut SettingsPage, (height, is_new): (f32, bool)) -> Next {
    let notices = page.about.notices();
    let count = notices.packages.len();
    dialog::title(ui, TITLE.get());
    dialog::text(ui, &t!("licences.says", count));
    dialog::gap(ui);
    let width = ui.available_width();
    let field_top = ui.cursor().top();
    let query = &mut page.view.licences.query;
    let response = field::search_field(ui, query, (SEARCH.get(), SearchLook::Sidebar), width);
    if is_new {
        response.request_focus();
    }
    let query = query.trim().to_lowercase();
    let found = notices.found(&query);
    if !query.is_empty() {
        let field = Rect::from_min_size(
            pos2(ui.cursor().left(), field_top),
            vec2(width, tokens::HEAD_CONTROL),
        );
        found_count(ui, field, found.len());
    }
    ui.add_space(BODY_GAP);
    let mut next = Next::Stay;
    card::card(ui, None, |ui, _| {
        if found.is_empty() {
            nothing_found(ui, &query, height);
            return;
        }
        ScrollArea::vertical()
            .id_salt("ui-settings licences list")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show_rows(ui, ROW, found.len(), |ui, rows| {
                for shown in rows {
                    let Some(at) = found.get(shown).copied() else { continue };
                    let Some(package) = notices.packages.get(at) else { continue };
                    if package_row(ui, package, (at, shown == 0)) {
                        next = Next::Open(at);
                    }
                }
            });
    });
    let about = &page.about;
    dialog::foot(ui, |ui| {
        let close = Button::primary(t!("button.close")).named(CLOSE.get()).show(ui);
        let copy = ui
            .with_layout(Layout::left_to_right(Align::Center), |ui| {
                Button::secondary(t!("button.copy_all")).with_icon(icons::COPY).show(ui)
            })
            .inner;
        if copy.clicked() {
            ui.ctx().copy_text(about.notices_text().to_owned());
        }
        if close.clicked() {
            next = Next::Close;
        }
    });
    next
}

/// "7 packages" at the right end inside the search `field`.
fn found_count(ui: &Ui, field: Rect, count: usize) {
    let palette = theme::palette(ui.ctx());
    let words = t!("licences.found", count);
    let galley =
        text::line(ui, &words, TypeRole::Small.font(), palette.text_secondary, field.width());
    let at = pos2(
        field.right() - tokens::SPACE_M - galley.size().x,
        field.center().y - galley.size().y / 2.0,
    );
    let response = ui.interact(
        Rect::from_min_size(at, galley.size()),
        ui.make_persistent_id("ui-settings licences count"),
        Sense::hover(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
    ui.painter().galley(at, galley, palette.text_secondary);
}

/// The list's place when the search finds nothing: its height kept.
fn nothing_found(ui: &mut Ui, query: &str, height: f32) {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let said = t!("licences.none_found", query);
    let room = rect.width() - 2.0 * INSET;
    let title = text::line(ui, &said, TypeRole::Label.font(), palette.text_strong, room);
    let hint =
        text::line(ui, EMPTY_HINT.get(), TypeRole::Body.font(), palette.text_secondary, room);
    let title_height = title.size().y;
    let top = rect.center().y - (title_height + tokens::GAP_6 + hint.size().y) / 2.0;
    let below = top + title_height + tokens::GAP_6;
    for (line, galley, words, y, ink) in [
        ("title", title, said.as_str(), top, palette.text_strong),
        ("hint", hint, EMPTY_HINT.get(), below, palette.text_secondary),
    ] {
        let at = pos2(rect.center().x - galley.size().x / 2.0, y);
        let id = ui.make_persistent_id(("ui-settings licences empty", line));
        let node = ui.interact(Rect::from_min_size(at, galley.size()), id, Sense::hover());
        node.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
        ui.painter().galley(at, galley, ink);
    }
}

/// One package's row (`.pk`): its name and licence; true when the user opened it.
fn package_row(ui: &mut Ui, package: &Package, (at, is_first): (usize, bool)) -> bool {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let response =
        ui.interact(rect, ui.make_persistent_id(("ui-settings licence", at)), Sense::click());
    let name = &package.name;
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, true, format!("{name}, {}", package.licence_words()))
    });
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    ui.painter().rect_filled(rect, 0, row::state_fill(ui, &response, egui::Color32::TRANSPARENT));
    if !is_first {
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, palette.line_soft));
    }
    let small = TypeRole::Small.font();
    let licence_left = rect.right() - INSET - LICENCE_WIDTH;
    let name_room = (licence_left - tokens::SPACE_M - rect.left() - INSET).max(0.0);
    let middle = rect.center().y;
    let name_galley =
        text::line(ui, &package.name, TypeRole::Body.font(), palette.text_primary, name_room);
    let licence =
        text::line(ui, &package.licence_words(), small, palette.text_strong, LICENCE_WIDTH);
    let place = |galley: &std::sync::Arc<egui::Galley>, left: f32| {
        pos2(left, middle - galley.size().y / 2.0)
    };
    let licence_at = place(&licence, rect.right() - INSET - licence.size().x);
    ui.painter().galley(
        place(&name_galley, rect.left() + INSET),
        name_galley,
        palette.text_primary,
    );
    ui.painter().galley(licence_at, licence, palette.text_strong);
    ui_widgets::focus::ring_inside(ui, &response, rect.shrink(2.0), tokens::RADIUS_CONTROL);
    response.clicked()
}

/// One package's licence, or the app's own for `None` (module doc), its text `height` high.
fn package(
    ui: &mut Ui,
    page: &SettingsPage,
    at: Option<usize>,
    (height, is_new): (f32, bool),
) -> Next {
    let notices = page.about.notices();
    let package = at.and_then(|at| notices.packages.get(at));
    let (title, says, licence) = match package {
        Some(package) => (package.name.clone(), notices.titles(package), notices.text(package)),
        None => {
            ("Backspin".to_owned(), OWN_LICENCE.get().to_owned(), page.about.licence().to_owned())
        }
    };
    dialog::title(ui, &title);
    dialog::text(ui, &says);
    dialog::gap(ui);
    if let Some(package) = package {
        source_lines(ui, package);
        ui.add_space(BODY_GAP);
    }
    card::card(ui, None, |ui, _| {
        ScrollArea::vertical()
            .id_salt(("ui-settings licence text", at))
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| licence_text(ui, &licence));
    });
    let mut next = Next::Stay;
    dialog::foot(ui, |ui| {
        let close = Button::primary(t!("button.close")).named(CLOSE.get()).show(ui);
        if is_new {
            close.request_focus();
        }
        let copy = Button::secondary(t!("button.copy"))
            .with_icon(icons::COPY)
            .named(t!("licences.copy"))
            .show(ui);
        if copy.clicked() {
            ui.ctx().copy_text(licence.clone());
        }
        if package.is_some() {
            let back = ui
                .with_layout(Layout::left_to_right(Align::Center), |ui| {
                    Button::secondary(t!("button.back")).named(t!("licences.back")).show(ui)
                })
                .inner;
            if back.clicked() {
                next = Next::Back;
            }
        }
        if close.clicked() {
            next = Next::Close;
        }
    });
    next
}

/// Source and In (`.meta`): where the package's source is and which programs hold it.
fn source_lines(ui: &mut Ui, package: &Package) {
    let palette = theme::palette(ui.ctx());
    let programs = package.programs.join(", ");
    let lines =
        [(t!("licences.source"), package.source.as_str()), (t!("licences.in"), programs.as_str())];
    for (index, (label, value)) in
        lines.into_iter().filter(|(_, value)| !value.is_empty()).enumerate()
    {
        if index > 0 {
            ui.add_space(tokens::GAP_6);
        }
        let small = TypeRole::Small.font();
        let room = (ui.available_width() - META_LABEL - tokens::SPACE_M).max(0.0);
        let name = text::line(ui, label, small.clone(), palette.text_secondary, META_LABEL);
        let words = text::line(ui, value, TypeRole::Chip.font(), palette.text_control, room);
        let (rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), words.size().y.max(name.size().y)),
            Sense::hover(),
        );
        let value_at = pos2(rect.left() + META_LABEL + tokens::SPACE_M, rect.top());
        let id = ui.make_persistent_id(("ui-settings licence meta", index));
        let node = ui.interact(Rect::from_min_size(value_at, words.size()), id, Sense::hover());
        node.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label}: {value}")));
        ui.painter().galley(rect.min, name, palette.text_secondary);
        ui.painter().galley(value_at, words, palette.text_control);
    }
}

/// A licence's text, wrapped to the card inside its padding, as one label node.
fn licence_text(ui: &mut Ui, licence: &str) {
    let palette = theme::palette(ui.ctx());
    let width = (ui.available_width() - 2.0 * INSET).max(1.0);
    let font = TypeRole::Small.font_at(12.5);
    let galley =
        text::wrapped(ui, licence, (font, palette.text_strong), (width, usize::MAX, Align::LEFT));
    let size = vec2(ui.available_width(), galley.size().y + 2.0 * tokens::GAP_14);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, licence));
    ui.painter().galley(
        pos2(rect.left() + INSET, rect.top() + tokens::GAP_14),
        galley,
        palette.text_strong,
    );
}
