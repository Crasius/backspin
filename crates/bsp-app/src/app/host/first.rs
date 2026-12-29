//! The first start: one question with three pictures, then one thing at a time.
//!
//! - **What should Backspin do?** *Only record*, *With my games* or *Everything*. The answer only
//!   sets the add-ons' switches ([`wanted`]), so it is no mode the user is in: the Add-ons page
//!   changes every bit of it later. *With my games* is chosen when nobody chooses.
//! - **Then** the key that saves a clip, the microphone and the folder, each on a page of its own
//!   with the settings pages' own rows ([`ui_settings::first`]), and after them what an add-on that
//!   is on now asks ([`Place::FirstStart`]). Everything has a good value already, so Continue is
//!   always enough, and "Skip" ends it on every page.
//! - The language is a small list in the head from the first moment: whoever cannot read the page
//!   finds their own there.
//! - The title, the content and the buttons keep their places from page to page.
//!
//! It stands in place of every page until it is through, once: [`UiState::setup_seen`]. The host may
//! need a moment longer than the user, so the switches wait for its list ([`follow`]).
//!
//! Based on Nolardz' work in GitHub pull request 8.
//!
//! [`UiState::setup_seen`]: crate::app::ui_state::UiState::setup_seen

use backspin_contract::link::{About, AddonState};
use backspin_contract::place::Place;
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Align, Align2, Color32, Layout, Painter as Paint, Rect, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use ui_settings::first::{self, Step};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons, motion};
use ui_view::Painter;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::panel;
use ui_widgets::{focus, glyph};

use super::manage::list::Shelf;
use super::parts::AppParts;
use crate::app::{App, frame};

/// The question's width and a step's.
const WIDE: f32 = 880.0;
const NARROW: f32 = 560.0;
/// The room beside it, and the card gap.
const SIDE: f32 = tokens::SPACE_XL;
const CARD_GAP: f32 = tokens::SPACE_L;
const CARD_PAD: f32 = tokens::SPACE_L;
/// A picture's height at the card's top.
const PICTURE: f32 = 148.0;
/// Where the title stands: this share of the free height above it, at most this much.
const ABOVE: f32 = 0.24;
const ABOVE_LESS: f32 = 40.0;
const FOOT: f32 = 72.0;
const DOT: f32 = 6.0;
const DOT_GAP: f32 = 8.0;

/// What the user wants Backspin to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Record,
    Games,
    Everything,
}

impl Choice {
    const ALL: [Self; 3] = [Self::Record, Self::Games, Self::Everything];

    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Record => (t!("first.record"), t!("first.record_why")),
            Self::Games => (t!("first.games"), t!("first.games_why")),
            Self::Everything => (t!("first.everything"), t!("first.everything_why")),
        }
    }
}

/// The first start while it runs.
pub struct First {
    /// The page: the question, a step of ours, then those of the add-ons. `None` once it is through.
    at: Option<usize>,
    choice: Choice,
    /// The answer, until the add-ons are known and switched.
    waits: Option<Choice>,
    /// The page the focus was given to.
    focused: Option<usize>,
}

impl First {
    pub fn new(is_first_start: bool) -> Self {
        let at = is_first_start.then_some(0);
        Self { at, choice: Choice::Games, waits: None, focused: None }
    }

    pub fn is_open(&self) -> bool {
        self.at.is_some()
    }
}

/// Every pass: switches the add-ons once they are known, and starts the host for that.
pub fn follow(app: &mut App) {
    if app.host.first.is_open() && !app.host.places.is_known() {
        app.host.start();
    }
    if !app.host.places.is_known() {
        return;
    }
    let Some(choice) = app.host.first.waits.take() else { return };
    let addons = app.host.places.addons();
    for (id, is_on) in wanted(&addons, choice) {
        app.host.places.switch(&id, is_on);
    }
}

