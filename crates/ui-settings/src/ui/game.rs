//! A game's page, from the top:
//!
//! - **The head** (the page head, `head`): "Games" back to the gallery at the left, then the page's
//!   tabs, "Auto clips", "Recording" and "Audio" (a game without auto clips has the last two);
//!   where the head has no room for them the tabs take a row of their own at the page's top
//!   (UL-12). At the right, the tab's actions: for the auto clips "Copy rules from" with a dropdown
//!   of the other games (`AutoClipSettings::copy_rules`) and "Reset to defaults" (`reset_rules`),
//!   which only a game with rules of its own can press; for Recording and Audio "Use the defaults
//!   again", which takes the game's entry with all its own values away, or "Remove from Games" for
//!   a game that only its entry keeps on the gallery.
//! - **An add-on's part** is a tab of its own after them ([`Tab::Own`]): the head stays, and the
//!   shell draws the part under it (`crate::Added::shown_part`), at its start what every tab has on
//!   top ([`part_head`]), so the page says whose it is and nothing jumps between two tabs.
//! - **Recording and Audio**: the rows of the Recording and Audio pages, bound to this game
//!   (`super::bind`, `SettingsPage::in_game`). The banner's state then says whether the game runs
//!   and has values of its own.
//! - **The banner** (120 high inside its 1 px line): the game's picture (`super::art`: the user's
//!   own, Steam's hero, its built-in art, or its program's icon centred) under a gradient, its name
//!   (24/700), its state line and the pill "Auto clips in this game". On the Auto clips tab the
//!   state line says how the game's clips are made ([`sources`]): where its sources run, one chip
//!   per source, then the button of a push game (Remove or Set up, whose file the switch installs
//!   or deletes) and the (i). In the top right corner the picture chips ([`picture`]): Choose
//!   picture (Change picture once the game has its own) and, with an own picture, the X that
//!   removes it. Over the game's built-in art, its credit behind an info sign in the same row,
//!   before the chips ([`picture::credit`]).
//! - **How clips are made**, the (i) after the chips: a popover with the same list for every
//!   game ([`sources`]): each source with what it delivers, when and where, the HUD elements its
//!   screen rules read, the one step a game asks in Steam and the message of the game's
//!   integration. While the integration has a message, the button shows the warning sign instead
//!   of the info sign. The integration port holds for every game and sits in the gallery's head
//!   (`super::games`, Detection).
//! - **The badges** ([`badges`]): one row between the banner and the columns of the Auto clips tab:
//!   the facts its integration declares (`bsp_integration::Game:: auto_clip_facts`: Battlefield 6's
//!   "No REDSEC"), then a HUD game's needs, the game languages and the colour mode its auto clips
//!   work with (`logic::integrations::badges::needs`), a warning while the game is set to another.
//!   A game without badges has no row and keeps the page's height.
//! - **Two columns** (`2fr 1fr`): the targets (`targets`: the kinds the game declares) at the left;
//!   at the right the match data of a game with a match report ([`report`]), the match modes
//!   (CS2's) and "One clip per fight" (the fight's join and wait, the pause between clips, the
//!   day's limit).
//!
//! The fight rules are the game's own rules too (`crate::logic::rules`); the match modes and
//! the port are not rules of a set, so they stay with their game and with every push game.

mod badges;
pub(crate) mod head;
pub(crate) mod note;
pub(crate) mod picture;
mod report;
mod sources;
mod targets;

use bsp_i18n::{Text, t, text};
use bsp_model::game::{GameId, disable_auto_clips, enable_auto_clips};
use bsp_model::time::TimeSpan;
use egui::accesskit::Role;
use egui::{
    Color32, Mesh, Popup, PopupCloseBehavior, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons, style};
use ui_widgets::controls::toggles;
use ui_widgets::focus;

use super::art::{self, Kind};
use super::card::{self, Words};
use super::{bind, controls};
use crate::logic::fields::{Field, integration_field};
use crate::logic::lists::{self, Choices};
use crate::logic::{limits, rules};
use crate::page::{Page, SettingsPage};
use crate::save::When;
use crate::texts::{Dot, GameText, Tile};

/// A game page's tabs (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    AutoClips,
    Recording,
    Audio,
    /// An add-on's part, by its place in what the shell gave ([`crate::GamePart`]); the shell
    /// draws it.
    Own(usize),
}

