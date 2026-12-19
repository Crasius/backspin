//! Layout checks on a painted frame (UT-02): what egui painted and the accessibility tree say where
//! text is cut, drawn over other text, or where controls collide or leave the window.
//!
//! - **Cut text**: glyphs running past their clip rect sideways, cut without an ellipsis.
//!   Regions that clip by design ([`crate::surfaces`]) and text inputs are left out, as are cuts
//!   at the top and bottom, where scrolling views end.
//! - **Widening widgets**: a widget that asked for more width than its row had left and ends up
//!   cut (egui's `show_expand_width` marks, painted for the checked frame only).
//! - **Overlapping text**: two texts of one layer whose glyphs overlap, row by row.
//! - **Colliding controls**: two interactive siblings whose rects overlap without one holding the
//!   other.
//! - **Off-window**: a control or a popup frame running past the window's edge.
//! - **Elided without a tooltip** ([`untold_elisions`]): a text cut with "…" whose full wording
//!   does not show on hover.

use egui::accesskit::Role;
use egui::{Order, Pos2, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::painted::{self, Captured, OVERLAP, PaintedText, is_popup};
use crate::narrow;

/// Slack for anti-aliasing and pixel rounding.
const TOLERANCE: f32 = 1.0;

/// Every layout problem of the frame painted next, one line each.
pub fn inspect<S>(harness: &mut Harness<'_, S>) -> Vec<String> {
    let captured = painted::frame(harness);
    inspect_frame(harness, &captured)
}

/// Check layout and tooltips on the same captured frame. Hovering an elision changes the UI,
/// so the layout check comes first.
pub fn inspect_with_elisions<S>(harness: &mut Harness<'_, S>) -> Vec<String> {
    let captured = painted::frame(harness);
    let mut findings = inspect_frame(harness, &captured);
    findings.extend(elisions(harness, &captured));
    findings
}

fn inspect_frame<S>(harness: &Harness<'_, S>, captured: &Captured) -> Vec<String> {
    let inputs: Vec<Rect> =
        nodes(harness, is_text_input).into_iter().map(|(_, rect, _)| rect).collect();
    let is_exempt = |rect: Rect| {
        inputs.iter().any(|input| input.intersects(rect))
            || captured.exempt.iter().any(|region| region.intersects(rect))
    };
    let controls = nodes(harness, is_interactive);
    let mut findings = cut_texts(captured, &is_exempt);
    findings.extend(overlapping_texts(captured, &is_exempt));
    findings.extend(widened_widgets(captured, &is_exempt));
    findings.extend(popups_leaving_the_window(captured));
    findings.extend(stray_controls(&controls, captured.screen, &is_exempt));
    findings.sort();
    findings.dedup();
    findings
}

/// Texts cut with "…" whose full wording does not appear in a tooltip on hover: hovers each one
/// and waits past the tooltip delay. One line per text.
pub fn untold_elisions<S>(harness: &mut Harness<'_, S>) -> Vec<String> {
    let captured = painted::frame(harness);
    elisions(harness, &captured)
}

fn elisions<S>(harness: &mut Harness<'_, S>, captured: &Captured) -> Vec<String> {
    // An open popup takes the pointer; its own texts are checked once it is the page.
    if captured.texts.iter().any(|text| is_popup(text.layer)) {
        return Vec::new();
    }
    let mut elided: Vec<PaintedText> = captured
        .texts
        .iter()
        .filter(|text| {
            text.is_elided
                && text.visible().is_positive()
                && !captured.exempt.iter().any(|region| region.intersects(text.visible()))
        })
        .cloned()
        .collect();
    elided.sort_by(|a, b| a.text.cmp(&b.text));
    elided.dedup_by(|a, b| a.text == b.text);
    let mut findings = Vec::new();
    for text in elided {
        harness.hover_at(text.visible().center());
        harness.step();
        // Advance the input clock to the tooltip's deadline. The first pass at
        // that time measures the popup, then the capture sees it in place.
        let delay = harness.ctx.global_style().interaction.tooltip_delay;
        let due = harness.ctx.input(|input| input.time + f64::from(delay));
        harness.input_mut().time = Some(due);
        harness.step();
        harness.input_mut().time = None;
        let has_tooltip =
            painted::frame(harness).texts.iter().any(|tip| tip.layer.order == Order::Tooltip);
        if !has_tooltip {
            findings.push(format!(
                "elided text {:?} {} has no tooltip",
                short(&text.text),
                show(text.ink)
            ));
        }
        harness.event(egui::Event::PointerGone);
        harness.run_steps(3);
    }
    findings
}

/// Name and rect (in points) of the accessibility nodes whose role is wanted, with their
/// parent's id.
fn nodes<S>(
    harness: &Harness<'_, S>,
    is_wanted: impl Fn(Role) -> bool,
) -> Vec<(String, Rect, Option<String>)> {
    let pixels_per_point = f64::from(harness.ctx.pixels_per_point());
    harness
        .query_all_by(|node| is_wanted(node.role()))
        .filter_map(|node| {
            let accesskit = node.accesskit_node();
            let bounds = accesskit.bounding_box()?;
            let point = |x: f64, y: f64| {
                Pos2::new(narrow(x / pixels_per_point), narrow(y / pixels_per_point))
            };
            let rect = Rect::from_min_max(point(bounds.x0, bounds.y0), point(bounds.x1, bounds.y1));
            let name = accesskit
                .label()
                .or_else(|| accesskit.value())
                .unwrap_or_else(|| format!("{:?}", accesskit.role()));
            let parent = node.parent().map(|parent| format!("{:?}", parent.accesskit_node().id()));
            Some((name, rect, parent))
        })
        .collect()
}

fn is_interactive(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::Link
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Tab
            | Role::MenuItem
            | Role::MenuItemRadio
            | Role::MenuItemCheckBox
            | Role::ComboBox
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::Slider
            | Role::SpinButton
    )
}

