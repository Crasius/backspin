//! How a game's auto clips are made, on its banner (`crate::logic::integrations::sources`):
//!
//! - **The state line** ([`line()`]): where the sources run ("On this PC", "Partly online",
//!   "Auto clips off"), or the recorder's problem with the game's integration in its words after
//!   the error dot; a thin rule; then one chip per source in the list's order: a dot, the
//!   source's sign, its name and, unless it is on, its state word ("paused", "off"), so a state
//!   never lives in the dot's colour alone. A chip sits on the banner's dimmed fill like the
//!   banner's buttons, takes keyboard focus and shows its sentence (what it reads, delivers, when
//!   and where) on hover and on focus. Where the line has no room, the words give way first
//!   (an ellipsis, the summary as their tooltip), then the chips drop their names (the dot, the
//!   sign and a state word stay; the name is the chip's tooltip and accessible name), then the
//!   chips at the end; the list behind the (i) names every source.
//! - **The list** ([`list()`], behind the (i)): "How clips are made in {game}", one block per
//!   source with its sign, name and state word, its line "delivers, when. Where.", and under the
//!   HUD its elements (name, place in faint, what it gives at the right). A push game's step in
//!   Steam stands under its source, and a message of the game's integration at the foot.

use egui::accesskit::Role;
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::focus;

use crate::logic::integrations::sources::{Source, State};
use crate::texts::GameText;
use crate::ui::{controls, wrap};

/// A chip's height (our own number: the banner's 28 px buttons, 2 less so they read as chips).
const CHIP: f32 = 26.0;
/// Inside a chip, before the dot and after the words.
const CHIP_PAD: f32 = tokens::SPACE_S;
/// Between a chip's dot, sign, name and state word.
const CHIP_GAP: f32 = tokens::GAP_6;
/// The rule between the words and the chips (our own number).
const RULE: f32 = 14.0;
/// The least room of the words before the chips drop their names (our own number: a short word
/// and its ellipsis).
const LEAST_WORDS: f32 = 64.0;
/// The list's inset and the gap between its lines (our own numbers, the cards' row inset).
const INSET: f32 = tokens::SPACE_L;
const LINE_GAP: f32 = tokens::SPACE_XS;

/// The sign of a source's kind.
const fn sign(source: &Source) -> icons::Icon {
    use bsp_model::game::GameSource;
    match source.kind {
        GameSource::LocalApiPush => icons::BROADCAST,
        GameSource::LocalApiPoll => icons::LIGHTNING,
        GameSource::StatsFiles => icons::TROPHY,
        GameSource::LogFile => icons::STACK,
        GameSource::MatchReport => icons::CLOUD,
        GameSource::ScreenRules => icons::MONITOR,
    }
}

/// The dot of `state`: the success ink on, the warning ink paused, the quiet dot off.
fn dot_color(ui: &Ui, state: State) -> Color32 {
    let palette = theme::palette(ui.ctx());
    match state {
        State::On => palette.success,
        State::Paused => palette.warning,
        State::Off => controls::quiet_dot(ui),
    }
}

/// A chip's accessible name: "HUD, paused".
pub(crate) fn chip_name(source: &Source) -> String {
    format!("{}, {}", source.name, source.state.word().to_lowercase())
}

/// How wide the chip of `source` is; a `compact` chip leaves its name to its tooltip.
fn chip_width(ui: &Ui, source: &Source, compact: bool) -> f32 {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Control.font();
    let name = if compact {
        0.0
    } else {
        CHIP_GAP + text::line(ui, &source.name, font, palette.text_control, f32::INFINITY).size().x
    };
    let state = if source.state == State::On {
        0.0
    } else {
        let word = source.state.word().to_lowercase();
        let small = TypeRole::Small.font();
        CHIP_GAP + text::line(ui, &word, small, palette.text_secondary, f32::INFINITY).size().x
    };
    CHIP_PAD + tokens::STATUS_DOT + CHIP_GAP + tokens::ICON_SMALL + name + state + CHIP_PAD
}