impl Tab {
    pub(crate) fn label(self, page: &SettingsPage) -> &str {
        match self {
            Self::AutoClips => t!("tab.auto_clips"),
            Self::Recording => t!("page.recording"),
            Self::Audio => t!("page.audio"),
            Self::Own(at) => page.added.parts.get(at).map_or("", |part| part.title.as_str()),
        }
    }

    /// The tabs of `game`'s page, and the one that shows.
    pub(crate) fn of(page: &SettingsPage, game: &GameId) -> (Vec<Self>, Self) {
        let mut tabs = Vec::with_capacity(3 + page.added.parts.len());
        if page.texts.game(game).is_some() {
            tabs.push(Self::AutoClips);
        }
        tabs.extend([Self::Recording, Self::Audio]);
        let is_its = |part: &crate::GamePart| part.game.as_ref().is_none_or(|own| own == game);
        let parts = page.added.parts.iter().enumerate().filter(|(_, part)| is_its(part));
        tabs.extend(parts.map(|(at, _)| Self::Own(at)));
        let shown = if tabs.contains(&page.view.tab) { page.view.tab } else { Self::Recording };
        (tabs, shown)
    }
}
/// The banner's `height: 120px` inside its 1 px line (`box-sizing` is the browser's `content-box`,
/// so it is 122 high).
const BANNER: f32 = 120.0 + 2.0;
const BANNER_PAD: f32 = tokens::SPACE_XL;
/// The banner's button (`height: 28px`) and the pill's padding (`10px 14px`).
const BANNER_BUTTON: f32 = tokens::CONTROL_HEIGHT_SMALL;
const PILL_PAD: egui::Vec2 = vec2(14.0, 10.0);
const GAME_PILL: Text = text!("game.pill");
/// The popover's width (our own number: the list's longest line).
const POPOVER_WIDTH: f32 = 440.0;

/// The page head's row of `game`'s page (module doc, The head).
pub(crate) fn head(ui: &mut Ui, page: &mut SettingsPage, game: &GameId, now: f64) {
    let Some(tile) = page.texts.tile(game).cloned() else { return };
    let (tabs, tab) = Tab::of(page, game);
    head::show(ui, page, &tile, (&tabs, tab), now);
}

/// While the page shows an add-on's part: which, and the room for it.
pub(crate) fn part(ui: &Ui, page: &mut SettingsPage) -> Option<(GameId, usize, Rect)> {
    let game = page.view.game.clone()?;
    page.texts.tile(&game)?;
    let (_, Tab::Own(at)) = Tab::of(page, &game) else { return None };
    page.show_game(&game);
    Some((game, at, ui.max_rect()))
}

/// What a game's page has on top while it shows an add-on's part: the shell draws it at the start
/// of what scrolls there, without space between items, and the part right after it.
pub fn part_head(ui: &mut Ui, page: &mut SettingsPage) {
    let Some(game) = page.view.game.clone() else { return };
    let Some(tile) = page.texts.tile(&game).cloned() else { return };
    let now = ui.input(|input| input.time);
    let text = page.texts.game(&game).cloned();
    top(ui, page, (&tile, text.as_ref()), now);
    ui.add_space(super::LINE_GAP);
}

/// The top of every tab: the tabs where the head has no room for them, and the banner. The tab
/// that shows.
fn top(
    ui: &mut Ui,
    page: &mut SettingsPage,
    (tile, text): (&Tile, Option<&GameText>),
    now: f64,
) -> Tab {
    let (tabs, tab) = Tab::of(page, &tile.game.id);
    if head::tabs_below(ui, page, (&tabs, tab)) {
        ui.add_space(super::LINE_GAP);
    }
    banner(ui, page, tile, text.map(|text| (text, tab)), now);
    tab
}

pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, game: &GameId, now: f64) {
    // A game that left the gallery (its entry went, it stopped) has no page.
    let Some(tile) = page.texts.tile(game).cloned() else {
        page.view.game = None;
        return;
    };
    let text = page.texts.game(game).cloned();
    page.show_game(game);
    let tab = top(ui, page, (&tile, text.as_ref()), now);
    match (tab, &text) {
        (Tab::AutoClips, Some(text)) => {
            let hud = bsp_games::by_id(game).and_then(|game| game.hud.as_ref());
            let needs = match hud.zip(bsp_games::hud_needs(game)) {
                Some(needs) => page.game_settings.badges(ui.ctx(), &text.game, needs, now),
                None => &[][..],
            };
            let shown: Vec<_> = text.facts.iter().chain(needs).collect();
            if !shown.is_empty() {
                ui.add_space(tokens::SPACE_M);
                badges::row(ui, &shown);
            }
            ui.add_space(super::LINE_GAP);
            auto_clips(ui, page, game, text, now);
        }
        (tab, _) => {
            let which = if tab == Tab::Audio { Page::Audio } else { Page::Recording };
            ui.add_space(super::LINE_GAP);
            page.in_game(|page| super::lines(ui, page, which, now));
        }
    }
}

/// The Auto clips tab: the targets beside the match modes and the fight rules (module doc).
fn auto_clips(ui: &mut Ui, page: &mut SettingsPage, game: &GameId, text: &GameText, now: f64) {
    let narrow = ui.available_width() < super::two_columns();
    let left = |ui: &mut Ui, page: &mut SettingsPage| targets::show(ui, page, game, now);
    let right = |ui: &mut Ui, page: &mut SettingsPage| side(ui, page, game, text, now);
    if narrow {
        left(ui, page);
        ui.add_space(super::LINE_GAP);
        right(ui, page);
    } else {
        super::split(ui, page, (2.0, 1.0), left, Some(right));
    }
}

/// The banner (module doc): the picture, the name and the state of the game of `tile`; `auto` is
/// its auto clips' words and the tab that shows, for a game that has them.
fn banner(
    ui: &mut Ui,
    page: &mut SettingsPage,
    tile: &Tile,
    auto: Option<(&GameText, Tab)>,
    now: f64,
) {
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), BANNER), Sense::hover());
    let game = &tile.game;
    let picture = t!("game.banner", game = &game.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &picture));
    let corner = tokens::RADIUS_MEDIUM;
    let inside = rect.shrink(1.0);
    let shown = page.art.get(ui.ctx(), &game.id, Kind::Hero);
    match &shown {
        Some(shown) if !shown.is_icon() => {
            art::paint(ui, shown, inside, (corner - 1).into(), 0.3);
            gradient(ui, inside, palette.frame);
        }
        _ => {
            ui.painter().rect_filled(inside, corner - 1, palette.control);
            gradient(ui, inside, palette.frame);
            // An icon stays clear of the gradient, which only makes words readable on a picture.
            if let Some(icon) = &shown {
                art::paint(ui, icon, inside, (corner - 1).into(), 0.5);
            }
        }
    }
    ui.painter().rect_stroke(rect, corner, Stroke::new(1.0, palette.line), StrokeKind::Inside);
    // `padding: 0 24px` inside the 1 px line.
    let content = inside.shrink2(vec2(BANNER_PAD, 0.0));
    // The pill of a game with auto clips, on each of its tabs, and the picture chips in the top
    // right corner; the name's room ends before both.
    let right = match auto {
        Some((text, _)) => pill(ui, page, text, content, now).left(),
        None => content.right(),
    };
    let chips = picture::controls(ui, page, game, content);
    // The credit sign joins the chips' row, after them in Tab order.
    let chips = picture::credit(ui, game, shown.as_ref().map(|shown| shown.from), chips);
    let end = right.min(chips.left()) - tokens::SPACE_L;
    // The state line ends before the pill only: the chips sit above it in the corner.
    let line_end = right - tokens::SPACE_L;
    // The name over the state, 8 apart, centred in the banner.
    let room = (end - content.left()).max(0.0);
    let name = text::line(ui, &game.name, TypeRole::Display.font(), palette.text_primary, room);
    let line = BANNER_BUTTON.max(TypeRole::Body.line_height());
    let height = name.size().y + tokens::SPACE_S + line;
    let top = rect.center().y - height / 2.0;
    let name_rect = Rect::from_min_size(pos2(content.left(), top), name.size());
    let is_cut = name.elided;
    let id = ui.make_persistent_id(("ui-settings banner name", game.id.as_str()));
    let response = ui.interact(name_rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &game.name));
    ui.painter().galley(name_rect.min, name, palette.text_primary);
    if is_cut {
        response.on_hover_text(&game.name);
    }
    let middle = top + name_rect.height() + tokens::SPACE_S + line / 2.0;
    if let Some((text, Tab::AutoClips)) = auto {
        // The buttons after the line always show; the line gives way to them.
        let buttons = integration_width(ui, text);
        let after = sources::line(ui, text, (content.left(), middle, line_end - buttons));
        integration(ui, page, text, pos2(after, middle), now);
    } else {
        let words = tile.own_words();
        state_words(ui, &game.id, &words, (content.left(), middle, line_end));
    }
}

