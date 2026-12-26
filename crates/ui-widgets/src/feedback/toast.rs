//! Draws the standing toasts of `ui_theme::toasts::Toasts` in the free rect the caller passes (the
//! part of the window no panel, player bar or dialog covers, UL-14): stacked up from its
//! bottom-right corner, the newest at the bottom, each as tall as its own wrapped text and action
//! row, measured before it is placed.
//!
//! Everything stands on two lines: the icons (the severity's and the first action's) in one column
//! at the inner padding, the words (the text and the first action's label) in the next. The dismiss
//! cross mirrors the severity's icon at the right padding, on the text's first line. A button's own
//! padding hangs out over those lines, so its fill on hover surrounds what stands on them.
//!
//! A toast arrives with a short rise and fade, waits while the pointer rests on it, and leaves when
//! its time is up; `Toasts::tick` gives the next deadline, so standing toasts cost one frame when
//! one leaves, not a frame per second. An error stands until the user takes a way out or dismisses
//! it. A way out that fails (Explorer did not open) becomes an error toast of its own with the
//! reason to copy.

use std::sync::Arc;

use bsp_i18n::{t, text};
use egui::accesskit::Role;
use egui::{
    Align, Area, Context, Galley, Id, Layout, Order, Rect, Sense, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::narrow;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons, motion, style};
use ui_theme::toasts::{Severity, Toast, ToastAction, Toasts, WaysOut};

use crate::controls::buttons::{Button, ICON_GAP};

/// A toast's width at most, its inner padding, and the gap between toasts and to the free rect's
/// edges (our own numbers).
pub const TOAST_WIDTH: f32 = 360.0;
const PADDING: f32 = tokens::SPACE_M;
const GAP: f32 = tokens::SPACE_S;
const EDGE: f32 = tokens::SPACE_L;
/// How far a toast rises while it arrives.
const RISE: f32 = 8.0;
/// The dismiss button in the top-right corner; the text keeps clear of it.
const CLOSE: f32 = tokens::CONTROL_HEIGHT_SMALL;
/// How far an action's button reaches over its icon above and below: into the padding, so the icon
/// stands as far from the toast's bottom as the severity's from its top.
const OVERHANG: f32 = (tokens::CONTROL_HEIGHT_SMALL - icons::SIZE) / 2.0;

/// What the user did to a toast this frame.
enum Took {
    Action(u64, usize),
    Dismiss(u64),
}

/// The toasts in `free`; the rect they cover (nothing when none stands).
pub fn show(ctx: &Context, toasts: &mut Toasts, free: Rect) -> Rect {
    let now = ctx.input(|input| input.time);
    if let Some(next) = toasts.tick(now) {
        ctx.request_repaint_after_secs(narrow(next));
    }
    let palette = theme::palette(ctx);
    let width = TOAST_WIDTH.min(free.width() - 2.0 * EDGE);
    if toasts.is_empty() || width <= 0.0 {
        return Rect::NOTHING;
    }
    let mut bottom = free.bottom() - EDGE;
    let mut covered = Rect::NOTHING;
    let mut took = None;
    let mut held = Vec::new();
    // Newest at the bottom: lay out from the newest up.
    let standing: Vec<&Toast> = toasts.standing().collect();
    for toast in standing.into_iter().rev() {
        let text = wrapped(
            ctx,
            toast.text(),
            width - 2.0 * PADDING - icons::SIZE - ICON_GAP - CLOSE,
            palette.text_primary,
        );
        let height = toast_height(&text, !toast.actions().is_empty());
        let rect = Rect::from_min_size(
            pos2(free.right() - EDGE - width, bottom - height),
            vec2(width, height),
        );
        bottom = rect.top() - GAP;
        covered = covered.union(rect);
        let (hovered, action) = draw(ctx, toast, rect, text, &palette);
        if hovered {
            held.push(toast.id());
        }
        took = took.or(action);
    }
    for id in held {
        toasts.hold(id, now);
    }
    match took {
        Some(Took::Dismiss(id)) => toasts.dismiss(id),
        Some(Took::Action(id, index)) => {
            if let Some(action) = toasts.take_action(id, index) {
                run(ctx, toasts, action, now);
            }
        }
        None => {}
    }
    covered
}

fn run(ctx: &Context, toasts: &mut Toasts, action: ToastAction, now: f64) {
    let label = action.label().to_owned();
    if let Err(error) = action.run(ctx) {
        let reason = error.to_string();
        toasts.error(
            now,
            t!("toast.failed", label, reason = &reason),
            WaysOut::new(ToastAction::copy(text!("toast.copy_details"), reason)),
        );
    }
}

fn wrapped(ctx: &Context, text: &str, width: f32, color: egui::Color32) -> Arc<Galley> {
    ctx.fonts_mut(|fonts| {
        fonts.layout(text.to_owned(), TypeRole::Body.font(), color, width.max(0.0))
    })
}

fn toast_height(text: &Galley, has_actions: bool) -> f32 {
    let line = text.size().y.max(icons::SIZE);
    let row = tokens::SPACE_S + tokens::CONTROL_HEIGHT_SMALL - OVERHANG;
    let actions = if has_actions { row } else { 0.0 };
    2.0 * PADDING + line + actions
}