/// The state line of `text`'s game from `left` on the banner's `middle` line, ending before
/// `end` (module doc, The state line); where it ends.
pub(crate) fn line(ui: &Ui, text: &GameText, (left, middle, end): (f32, f32, f32)) -> f32 {
    let palette = theme::palette(ui.ctx());
    let sources = &text.sources;
    let (words, dot) = match &text.problem {
        Some(problem) => (problem.as_str(), Some(palette.error)),
        None => (sources.lead.as_str(), None),
    };
    let start = left + dot.map_or(0.0, |_| 2.0 * tokens::STATUS_DOT);
    let rule = tokens::SPACE_M + 1.0 + tokens::SPACE_M;
    let widths = |compact| -> Vec<f32> {
        sources.list.iter().map(|source| chip_width(ui, source, compact)).collect()
    };
    let total = |chips: &[f32]| chips.iter().map(|width| width + tokens::SPACE_S).sum::<f32>();
    // The words keep at least a few letters before the chips drop their names.
    let full = widths(false);
    let compact = end - start - rule - total(&full) < LEAST_WORDS;
    let chips = if compact { widths(true) } else { full };
    let room = (end - start - rule - total(&chips)).max(0.0);
    let galley = text::line(ui, words, TypeRole::Body.font(), palette.text_strong, room);
    if let Some(color) = dot {
        crate::ui::card::dot(ui, pos2(left + tokens::STATUS_DOT / 2.0, middle), color);
    }
    let at = pos2(start, middle - galley.size().y / 2.0);
    let rect = Rect::from_min_size(at, galley.size());
    let id = ui.make_persistent_id(("ui-settings banner state", text.game.id.as_str()));
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(at, galley, palette.text_strong);
    // The whole sentence, which also names the sources a cut line leaves out.
    let tip = if text.problem.is_some() { words } else { sources.summary.as_str() };
    let _shown = response.on_hover_text(tip);
    let mut x = rect.right() + tokens::SPACE_M;
    let stroke = Stroke::new(1.0, palette.line_strong);
    ui.painter().vline(x + 0.5, (middle - RULE / 2.0)..=(middle + RULE / 2.0), stroke);
    x += 1.0 + tokens::SPACE_M;
    for (source, width) in sources.list.iter().zip(chips) {
        if x + width > end {
            break;
        }
        let rect = Rect::from_min_size(pos2(x, middle - CHIP / 2.0), vec2(width, CHIP));
        chip(ui, text, source, rect, compact);
        x += width + tokens::SPACE_S;
    }
    x - tokens::SPACE_S
}

/// One chip in `rect`, without its name when `compact` (module doc, The state line).
fn chip(ui: &Ui, text: &GameText, source: &Source, rect: Rect, compact: bool) {
    let palette = theme::palette(ui.ctx());
    let name = chip_name(source);
    let id =
        ui.make_persistent_id(("ui-settings source chip", text.game.id.as_str(), &source.name));
    let response = ui.interact(rect, id, Sense::focusable_noninteractive());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
    let fill = palette.control.gamma_multiply(0.8);
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
    let middle = rect.center().y;
    let mut x = rect.left() + CHIP_PAD;
    crate::ui::card::dot(
        ui,
        pos2(x + tokens::STATUS_DOT / 2.0, middle),
        dot_color(ui, source.state),
    );
    x += tokens::STATUS_DOT + CHIP_GAP;
    let ink = palette.text_control;
    ui_widgets::glyph::paint(
        ui,
        sign(source),
        pos2(x + tokens::ICON_SMALL / 2.0, middle),
        tokens::ICON_SMALL,
        ink,
    );
    x += tokens::ICON_SMALL;
    if !compact {
        let words = text::line(ui, &source.name, TypeRole::Control.font(), ink, f32::INFINITY);
        x += CHIP_GAP;
        let width = words.size().x;
        ui.painter().galley(pos2(x, middle - words.size().y / 2.0), words, ink);
        x += width;
    }
    if source.state != State::On {
        let word = source.state.word().to_lowercase();
        let faint = palette.text_secondary;
        let state = text::line(ui, &word, TypeRole::Small.font(), faint, f32::INFINITY);
        let at = pos2(x + CHIP_GAP, middle - state.size().y / 2.0);
        ui.painter().galley(at, state, faint);
    }
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    // A hover shows the tooltip after egui's delay; keyboard focus has no pointer to wait for.
    if response.has_focus() && focus::is_visible(ui.ctx()) && !response.hovered() {
        response.show_tooltip_text(&source.tip);
    }
    let _shown = response.on_hover_text(&source.tip);
}