/// The banner's state on every tab but Auto clips: its dot and words, cut with an ellipsis
/// before `end` (a narrow window: the pill stands at the right); where they end.
fn state_words(
    ui: &Ui,
    game: &GameId,
    (words, dot): &(String, Dot),
    (left, middle, end): (f32, f32, f32),
) -> f32 {
    let palette = theme::palette(ui.ctx());
    let color = match dot {
        Dot::On => palette.success,
        Dot::Off => controls::quiet_dot(ui),
        Dot::Problem => palette.error,
    };
    card::dot(ui, pos2(left + tokens::STATUS_DOT / 2.0, middle), color);
    let start = left + 2.0 * tokens::STATUS_DOT;
    let room = (end - start).max(0.0);
    let galley = text::line(ui, words, TypeRole::Body.font(), palette.text_strong, room);
    let is_cut = galley.elided;
    let at = pos2(start, middle - galley.size().y / 2.0);
    let rect = Rect::from_min_size(at, galley.size());
    let id = ui.make_persistent_id(("ui-settings banner state", game.as_str()));
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(at, galley, palette.text_strong);
    if is_cut {
        let _shown = response.on_hover_text(words);
    }
    rect.right()
}

/// How wide the Auto clips tab's buttons after the state line are, with their gaps
/// ([`integration`]).
fn integration_width(ui: &Ui, text: &GameText) -> f32 {
    let words = text
        .banner_button
        .map_or(0.0, |button| button_width(ui, Face::Words(button.label())) + tokens::SPACE_S);
    tokens::SPACE_S + words + BANNER_BUTTON
}

/// After the Auto clips tab's state line: its integration's button (Remove or Set up for a push
/// game) and the (i) of how its clips are made.
fn integration(ui: &mut Ui, page: &mut SettingsPage, text: &GameText, after: Pos2, now: f64) {
    let middle = after.y;
    // The button's own 8 (`margin-left: 8px`).
    let mut left = after.x + tokens::SPACE_S;
    if let Some(button) = text.banner_button {
        let name = button.name(&text.game.name);
        let face = Face::Words(button.label());
        let response = small_button(ui, face, ("integration", &name), pos2(left, middle));
        left = response.rect.right() + tokens::SPACE_S;
        if response.clicked() {
            let profile = text.game.clone();
            if text.on {
                disable_auto_clips(&profile, &mut page.draft);
            } else {
                enable_auto_clips(&profile, &mut page.draft);
            }
            page.commit(Field::GameRules, When::Now, now);
        }
    }
    how_made(ui, page, text, pos2(left, middle), now);
}

/// What a banner button shows: words, or an icon in its ink on a square button.
#[derive(Clone, Copy)]
pub(crate) enum Face<'a> {
    Words(&'a str),
    Icon(icons::Icon, Color32),
}

/// The banner's 28 px button at `left_middle` on its dimmed fill, named `name`; `salt` keeps the
/// banner's buttons apart.
fn small_button(
    ui: &mut Ui,
    face: Face<'_>,
    (salt, name): (&str, &str),
    left_middle: Pos2,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let galley = match face {
        Face::Words(words) => Some(text::line(
            ui,
            words,
            TypeRole::Control.font(),
            palette.text_control,
            f32::INFINITY,
        )),
        Face::Icon(..) => None,
    };
    let size = vec2(button_width(ui, face), BANNER_BUTTON);
    let rect = Rect::from_min_size(pos2(left_middle.x, left_middle.y - size.y / 2.0), size);
    let id = ui.make_persistent_id(("ui-settings banner button", salt));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let resting = palette.control.gamma_multiply(0.8);
    let fill = ui_widgets::layout::row::state_fill(ui, &response, resting);
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
    if let Face::Icon(icon, ink) = face {
        ui_widgets::glyph::paint(ui, icon, rect.center(), tokens::ICON, ink);
    }
    if let Some(galley) = galley {
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, palette.text_control);
    }
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    response
}

