//! What an author wants to know of a node: where it is made, how large it is, in which states, and
//! which line of its look counts.

use backspin_contract::view::State;
use bsp_view::{Drawn, Pos};
use egui::accesskit::Role;
use egui::{Pos2, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_widgets::controls::chips::{self, Tone, Word};
use ui_widgets::elide;

use crate::shot::state_name;

pub(super) const WIDTH: f32 = 280.0;
const PAD: f32 = tokens::SPACE_L;
/// The column of the names of what a look says.
const NAMES: f32 = 96.0;

/// What is on top at `at`.
pub(super) fn under(drawn: &[Drawn], at: Pos2) -> Option<&Drawn> {
    drawn.iter().rev().find(|own| own.rect.holds(Pos::new(at.x, at.y)))
}

/// Draws a line around `own`, stronger for the one that is held.
pub(super) fn outline(ui: &Ui, own: &Drawn, is_held: bool) {
    let bsp_view::Rect { min, max } = own.rect;
    let rect = Rect::from_min_max(pos2(min.x, min.y), pos2(max.x, max.y));
    let accent = theme::palette(ui.ctx()).accent;
    let width = if is_held { tokens::RING_WIDTH } else { 1.0 };
    ui.painter().rect_filled(rect, 0, accent.gamma_multiply(0.08));
    ui.painter().rect_stroke(rect, 0, Stroke::new(width, accent), StrokeKind::Inside);
}

/// Draws the panel for `own` in the room of `ui`.
pub(super) fn show(ui: &mut Ui, own: Option<&Drawn>) {
    let inner = ui.max_rect().shrink(PAD);
    ui_widgets::within(ui, inner, |ui| {
        ui.spacing_mut().item_spacing = vec2(tokens::SPACE_XS, 0.0);
        let Some(own) = own else {
            let ink = theme::palette(ui.ctx()).text_secondary;
            let words = "Point at something. A click holds it.";
            let label = egui::RichText::new(words).font(TypeRole::Body.font()).color(ink);
            ui.label(label);
            return;
        };
        let area = egui::ScrollArea::vertical().id_salt("inspector").auto_shrink(false);
        area.show(ui, |ui| about(ui, own));
    });
}

fn about(ui: &mut Ui, own: &Drawn) {
    let palette = theme::palette(ui.ctx());
    elide::label(ui, &own.kind, TypeRole::Heading, palette.text_primary);
    ui.add_space(tokens::SPACE_S);
    if !own.source.is_empty() {
        chips::copy_chip(ui, "Source", &shown_source(&own.source), ui.available_width());
    }
    ui.add_space(tokens::SPACE_S);
    let size = |[x, y]: [f32; 2]| format!("{x:.0} × {y:.0}");
    line(ui, "Size", &[size([own.size.x, own.size.y])]);
    line(ui, "Room", &[size([own.room.x, own.room.y])]);
    let states = own.states.iter().filter(|own| !is_of_the_window(**own));
    let states: Vec<String> = states.map(|own| state_name(*own).replace('-', " ")).collect();
    if !states.is_empty() {
        section(ui, "States");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(tokens::SPACE_XS, tokens::SPACE_XS);
            for own in &states {
                Word { text: own, icon: None, tone: Tone::Neutral }.show(ui);
            }
        });
    }
    if !own.lines.is_empty() {
        section(ui, "Look");
        for own in &own.lines {
            let over = own.over.iter().map(|own| format!("over {own}"));
            let lines: Vec<String> = std::iter::once(own.by.clone()).chain(over).collect();
            line(ui, own.what, &lines);
        }
    }
}

/// Those that are true of all of it: no news about one node.
const fn is_of_the_window(own: State) -> bool {
    matches!(
        own,
        State::Light
            | State::Dark
            | State::LessMotion
            | State::WindowBehind
            | State::GameRuns
            | State::HostGone
    )
}

/// `/` on every machine, and without the way to a crate that lies elsewhere.
pub(super) fn shown_source(own: &str) -> String {
    let own = own.replace('\\', "/");
    let crates = own.rfind("/src/").and_then(|at| own.get(..at)?.rfind('/'));
    match crates.filter(|_| own.contains(':') && own.get(1..2) == Some(":")) {
        Some(at) => own.get(at + 1..).unwrap_or(&own).to_owned(),
        None => own,
    }
}

fn section(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    ui.add_space(tokens::SPACE_L);
    elide::label(ui, words, TypeRole::Section, ink);
    ui.add_space(tokens::SPACE_S);
}

/// `fill  when(Hover)`, and fainter under it the lines it stands over.
fn line(ui: &mut Ui, name: &str, lines: &[String]) {
    let palette = theme::palette(ui.ctx());
    let step = TypeRole::Body.line_height();
    let high = step.mul_add(rows(lines.len()), tokens::SPACE_S);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
    let words = format!("{name}: {}", lines.join(", "));
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.as_str()));
    let font = || TypeRole::Body.font();
    let name = text::line(ui, name, font(), palette.text_secondary, NAMES - tokens::SPACE_S);
    ui.painter().galley(rect.min, name, palette.text_secondary);
    let room = rect.width() - NAMES;
    let mut is_cut = false;
    let mut top = rect.top();
    for (at, words) in lines.iter().enumerate() {
        let ink = if at == 0 { palette.text_primary } else { palette.text_faint };
        let own = text::line(ui, words, font(), ink, room);
        is_cut |= own.elided;
        ui.painter().galley(pos2(rect.left() + NAMES, top), own, ink);
        top += step;
    }
    if is_cut {
        response.on_hover_text(lines.join("\n"));
    }
}

fn rows(count: usize) -> f32 {
    u16::try_from(count).unwrap_or(u16::MAX).into()
}