/// The list behind the (i) (module doc, The list), at the popover's width.
pub(crate) fn list(ui: &mut Ui, text: &GameText) {
    let palette = theme::palette(ui.ctx());
    for (at, source) in text.sources.list.iter().enumerate() {
        if at > 0 {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(
                rect.x_range(),
                rect.center().y,
                Stroke::new(1.0, palette.line_soft),
            );
        }
        ui.add_space(tokens::SPACE_M);
        head(ui, source);
        ui.add_space(LINE_GAP);
        paragraph(ui, &source.line, palette.text_secondary, INSET + tokens::ICON + CHIP_GAP);
        let setup = text
            .setup
            .as_deref()
            .filter(|_| source.kind == bsp_model::game::GameSource::LocalApiPush);
        if let Some(step) = setup {
            ui.add_space(LINE_GAP);
            let words = format!("One step in Steam: {step}");
            paragraph(ui, &words, palette.text_strong, INSET + tokens::ICON + CHIP_GAP);
        }
        for element in &source.elements {
            ui.add_space(tokens::SPACE_S);
            element_row(ui, element);
        }
        ui.add_space(tokens::SPACE_M);
    }
}

/// A source's head: its sign and name at the left, its dot and state word at the right.
fn head(ui: &mut Ui, source: &Source) {
    let palette = theme::palette(ui.ctx());
    let height = TypeRole::Label.line_height();
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let label = format!("{}: {}", source.name, source.state.word());
    response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &label));
    let middle = rect.center().y;
    let left = rect.left() + INSET;
    let ink = palette.text_secondary;
    ui_widgets::glyph::paint(
        ui,
        sign(source),
        pos2(left + tokens::ICON / 2.0, middle),
        tokens::ICON,
        ink,
    );
    let font = egui::FontId::new(TypeRole::Label.size(), TypeRole::Heading.family());
    let name = text::line(ui, &source.name, font, palette.text_primary, f32::INFINITY);
    let at = pos2(left + tokens::ICON + CHIP_GAP, middle - name.size().y / 2.0);
    ui.painter().galley(at, name, palette.text_primary);
    let word = text::line(
        ui,
        source.state.word(),
        TypeRole::Small.font(),
        palette.text_strong,
        f32::INFINITY,
    );
    let right = rect.right() - INSET;
    let word_at = pos2(right - word.size().x, middle - word.size().y / 2.0);
    let dot_x = word_at.x - CHIP_GAP - tokens::STATUS_DOT / 2.0;
    crate::ui::card::dot(ui, pos2(dot_x, middle), dot_color(ui, source.state));
    ui.painter().galley(word_at, word, palette.text_strong);
}

/// `words` wrapped in `ink` from `indent` to the list's inset at the right.
fn paragraph(ui: &mut Ui, words: &str, ink: Color32, indent: f32) {
    let room = (ui.available_width() - indent - INSET).max(1.0);
    let body = wrap::wrapped(ui, words, TypeRole::Small.font(), ink, room);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), body.size().y), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(pos2(rect.left() + indent, rect.top()), body, ink);
}

/// One HUD element: its name and place at the left, what it gives at the right.
fn element_row(ui: &mut Ui, element: &crate::logic::integrations::sources::Element) {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let height = TypeRole::Small.line_height();
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let label = format!("{}, {}: {}", element.name, element.place, element.gives);
    response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &label));
    let left = rect.left() + INSET + tokens::ICON + CHIP_GAP;
    let right = rect.right() - INSET;
    let gives = text::line(ui, &element.gives, font.clone(), palette.text_secondary, f32::INFINITY);
    let gives_at = pos2(right - gives.size().x, rect.top());
    let room = (gives_at.x - tokens::SPACE_M - left).max(0.0);
    let name = text::line(ui, element.name, font.clone(), palette.text_primary, room);
    let place_left = left + name.size().x + tokens::SPACE_XS;
    let place_room = (gives_at.x - tokens::SPACE_M - place_left).max(0.0);
    let place = text::line(ui, element.place, font, palette.text_faint, place_room);
    ui.painter().galley(pos2(left, rect.top()), name, palette.text_primary);
    ui.painter().galley(pos2(place_left, rect.top()), place, palette.text_faint);
    ui.painter().galley(gives_at, gives, palette.text_secondary);
}