fn severity_glyph(severity: Severity, palette: &Palette) -> (icons::Icon, egui::Color32) {
    match severity {
        Severity::Info => (icons::INFO, palette.text_secondary),
        Severity::Success => (icons::CHECK_CIRCLE, palette.success),
        Severity::Warning => (icons::WARNING, palette.warning),
        Severity::Error => (icons::WARNING_CIRCLE, palette.error),
    }
}

/// One toast at `rect`: whether the pointer rests on it, and what the user took.
fn draw(
    ctx: &Context,
    toast: &Toast,
    rect: Rect,
    text: Arc<Galley>,
    palette: &Palette,
) -> (bool, Option<Took>) {
    let id = Id::unique("ui-widgets toast").with(toast.id());
    let arrived = motion::progress(ctx, id.with("arrive"), true, motion::REVEAL);
    let at = rect.translate(vec2(0.0, RISE * (1.0 - arrived)));
    let mut took = None;
    let area = Area::new(id).order(Order::Foreground).fixed_pos(at.min).show(ctx, |ui| {
        ui.multiply_opacity(arrived);
        let (frame, response) = ui.allocate_exact_size(at.size(), Sense::hover());
        let role = if toast.severity() == Severity::Error { Role::Alert } else { Role::Status };
        response.widget_info(|| WidgetInfo::labeled(role, true, toast.text()));
        ui.painter().add(style::popup_shape(palette, frame));
        let inner = frame.shrink(PADDING);
        let (icon, color) = severity_glyph(toast.severity(), palette);
        let icon_center = pos2(inner.left() + icons::SIZE / 2.0, inner.top() + icons::SIZE / 2.0);
        crate::glyph::paint(ui, icon, icon_center, icons::SIZE, color);
        let text_left = inner.left() + icons::SIZE + ICON_GAP;
        ui.painter().galley(pos2(text_left, inner.top()), text, palette.text_primary);
        let close_center = pos2(inner.right() - icons::SIZE / 2.0, icon_center.y);
        let close = Rect::from_center_size(close_center, vec2(CLOSE, CLOSE));
        if crate::within(ui, close, |ui| {
            Button::icon(icons::X, t!("toast.dismiss")).small().show(ui).clicked()
        }) {
            took = Some(Took::Dismiss(toast.id()));
        }
        if !toast.actions().is_empty() {
            let corner = pos2(inner.left() - tokens::SPACE_S, inner.bottom() + OVERHANG);
            let size = vec2(inner.right() - corner.x, tokens::CONTROL_HEIGHT_SMALL);
            let row = Rect::from_min_size(corner - vec2(0.0, size.y), size);
            if let Some(index) = action_row(ui, row, toast) {
                took = Some(Took::Action(toast.id(), index));
            }
        }
    });
    (area.response.contains_pointer(), took)
}

/// The toast's actions in one row along its bottom; the index of the one clicked.
fn action_row(ui: &mut Ui, row: Rect, toast: &Toast) -> Option<usize> {
    crate::within(ui, row, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_XS;
            let mut clicked = None;
            for (index, action) in toast.actions().iter().enumerate() {
                let button = Button::subtle(action.label()).with_icon(action.icon()).small();
                if button.icon_size(icons::SIZE).show(ui).clicked() {
                    clicked = Some(index);
                }
            }
            clicked
        })
        .inner
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use egui::{Id, Rect, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::tokens;
    use ui_theme::toasts::{ToastAction, Toasts, WaysOut, take_retry};

    use super::show;

    const ERROR: &str = "The clip folder D:\\Clips is locked by another program, so the library cannot list new clips.";

    #[test]
    fn toasts_stand_in_the_free_rect_and_a_way_out_runs() {
        let view = Id::unique("library scan");
        let toasts = Rc::new(RefCell::new(Toasts::default()));
        toasts.borrow_mut().info(0.0, "Clip saved.");
        toasts.borrow_mut().error(
            0.0,
            ERROR,
            WaysOut::new(ToastAction::retry(view)).and(ToastAction::copy("Copy path", "D:\\Clips")),
        );
        let free = Rect::from_min_max(pos2(0.0, 40.0), pos2(600.0, 360.0));
        let shared = toasts.clone();
        let retried = Rc::new(RefCell::new(false));
        let seen = retried.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 400.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                show(ui.ctx(), &mut shared.borrow_mut(), free);
                if take_retry(ui.ctx(), view) {
                    *seen.borrow_mut() = true;
                }
            });
        harness.run();
        for label in ["Clip saved.", ERROR] {
            let rect = harness.get_by_label(label).rect();
            assert!(free.contains_rect(rect), "{label} stands in the free rect: {rect:?}");
        }
        assert!(
            harness.get_by_label(ERROR).rect().top()
                > harness.get_by_label("Clip saved.").rect().bottom(),
            "the newest at the bottom"
        );
        let found = ui_theme::test_support::clip_check::inspect(&mut harness);
        assert!(found.is_empty(), "the text keeps clear of the buttons: {found:#?}");
        let toast = harness.get_by_label(ERROR).rect();
        let retry = harness.get_by_label("Retry").rect();
        let icons = toast.left() + super::PADDING;
        assert_eq!(retry.left() + tokens::SPACE_S, icons, "its icon stands under the toast's");
        harness.get_by_label("Retry").click();
        harness.run();
        assert!(*retried.borrow(), "the view sees the retry");
        assert!(harness.query_by_label(ERROR).is_none(), "taking a way out closes the error");
        assert_eq!(toasts.borrow().standing().len(), 1);
    }
}
