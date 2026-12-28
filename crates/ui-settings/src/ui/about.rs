//! The About page: the app first, then the page's line of groups.
//!
//! - **The head**: the app's mark at 64, "Backspin 0.3.0" (20/700), the build line ("Built
//!   20 November 2026", or "Local build", `crate::about::Build`; the commit is not shown) and the
//!   publisher ("By Northbyte"), Northbyte a link to its site that opens the default browser
//!   ([`Action::OpenLink`]); Copy version at the right puts the build's one line, commit
//!   included, for a bug report on the clipboard. Where the words leave no room beside them,
//!   Copy version stands under them. The head names no person: the imprint on the publisher's
//!   site does.
//! - **The groups** (`super::table`): Licences (Backspin's own, whose View shows its text, and
//!   the third-party software, whose Open lists it, both in [`licences`]) and For bug reports
//!   (Log files, Settings file, Activity, the rows General's About card held; Activity opens the
//!   log, [`activity`]), then Community translations: who contributed a language
//!   (`bsp_i18n::LANGUAGES`), each with a way to their page.
//!
//! The mark is drawn from the SVG master's three shapes (`assets/icon/backspin.svg`), so it is
//! sharp at every scale without a picture to decode.

pub(crate) mod activity;
pub(crate) mod licences;

use std::sync::Arc;

use bsp_i18n::{LANGUAGES, Text, kept, t, text};
use egui::accesskit::Role;
use egui::epaint::{PathShape, PathStroke};
use egui::{
    Align, Color32, CursorIcon, Galley, Layout, Pos2, Rect, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::focus;

use super::controls;
use super::table::RowId;
use crate::activity::Level;
use crate::page::{Action, Page, SettingsPage};

/// The publisher and its site.
pub(crate) const PUBLISHER: &str = "Northbyte";
pub(crate) const PUBLISHER_URL: &str = "https://northbyte.sh/";
/// The Licences group's own row's hint.
pub(crate) const OWN_LICENCE: Text = text!("about.own_licence");
pub(crate) const COPY_VERSION: Text = text!("about.copy_version");
/// The page's head: the 64 px mark, 20 before the words, inset 4, and the 28 under it before the
/// groups (`gap: 28px`), the 5 between the words' lines.
const MARK: f32 = 64.0;
const MARK_GAP: f32 = 20.0;
const HEAD_INSET: f32 = tokens::SPACE_XS;
const HEAD_BELOW: f32 = 28.0;
const LINE_SPACE: f32 = 5.0;
/// The name's size in the head (20/700).
const NAME_SIZE: f32 = 20.0;
/// The link's arrow and its gap to the name.
const LINK_ICON: f32 = tokens::ICON_SMALL;
const LINK_GAP: f32 = 5.0;

/// The page (module doc).
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    head(ui, page);
    ui.add_space(HEAD_BELOW);
    super::lines(ui, page, Page::About, now);
}

/// "348 packages Backspin is built with.": the Third-party software row's hint.
pub(crate) fn third_party_hint(page: &SettingsPage) -> String {
    let count = page.about.notices().packages.len();
    t!("about.packages", count)
}

/// "Español": the label of the credit of the language at `PLACE` in [`LANGUAGES`].
pub(crate) fn language_name<const PLACE: usize>(_: &SettingsPage) -> String {
    LANGUAGES[PLACE].name.to_owned()
}

/// "Translated by Nolardz": that row's hint.
pub(crate) fn translated_by<const PLACE: usize>(_: &SettingsPage) -> String {
    let translator = LANGUAGES[PLACE].translator.as_ref();
    translator.map_or_else(String::new, |by| t!("about.translated_by", name = by.name))
}