fn is_text_input(role: Role) -> bool {
    matches!(role, Role::TextInput | Role::MultilineTextInput | Role::SearchInput)
}

/// Texts whose glyphs run past their clip; only sideways: scrolling views cut rows at their top
/// and bottom edges by design.
fn cut_texts(captured: &Captured, is_exempt: &dyn Fn(Rect) -> bool) -> Vec<String> {
    let mut findings = Vec::new();
    for text in &captured.texts {
        let (ink, clip) = (text.ink, text.clip);
        if !ink.intersects(clip) || is_exempt(ink) {
            continue;
        }
        if ink.left() < clip.left() - TOLERANCE || ink.right() > clip.right() + TOLERANCE {
            findings.push(format!(
                "cut text {:?}: glyphs {} past the clip {}",
                short(&text.text),
                show(ink),
                show(clip)
            ));
        }
    }
    findings
}

/// Visible texts on one layer that paint over each other.
fn overlapping_texts(captured: &Captured, is_exempt: &dyn Fn(Rect) -> bool) -> Vec<String> {
    let visible: Vec<&PaintedText> = captured
        .texts
        .iter()
        .filter(|text| text.visible().is_positive() && !is_exempt(text.visible()))
        .collect();
    let mut findings = Vec::new();
    for (index, a) in visible.iter().enumerate() {
        for b in visible.iter().skip(index + 1) {
            if a.layer != b.layer || (a.text == b.text && a.ink == b.ink) {
                continue;
            }
            if a.overlaps(b) {
                findings.push(format!(
                    "overlapping text {:?} {} and {:?} {}",
                    short(&a.text),
                    show(a.ink),
                    short(&b.text),
                    show(b.ink)
                ));
            }
        }
    }
    findings
}

/// egui grows a column to its widest child, so one widget wider than its room widens everything
/// after it: report the widget itself. Only those that end up cut: a wrapping row moves a widget
/// that does not fit to the next line.
#[expect(
    clippy::float_cmp,
    reason = "a room's end line and the widget share the edges egui painted them with, exactly"
)]
fn widened_widgets(captured: &Captured, is_exempt: &dyn Fn(Rect) -> bool) -> Vec<String> {
    let is_cut = |(rect, clip): &&(Rect, Rect)| {
        rect.intersects(*clip)
            && (rect.left() < clip.left() - TOLERANCE || rect.right() > clip.right() + TOLERANCE)
    };
    let mut findings = Vec::new();
    for (rect, _) in captured.widening.iter().filter(is_cut).filter(|(rect, _)| !is_exempt(*rect)) {
        let room = captured
            .room_ends
            .iter()
            .find(|(x, span)| {
                *x > rect.left()
                    && *x < rect.right()
                    && span.min == rect.top()
                    && span.max == rect.bottom()
            })
            .map_or(String::from("?"), |(x, _)| format!("{:.0}", x - rect.left()));
        let inside = captured
            .texts
            .iter()
            .find(|text| {
                rect.expand(TOLERANCE).contains_rect(text.ink)
                    || rect.intersects(text.ink) && text.ink.width() <= rect.width()
            })
            .map(|text| short(&text.text))
            .unwrap_or_default();
        findings
            .push(format!("widget {inside:?} {} is wider than its room of {room}", show(*rect)));
    }
    findings
}