/// The switches `choice` changes. *Only record* has every add-on off. *With my games* has the
/// games on with what they cannot work without, and leaves the others as they came. *Everything*
/// has on what came with Backspin, but a storage, which needs the user's account, and a look.
pub fn wanted(addons: &[AddonState], choice: Choice) -> Vec<(String, bool)> {
    let is_game = |addon: &AddonState| Shelf::of(addon) == Shelf::Games;
    let mut needed: Vec<&str> = Vec::new();
    // What a game needs may need something itself.
    loop {
        let users = addons.iter().filter(|addon| {
            let provides = &addon.package.setup.provides;
            is_game(addon) || provides.iter().any(|own| needed.contains(&own.as_str()))
        });
        let all = users.flat_map(|addon| &addon.package.setup.needs).map(String::as_str);
        let more: Vec<&str> = all.filter(|need| !needed.contains(need)).collect();
        if more.is_empty() {
            break;
        }
        needed.extend(more);
    }
    let on = |addon: &AddonState| match choice {
        Choice::Record => false,
        Choice::Games => {
            let provides = &addon.package.setup.provides;
            addon.is_on
                || is_game(addon)
                || provides.iter().any(|own| needed.contains(&own.as_str()))
        }
        Choice::Everything => {
            let is_quiet = matches!(Shelf::of(addon), Shelf::Storage | Shelf::Looks);
            addon.is_on || (addon.is_ours && !is_quiet)
        }
    };
    let changes = addons.iter().map(|addon| (addon, on(addon)));
    let changes = changes.filter(|(addon, is_on)| addon.is_on != *is_on);
    changes.map(|(addon, is_on)| (addon.package.id.clone(), is_on)).collect()
}

/// What the user pressed at the foot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Back,
    On,
    Skip,
}

/// Draws the page the first start is at into `rect`, the whole window.
pub fn show(app: &mut App, ui: &mut Ui, rect: Rect) {
    let Some(at) = app.host.first.at else { return };
    let steps = app.host.places.at(&Place::FirstStart, None);
    let pages = 1 + Step::ALL.len() + steps.len();
    head(app, ui, rect);
    let body = rect.with_min_y(rect.top() + tokens::HEADER_HEIGHT);
    let foot = body.with_min_y(body.bottom() - FOOT);
    let room = body.with_max_y(foot.top());
    let width = if at == 0 { WIDE } else { NARROW }.min(body.width() - 2.0 * SIDE);
    let top = room.top() + (room.height() * ABOVE - ABOVE_LESS).clamp(0.0, 120.0);
    let left = body.center().x - width / 2.0;
    let column = Rect::from_min_max(pos2(left, top), pos2(left + width, room.bottom() - SIDE));
    let salt = ("first start", at);
    let mut content = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(column));
    content.spacing_mut().item_spacing = Vec2::ZERO;
    content.multiply_opacity(motion::progress(ui.ctx(), content.scope_id(), true, motion::REVEAL));
    let now = ui.input(|input| input.time);
    if at == 0 {
        words(&mut content, t!("first.title"), t!("first.why"));
        cards(&mut content, &mut app.host.first.choice);
    } else if let Some(step) = Step::ALL.get(at - 1) {
        let (title, why) = match step {
            Step::Key => (t!("first.key"), t!("first.key_why")),
            Step::Microphone => (t!("first.microphone"), t!("first.microphone_why")),
            Step::Folder => (t!("first.folder"), t!("first.folder_why")),
        };
        words(&mut content, title, why);
        first::show(&mut content, &mut app.settings, *step, now);
    } else if let Some(added) = steps.get(at - 1 - Step::ALL.len()) {
        let own = &added.contribution.title;
        words(&mut content, if own.is_empty() { &added.addon_name } else { own }, "");
        let mut parts = AppParts::new(&app.library, &app.pictures);
        let mut painter =
            Painter { places: &app.host.places, pictures: &mut app.pictures, parts: &mut parts };
        let area = ScrollArea::vertical().id_salt(salt).auto_shrink([false, true]);
        area.show(&mut content, |ui| painter.view(ui, added, &About::None));
        let done = parts.done();
        super::parts::run(app, ui.ctx(), done);
    } else {
        // The add-on whose step it was is off.
        end(app);
        return;
    }
    let is_new = app.host.first.focused.replace(at) != Some(at);
    let way = ways(ui, foot, (at, pages), is_new);
    match way {
        Some(Way::Back) => app.host.first.at = Some(at - 1),
        Some(Way::On) => {
            if at == 0 {
                app.host.first.waits = Some(app.host.first.choice);
            }
            if at + 1 >= pages {
                end(app);
            } else {
                app.host.first.at = Some(at + 1);
            }
        }
        Some(Way::Skip) => {
            if at == 0 {
                app.host.first.waits = Some(app.host.first.choice);
            }
            end(app);
        }
        None => return,
    }
    ui.ctx().request_repaint();
}