/// The control of one of About's rows (module doc).
pub(crate) fn row(ui: &mut Ui, page: &mut SettingsPage, id: RowId) {
    match id {
        RowId::OwnLicence if controls::button(ui, t!("button.view"), t!("about.view_licence")) => {
            page.view.licences.open_own();
        }
        RowId::ThirdParty
            if controls::button(ui, t!("button.open"), t!("about.open_third_party")) =>
        {
            page.view.licences.open_list();
        }
        RowId::Translation(place) => {
            let translator = LANGUAGES.get(place).and_then(|language| language.translator.as_ref());
            if let Some(by) = translator
                && Button::secondary(by.site)
                    .opens_browser()
                    .named(&t!("about.open_page", name = by.name, site = by.site))
                    .show(ui)
                    .clicked()
            {
                page.request(Action::OpenLink(by.url));
            }
        }
        RowId::LogFiles if controls::button(ui, t!("button.open"), t!("about.open_logs")) => {
            match page.paths.logs_dir() {
                Ok(dir) => page.request(Action::OpenFolder(dir)),
                Err(error) => {
                    page.log(Level::Error, kept!("about.no_log_folder", error = error.to_string()));
                }
            }
        }
        RowId::SettingsFile
            if controls::button(ui, t!("button.open"), t!("about.show_settings_file")) =>
        {
            page.request(Action::ShowFile(page.paths.settings_file()));
        }
        RowId::Activity if controls::button(ui, t!("button.open"), t!("about.open_activity")) => {
            page.view.activity = activity::Dialog::Opening;
        }
        _ => {}
    }
}

/// The head (module doc).
fn head(ui: &mut Ui, page: &mut SettingsPage) {
    let palette = theme::palette(ui.ctx());
    let build = *page.about.build();
    let name = format!("Backspin {}", build.version());
    let line = build.line();
    let width = ui.available_width();
    let text_left = HEAD_INSET + MARK + MARK_GAP;
    let button = buttons::width_of(ui, COPY_VERSION.get(), true);
    let body = TypeRole::Body.font();
    let ink = palette.text_secondary;
    let widest = [
        text::line(ui, &name, TypeRole::Display.font_at(NAME_SIZE), ink, f32::INFINITY).size().x,
        text::line(ui, &line, body.clone(), ink, f32::INFINITY).size().x,
        publisher_width(ui),
    ]
    .into_iter()
    .fold(0.0, f32::max);
    let is_beside = text_left + widest + tokens::SPACE_L + button <= width;
    let room =
        if is_beside { width - text_left - tokens::SPACE_L - button } else { width - text_left };
    let galleys = Galleys {
        name: text::line(
            ui,
            &name,
            TypeRole::Display.font_at(NAME_SIZE),
            palette.text_primary,
            room,
        ),
        line: text::line(ui, &line, body.clone(), ink, room),
        line_height: text::line(ui, t!("about.by"), body, ink, room).size().y,
    };
    let words =
        galleys.name.size().y + 2.0 * LINE_SPACE + galleys.line.size().y + galleys.line_height;
    let below = if is_beside { 0.0 } else { tokens::SPACE_M + tokens::ROW_CONTROL };
    let height = words.max(MARK) + below;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let top = rect.top() + (height - below - words).max(0.0) / 2.0;
    let mark_top = rect.top() + (height - below - MARK).max(0.0) / 2.0;
    mark(ui, Rect::from_min_size(pos2(rect.left() + HEAD_INSET, mark_top), vec2(MARK, MARK)));
    let left = rect.left() + text_left;
    let mut y = top;
    y = label(ui, (galleys.name, palette.text_primary), pos2(left, y), ("name", &name))
        + LINE_SPACE;
    y = label(ui, (galleys.line, ink), pos2(left, y), ("version", &line)) + LINE_SPACE;
    publisher(ui, page, pos2(left, y), room);
    let place = if is_beside {
        Rect::from_min_max(pos2(rect.right() - button, rect.top()), pos2(rect.right(), top + words))
    } else {
        let at = pos2(left, rect.bottom() - tokens::ROW_CONTROL);
        Rect::from_min_size(at, vec2(button, tokens::ROW_CONTROL))
    };
    let layout = Layout::right_to_left(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(place).layout(layout));
    if Button::secondary(COPY_VERSION.get()).with_icon(icons::COPY).show(&mut child).clicked() {
        ui.ctx().copy_text(build.copy_line());
    }
}

/// The head's lines but the publisher's.
struct Galleys {
    name: Arc<Galley>,
    line: Arc<Galley>,
    line_height: f32,
}

/// Paints `galley` in `ink` at `at` as a label node named `words`; its bottom. `salt` keeps
/// the lines apart.
fn label(
    ui: &Ui,
    (galley, ink): (Arc<Galley>, Color32),
    at: Pos2,
    (salt, words): (&str, &str),
) -> f32 {
    let rect = Rect::from_min_size(at, galley.size());
    let id = ui.make_persistent_id(("ui-settings about", salt));
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(rect.min, galley, ink);
    rect.bottom()
}