/// Popup frames the window cuts off.
fn popups_leaving_the_window(captured: &Captured) -> Vec<String> {
    let screen = captured.screen;
    captured
        .popups
        .iter()
        .filter(|(_, rect, clip)| {
            !screen.expand(TOLERANCE).contains_rect(*rect)
                && rect.intersects(screen)
                && is_cut_by_the_window(*rect, *clip, screen)
        })
        .map(|(layer, rect, _)| {
            format!(
                "popup frame {} of {:?} leaves the window {}",
                show(*rect),
                layer.id,
                show(screen)
            )
        })
        .collect()
}

/// The window's edge, not a scroll area inside the popup, cuts `rect`: on a side where `rect`
/// leaves the window, its clip reaches that edge.
fn is_cut_by_the_window(rect: Rect, clip: Rect, screen: Rect) -> bool {
    (rect.top() < screen.top() - TOLERANCE && clip.top() <= screen.top() + TOLERANCE)
        || (rect.bottom() > screen.bottom() + TOLERANCE
            && clip.bottom() >= screen.bottom() - TOLERANCE)
        || (rect.left() < screen.left() - TOLERANCE && clip.left() <= screen.left() + TOLERANCE)
        || (rect.right() > screen.right() + TOLERANCE && clip.right() >= screen.right() - TOLERANCE)
}

/// Controls that run past the window's sides, and sibling controls that overlap.
fn stray_controls(
    controls: &[(String, Rect, Option<String>)],
    screen: Rect,
    is_exempt: &dyn Fn(Rect) -> bool,
) -> Vec<String> {
    let mut findings = Vec::new();
    for (name, rect, _) in controls {
        let sideways =
            rect.left() < screen.left() - TOLERANCE || rect.right() > screen.right() + TOLERANCE;
        if sideways && rect.intersects(screen) && !is_exempt(*rect) {
            findings.push(format!(
                "control {:?} {} runs past the window {}",
                short(name),
                show(*rect),
                show(screen)
            ));
        }
    }
    for (index, (a_name, a, a_parent)) in controls.iter().enumerate() {
        for (b_name, b, b_parent) in controls.iter().skip(index + 1) {
            if a_parent != b_parent || a.contains_rect(*b) || b.contains_rect(*a) {
                continue;
            }
            let overlap = a.intersect(*b);
            if overlap.width() > OVERLAP && overlap.height() > OVERLAP && !is_exempt(overlap) {
                findings.push(format!(
                    "controls {:?} {} and {:?} {} overlap",
                    short(a_name),
                    show(*a),
                    short(b_name),
                    show(*b)
                ));
            }
        }
    }
    findings
}

fn short(text: &str) -> String {
    let flat = text.replace('\n', " ");
    if flat.chars().count() > 48 {
        format!("{}…", flat.chars().take(47).collect::<String>())
    } else {
        flat
    }
}

fn show(rect: Rect) -> String {
    format!("[{:.0},{:.0} {:.0}x{:.0}]", rect.left(), rect.top(), rect.width(), rect.height())
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2};

    use super::is_cut_by_the_window;

    #[test]
    fn only_the_window_edge_cuts_a_popup() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
        let popup = Rect::from_min_max(pos2(700.0, 100.0), pos2(900.0, 200.0));
        assert!(is_cut_by_the_window(popup, screen, screen), "clipped by the window");
        let inner = Rect::from_min_max(pos2(700.0, 100.0), pos2(780.0, 200.0));
        assert!(!is_cut_by_the_window(popup, inner, screen), "its own scroll view clips it");
    }
}