/// A banner button's width: its words and their padding, or the square of an icon.
fn button_width(ui: &Ui, face: Face<'_>) -> f32 {
    let Face::Words(words) = face else { return BANNER_BUTTON };
    let ink = theme::palette(ui.ctx()).text_control;
    let galley = text::line(ui, words, TypeRole::Control.font(), ink, f32::INFINITY);
    galley.size().x + 2.0 * tokens::SPACE_M
}

/// The (i) at `left_middle` and its popover of how the game's clips are made (module doc).
fn how_made(ui: &mut Ui, page: &mut SettingsPage, text: &GameText, left_middle: Pos2, now: f64) {
    let palette = theme::palette(ui.ctx());
    let field = integration_field(&text.game.id);
    let (icon, ink) = if field.is_some_and(|field| page.message(field).is_some()) {
        (icons::WARNING, palette.warning)
    } else {
        (icons::INFO, palette.text_control)
    };
    let title = text.sources.title.as_str();
    let button = small_button(ui, Face::Icon(icon, ink), ("how made", title), left_middle);
    let button = button.on_hover_text(title);
    Popup::from_toggle_button_response(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(style::popup_frame(&palette).inner_margin(0))
        .width(POPOVER_WIDTH)
        .accessible_name(title)
        .show(|ui| {
            ui.set_width(POPOVER_WIDTH);
            card::inside(ui, Some(title), |ui, card| {
                sources::list(ui, text);
                // A push game the recorder hears nothing from (`IntegrationSilent`).
                if let Some(field) = field {
                    bind::message(ui, page, card, field, now);
                }
            });
        });
}

/// The pill "Auto clips in this game" at the right of `content`; its rect.
fn pill(ui: &mut Ui, page: &mut SettingsPage, text: &GameText, content: Rect, now: f64) -> Rect {
    let palette = theme::palette(ui.ctx());
    // 14/600 (the pill).
    let font = egui::FontId::new(TypeRole::Label.size(), TypeRole::Heading.family());
    let words = text::line(ui, GAME_PILL.get(), font.clone(), palette.text_primary, f32::INFINITY);
    let inner = vec2(
        words.size().x + tokens::SPACE_M + tokens::SWITCH.x,
        tokens::SWITCH.y.max(words.size().y),
    );
    let size = inner + 2.0 * PILL_PAD + vec2(2.0, 2.0);
    let rect = Rect::from_min_size(
        pos2(content.right() - size.x, content.center().y - size.y / 2.0),
        size,
    );
    let fill = palette.frame.gamma_multiply(0.7);
    ui.painter().rect(
        rect,
        tokens::RADIUS_MEDIUM,
        fill,
        Stroke::new(1.0, palette.line_strong),
        StrokeKind::Inside,
    );
    let left = rect.left() + 1.0 + PILL_PAD.x;
    let at = pos2(left, rect.center().y - words.size().y / 2.0);
    let label =
        controls::words(ui, ("game pill", GAME_PILL.get()), at, (font, palette.text_primary));
    let switch = Rect::from_min_size(
        pos2(
            rect.right() - 1.0 - PILL_PAD.x - tokens::SWITCH.x,
            rect.center().y - tokens::SWITCH.y / 2.0,
        ),
        tokens::SWITCH,
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(switch));
    let mut on = text.on;
    let name = t!("game.pill_name", game = &text.game.name);
    if toggles::switch(&mut child, &mut on, &name).labelled_by(label).changed() {
        let profile = text.game.clone();
        if on {
            enable_auto_clips(&profile, &mut page.draft);
        } else {
            disable_auto_clips(&profile, &mut page.draft);
        }
        page.commit(Field::GameRules, When::Now, now);
    }
    rect
}

/// The gradient over the picture: `linear-gradient(90deg, .92, .55 at 55 %, .85)` of the frame
/// colour.
fn gradient(ui: &Ui, rect: Rect, color: Color32) {
    let stops = [(0.0, 0.92), (0.55, 0.55), (1.0, 0.85)];
    let mut mesh = Mesh::default();
    for (at, alpha) in stops {
        let x = rect.left() + rect.width() * at;
        let shade = color.gamma_multiply(alpha);
        mesh.colored_vertex(pos2(x, rect.top()), shade);
        mesh.colored_vertex(pos2(x, rect.bottom()), shade);
    }
    for band in 0..2_u32 {
        let first = band * 2;
        mesh.add_triangle(first, first + 1, first + 2);
        mesh.add_triangle(first + 1, first + 3, first + 2);
    }
    ui.painter().with_clip_rect(rect).add(mesh);
}

/// The right column (module doc).
fn side(ui: &mut Ui, page: &mut SettingsPage, game: &GameId, text: &GameText, now: f64) {
    if let Some(words) = &text.report {
        report::show(ui, page, text, words, now);
        ui.add_space(super::COLUMN_GAP);
    }
    if !text.modes.is_empty() {
        modes(ui, page, text, now);
        ui.add_space(super::COLUMN_GAP);
    }
    fight(ui, page, game, now);
}

/// Match modes (module doc).
fn modes(ui: &mut Ui, page: &mut SettingsPage, text: &GameText, now: f64) {
    let head = Some(t!("group.modes_head"));
    card::group(ui, t!("group.modes"), head, |ui, card| {
        let game = &text.game.id;
        for mode in &text.modes {
            let mut on = page.draft.integrations.auto_clips_in(game, mode);
            let words = list_words(mode.label.get(), None);
            let changed = card.row(ui, words, tokens::LIST_ROW, |ui, label| {
                controls::switch(ui, &mut on, (mode.label.get(), label))
            });
            if changed {
                page.draft.integrations.set_auto_clips_in(game, mode, on);
                page.commit(Field::GameModes, When::Now, now);
            }
        }
        bind::message(ui, page, card, Field::GameModes, now);
    });
}

const fn list_words<'a>(label: &'a str, hint: Option<&'a str>) -> Words<'a> {
    Words { role: TypeRole::Field, ..Words::new(label, hint) }
}

/// One clip per fight (module doc): the game's own rules.
fn fight(ui: &mut Ui, page: &mut SettingsPage, game: &GameId, now: f64) {
    card::group(ui, t!("group.fight"), None, |ui, card| {
        let rules = rules::table(&page.draft.auto_clips, game);
        let buffer = limits::secs(page.draft.recording.replay_buffer);
        let join = lists::up_to(&lists::JOIN_SECS, buffer.min(120));
        // The shipped fight span is not stored, so the settings do not cut it to a shorter
        // replay buffer as they cut a stored one; the row shows what the buffer leaves of it.
        let fight_span = rules.fight_span.min(page.draft.recording.replay_buffer);
        let rows: [(&str, Field, Choices); 4] = [
            (t!("row.join"), Field::FightSpan, lists::span_choices(&join, fight_span)),
            (t!("row.wait"), Field::Watch, lists::span_choices(&lists::WAIT_SECS, rules.watch)),
            (
                t!("row.pause"),
                Field::Cooldown,
                lists::span_choices(&lists::PAUSE_SECS, rules.cooldown),
            ),
            (
                t!("row.per_day"),
                Field::DailyLimit,
                lists::size_choices(&lists::DAILY_GB, rules.daily_budget),
            ),
        ];
        for (label, field, choices) in rows {
            let picked = card.row(ui, list_words(label, None), tokens::SETTINGS_ROW, |ui, id| {
                controls::dropdown(ui, &choices, (label, id), tokens::PANEL_DROPDOWN_WIDTH)
            });
            if let Some(at) = picked {
                let span = |values: &[u32]| {
                    values.get(at).map(|secs| TimeSpan::from_secs(i64::from(*secs)))
                };
                rules::edit(&mut page.draft.auto_clips, game, |rules| match field {
                    Field::FightSpan => rules.fight_span = span(&join).unwrap_or(rules.fight_span),
                    Field::Watch => rules.watch = span(&lists::WAIT_SECS).unwrap_or(rules.watch),
                    Field::Cooldown => {
                        rules.cooldown = span(&lists::PAUSE_SECS).unwrap_or(rules.cooldown);
                    }
                    _ => {
                        if let Some(gb) = lists::DAILY_GB.get(at) {
                            rules.daily_budget = lists::of_gib(*gb);
                        }
                    }
                });
                page.commit(field, When::Now, now);
            }
            bind::message(ui, page, card, field, now);
        }
    });
}