/// The publisher's line in one piece: "By ", the link.
fn publisher_width(ui: &Ui) -> f32 {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let font = TypeRole::Body.font();
    let width = |words: &str| text::line(ui, words, font.clone(), ink, f32::INFINITY).size().x;
    width(&format!("{} ", t!("about.by"))) + width(PUBLISHER) + LINK_GAP + LINK_ICON
}

/// "By Northbyte" at `at`, `room` wide; Northbyte is the link.
fn publisher(ui: &mut Ui, page: &mut SettingsPage, at: Pos2, room: f32) {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Body.font();
    let by =
        text::line(ui, &format!("{} ", t!("about.by")), font.clone(), palette.text_secondary, room);
    let by_width = by.size().x;
    let line_height = by.size().y;
    let words = format!("{} {PUBLISHER}", t!("about.by"));
    let by_rect = Rect::from_min_size(at, by.size());
    let words_node =
        ui.interact(by_rect, ui.make_persistent_id("ui-settings publisher words"), Sense::hover());
    words_node.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
    ui.painter().galley(at, by, palette.text_secondary);
    let link_left = at.x + by_width;
    let name = text::line(ui, PUBLISHER, font, palette.text_primary, room);
    let link = Rect::from_min_size(
        pos2(link_left, at.y),
        vec2(name.size().x + LINK_GAP + LINK_ICON, line_height),
    );
    let pressed = ui.interact(link, ui.make_persistent_id("ui-settings publisher"), Sense::click());
    pressed.widget_info(|| WidgetInfo::labeled(Role::Link, true, PUBLISHER));
    let response = pressed.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(PUBLISHER_URL);
    let name_ink = if response.hovered() { palette.accent } else { palette.text_primary };
    let under = at.y + name.size().y - 1.0;
    ui.painter().hline(
        link_left..=link_left + name.size().x,
        under,
        Stroke::new(1.0, palette.edge_strong),
    );
    ui.painter().galley(pos2(link_left, at.y), name, name_ink);
    let arrow = pos2(link.right() - LINK_ICON / 2.0, link.center().y);
    ui_widgets::glyph::paint(ui, icons::ARROW_SQUARE_OUT, arrow, LINK_ICON, palette.text_secondary);
    focus::ring_control(ui, &response, link.expand(2.0));
    if response.clicked() {
        page.request(Action::OpenLink(PUBLISHER_URL));
    }
}

/// The app's mark (module doc) in `rect`: the master's ring, its arrow head and the record dot,
/// in the master's 256 units.
fn mark(ui: &Ui, rect: Rect) {
    const RING: Color32 = Color32::from_rgb(0xF9, 0x73, 0x16);
    const DOT: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
    let scale = rect.width() / 256.0;
    let at = |x: f32, y: f32| pos2(rect.left() + x * scale, rect.top() + y * scale);
    let painter = ui.painter();
    // The ring: the master's arc of radius 86 around the centre, from (142.9, 43.3) clockwise
    // the long way to (47.2, 98.6), 32 wide with round ends.
    let center = (128.0_f32, 128.0_f32);
    let start = (43.3_f32 - center.1).atan2(142.9 - center.0);
    let end = (98.6_f32 - center.1).atan2(47.2 - center.0);
    let sweep = (end - start).rem_euclid(std::f32::consts::TAU);
    let steps = 64_u8;
    let points: Vec<Pos2> = (0..=steps)
        .map(|step| {
            let angle = start + sweep * f32::from(step) / f32::from(steps);
            at(center.0 + 86.0 * angle.cos(), center.1 + 86.0 * angle.sin())
        })
        .collect();
    let width = 32.0 * scale;
    for cap in [points.first(), points.last()].into_iter().flatten() {
        painter.circle_filled(*cap, width / 2.0, RING);
    }
    painter.add(PathShape::line(points, PathStroke::new(width, RING)));
    // The arrow head, with the master's 10 wide round join.
    let head = vec![at(16.0, 126.0), at(84.0, 126.0), at(50.0, 82.0)];
    painter.add(PathShape::convex_polygon(head.clone(), RING, Stroke::new(10.0 * scale, RING)));
    for corner in head {
        painter.circle_filled(corner, 5.0 * scale, RING);
    }
    painter.circle_filled(at(128.0, 128.0), 40.0 * scale, DOT);
}