fn end(app: &mut App) {
    app.host.first.at = None;
    app.ui_state.setup_seen = true;
}

/// The window's title bar with the app's mark, and the language at its right end.
fn head(app: &mut App, ui: &mut Ui, rect: Rect) {
    let now = ui.input(|input| input.time);
    let row = panel::head_row(ui.ctx(), rect.with_max_y(rect.top() + tokens::HEADER_HEIGHT));
    let left = Layout::left_to_right(Align::Center);
    let mut start = ui.new_child(UiBuilder::new().max_rect(row).layout(left));
    frame::mark::show(&mut start);
    let right = Layout::right_to_left(Align::Center);
    let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(right));
    first::languages(&mut end, &mut app.settings, now);
}

/// The page's title and the line under it.
fn words(ui: &mut Ui, title: &str, why: &str) {
    let palette = theme::palette(ui.ctx());
    centred(ui, title, (TypeRole::Display, palette.text_primary), Role::Heading);
    if !why.is_empty() {
        ui.add_space(tokens::SPACE_S);
        centred(ui, why, (TypeRole::Field, palette.text_secondary), Role::Label);
    }
    ui.add_space(tokens::SPACE_2XL);
}

fn centred(ui: &mut Ui, words: &str, (role, ink): (TypeRole, Color32), kind: Role) {
    let width = ui.available_width();
    let galley = text::wrapped(ui, words, (role.font(), ink), (width, usize::MAX, Align::Center));
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(kind, true, words));
    // A centred galley is laid out around its own middle.
    ui.painter().galley(pos2(rect.center().x, rect.top()), galley, ink);
}

/// The three answers side by side.
fn cards(ui: &mut Ui, choice: &mut Choice) {
    let palette = theme::palette(ui.ctx());
    let area = ui.available_rect_before_wrap();
    let width = (area.width() - 2.0 * CARD_GAP) / 3.0;
    let inner = width - 2.0 * CARD_PAD;
    let whys = Choice::ALL.map(|own| {
        let look = (TypeRole::Body.font(), palette.text_secondary);
        text::wrapped(ui, own.words().1, look, (inner, usize::MAX, Align::LEFT))
    });
    let tallest = whys.iter().map(|why| why.size().y).fold(0.0, f32::max);
    let title = TypeRole::Lead.line_height();
    // Short windows cut the picture, never the words.
    let words = CARD_PAD + title + tokens::SPACE_XS + tallest + CARD_PAD;
    let picture = PICTURE.min(area.height() - words).max(0.0);
    let height = picture + words;
    for ((own, why), at) in Choice::ALL.into_iter().zip(whys).zip([0.0, 1.0, 2.0]) {
        let corner = area.min + vec2(at * (width + CARD_GAP), 0.0);
        let rect = Rect::from_min_size(corner, vec2(width, height));
        let is_chosen = *choice == own;
        let (name, line) = own.words();
        let id = ui.scope_id().with(("first start choice", name));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            let mut info = WidgetInfo::selected(Role::RadioButton, true, is_chosen, name);
            info.current_text_value = Some(line.to_owned());
            info
        });
        if response.clicked() {
            *choice = own;
        }
        let radius = tokens::RADIUS_MEDIUM;
        let lit = is_chosen || response.hovered();
        ui.painter().rect_filled(rect, radius, palette.panel);
        let stage = rect.with_max_y(rect.top() + picture);
        let corners = egui::CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 };
        ui.painter().rect_filled(stage, corners, palette.deep);
        if picture > 60.0 {
            let ink = if lit { palette.accent } else { palette.text_secondary };
            draw(&ui.painter().with_clip_rect(stage), ui, stage, own, (&palette, ink));
        }
        let edge = if is_chosen {
            Stroke::new(tokens::RING_WIDTH, palette.accent)
        } else {
            Stroke::new(1.0, if response.hovered() { palette.line_strong } else { palette.line })
        };
        ui.painter().rect_stroke(rect, radius, edge, StrokeKind::Inside);
        let at = pos2(rect.left() + CARD_PAD, stage.bottom() + CARD_PAD);
        let galley = text::line(ui, name, TypeRole::Lead.font(), palette.text_primary, inner);
        ui.painter().galley(at, galley, palette.text_primary);
        let at = at + vec2(0.0, title + tokens::SPACE_XS);
        ui.painter().galley(at, why, palette.text_secondary);
        focus::ring_control(ui, &response, rect);
    }
    ui.advance_cursor_after_rect(Rect::from_min_size(area.min, vec2(area.width(), height)));
}

/// The picture of an answer in `stage`: a clip cut from the end of a line, a line with the moments
/// of a match, a wall of everything around clips.
fn draw(paint: &Paint, ui: &Ui, stage: Rect, choice: Choice, (palette, ink): (&Palette, Color32)) {
    let quiet = palette.line_strong;
    let middle = stage.center();
    let half = (stage.width() / 2.0 - tokens::SPACE_XL).min(112.0);
    let icon = |icon, at, size, ink| glyph::paint(ui, icon, at, size, ink);
    match choice {
        Choice::Record => {
            let y = middle.y + 22.0;
            let bar = |from: f32, to: f32, ink| {
                let line = [pos2(middle.x + from, y), pos2(middle.x + to, y)];
                paint.line_segment(line, Stroke::new(6.0, ink));
            };
            bar(-half, half * 0.3, quiet);
            bar(half * 0.36, half, ink);
            let clip = Rect::from_center_size(
                pos2(middle.x + half * 0.68, y - 38.0),
                vec2(half * 0.64, half * 0.36),
            );
            paint.rect_filled(clip, tokens::RADIUS_SMALL, ink.gamma_multiply(0.22));
            paint.rect_stroke(
                clip,
                tokens::RADIUS_SMALL,
                Stroke::new(1.5, ink),
                StrokeKind::Inside,
            );
            icon(icons::PLAY, clip.center(), tokens::ICON, ink);
            let dot = pos2(middle.x - half + 5.0, y - 38.0);
            paint.circle_filled(dot, 5.0, palette.danger);
        }
        Choice::Games => {
            let y = middle.y + 22.0;
            let line = [pos2(middle.x - half, y), pos2(middle.x + half, y)];
            paint.line_segment(line, Stroke::new(6.0, quiet));
            let marks = [
                (-0.72, icons::CROSSHAIR),
                (-0.18, icons::SKULL),
                (0.24, icons::SKULL),
                (0.78, icons::TROPHY),
            ];
            for (at, mark) in marks {
                let x = middle.x + at * half;
                paint.circle_filled(pos2(x, y), 7.0, palette.deep);
                paint.circle_filled(pos2(x, y), 5.0, ink);
                let above = pos2(x, y - 34.0);
                paint.circle_filled(above, 16.0, ink.gamma_multiply(0.16));
                icon(mark, above, tokens::ICON_LARGE, ink);
            }
        }
        Choice::Everything => {
            let all = [
                icons::CROSSHAIR,
                icons::TROPHY,
                icons::FILM_STRIP,
                icons::TAG,
                icons::EXPORT,
                icons::GAUGE,
                icons::STACK,
                icons::USERS,
            ];
            let tall = (stage.height() - 8.0 - 2.0 * tokens::SPACE_M) / 2.0;
            let size = vec2(((2.0 * half - 24.0) / 4.0).min(48.0), tall.min(40.0));
            let step = size + Vec2::splat(8.0);
            let first = middle - vec2(1.5 * step.x, 0.5 * step.y);
            for (index, mark) in (0_u8..).zip(all) {
                let at = first + vec2(f32::from(index % 4) * step.x, f32::from(index / 4) * step.y);
                let tile = Rect::from_center_size(at, size);
                paint.rect_filled(tile, tokens::RADIUS_SMALL, ink.gamma_multiply(0.16));
                icon(mark, at, tokens::ICON_LARGE, ink);
            }
        }
    }
}

/// The buttons at the foot and how far it is.
fn ways(ui: &mut Ui, foot: Rect, (at, pages): (usize, usize), is_new: bool) -> Option<Way> {
    let palette = theme::palette(ui.ctx());
    let line = Stroke::new(1.0, palette.line);
    ui.painter().hline(foot.x_range(), foot.top() + 0.5, line);
    let row = foot.shrink2(vec2(SIDE, 0.0));
    let mut way = None;
    let left = Layout::left_to_right(Align::Center);
    let mut start = ui.new_child(UiBuilder::new().id_salt("start").max_rect(row).layout(left));
    if at > 0 && Button::secondary(t!("first.back")).show(&mut start).clicked() {
        way = Some(Way::Back);
    }
    let right = Layout::right_to_left(Align::Center);
    let mut end = ui.new_child(UiBuilder::new().id_salt("end").max_rect(row).layout(right));
    end.spacing_mut().item_spacing.x = tokens::SPACE_S;
    let is_last = at + 1 == pages;
    let on = if is_last { t!("first.done") } else { t!("first.on") };
    let on = Button::primary(on).min_width(112.0).show(&mut end);
    if is_new {
        on.request_focus();
    }
    if on.clicked() {
        way = Some(Way::On);
    }
    if !is_last && Button::subtle(t!("first.skip")).show(&mut end).clicked() {
        way = Some(Way::Skip);
    }
    progress(ui, foot, (at, pages), &palette);
    way
}

/// One dot for each page in the middle of the foot.
fn progress(ui: &Ui, foot: Rect, (at, pages): (usize, usize), palette: &Palette) {
    #[expect(clippy::cast_precision_loss, reason = "a handful of pages")]
    let count = pages as f32;
    let width = count * DOT + (count - 1.0) * DOT_GAP;
    let place = Align2::CENTER_CENTER.align_size_within_rect(vec2(width, DOT), foot);
    let response = ui.interact(place, ui.scope_id().with("first start pages"), Sense::hover());
    let said = t!("first.page", page = at + 1, pages);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    let mut x = place.left() + DOT / 2.0;
    for page in 0..pages {
        let ink = if page == at { palette.accent } else { palette.line_strong };
        ui.painter().circle_filled(pos2(x, place.center().y), DOT / 2.0, ink);
        x += DOT + DOT_GAP;
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::{Package, Setup};

    use super::*;

    #[test]
    fn with_my_games_brings_what_they_need_and_leaves_the_rest() {
        let addon = |id: &str, is_on, setup| AddonState {
            package: Package { id: id.to_owned(), setup, has_code: true, ..Package::default() },
            is_on,
            is_ours: true,
            ..AddonState::default()
        };
        let words = |all: &[&str]| all.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let league = Setup {
            games: words(&["{}"]),
            needs: words(&["backspin.matches/1"]),
            ..Setup::default()
        };
        let matches = Setup {
            provides: words(&["backspin.matches/1"]),
            needs: words(&["backspin.people/1"]),
            ..Setup::default()
        };
        let people = Setup { provides: words(&["backspin.people/1"]), ..Setup::default() };
        let addons = [
            addon("league", false, league),
            addon("matches", false, matches),
            addon("people", false, people),
            addon("discord", false, Setup::default()),
            addon("tags", true, Setup::default()),
        ];
        let on = |choice| {
            let changes = wanted(&addons, choice);
            changes.into_iter().map(|(id, is_on)| format!("{id} {is_on}")).collect::<Vec<_>>()
        };
        assert_eq!(on(Choice::Games), ["league true", "matches true", "people true"]);
        assert_eq!(on(Choice::Record), ["tags false"]);
        let all = ["league true", "matches true", "people true", "discord true"];
        assert_eq!(on(Choice::Everything), all);
    }
}
